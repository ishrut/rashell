//! Display effects over Wayland: keeping the session awake ("caffeine")
//! and tinting the screen warmer ("night light").
//!
//! One thread holds its own Wayland connection:
//!
//! - caffeine maps a 1×1 transparent layer surface and attaches an idle
//!   inhibitor (`zwp_idle_inhibit_manager_v1`) to it, so the idle daemon
//!   doesn't blank or lock while it is on;
//! - night light sets a gamma ramp for a colour temperature on every output
//!   (`zwlr_gamma_control_manager_v1`); dropping the controls restores the
//!   original gamma.

use std::io::Write;
use std::os::fd::{AsFd, AsRawFd};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use wayland_client::protocol::{wl_buffer, wl_compositor, wl_output, wl_registry, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols::wp::idle_inhibit::zv1::client::{zwp_idle_inhibit_manager_v1::ZwpIdleInhibitManagerV1, zwp_idle_inhibitor_v1::ZwpIdleInhibitorV1};
use wayland_protocols_wlr::gamma_control::v1::client::{
    zwlr_gamma_control_manager_v1::ZwlrGammaControlManagerV1,
    zwlr_gamma_control_v1::{self, ZwlrGammaControlV1},
};
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1},
    zwlr_layer_surface_v1::{self, ZwlrLayerSurfaceV1},
};

use super::Shared;

/// What to change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    Caffeine(bool),
    /// A colour temperature in kelvin, `None` to turn night light off.
    NightLight(Option<u32>),
}

/// Sends requests to the display thread.
#[derive(Clone)]
pub struct Handle(Sender<Request>);

impl Handle {
    pub fn send(&self, request: Request) -> Result<(), String> {
        self.0.send(request).map_err(|_| "the display service isn't running".to_string())
    }
}

pub fn start(shared: Shared) -> Handle {
    let (tx, rx) = mpsc::channel();
    super::spawn("display", move || {
        if let Err(e) = run(&shared, rx) {
            crate::log::warn!("caffeine and night light are unavailable: {e}");
        }
    });
    Handle(tx)
}

/// RGB factors for a colour temperature (Tanner Helland's approximation).
pub fn temperature_rgb(kelvin: u32) -> [f64; 3] {
    let t = f64::from(kelvin.clamp(1000, 40000)) / 100.0;
    let red = if t <= 66.0 { 255.0 } else { 329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2) };
    let green = if t <= 66.0 { 99.470_802_586_1 * t.ln() - 161.119_568_166_1 } else { 288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2) };
    let blue = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    [red, green, blue].map(|c| (c / 255.0).clamp(0.0, 1.0))
}

/// A gamma ramp of `size` entries per channel: red, then green, then blue.
pub fn ramp(size: usize, kelvin: u32) -> Vec<u8> {
    let factors = temperature_rgb(kelvin);
    let mut bytes = Vec::with_capacity(size * 6);
    for factor in factors {
        for i in 0..size {
            let value = (i as f64 / (size.max(2) - 1) as f64 * factor * 65535.0).round() as u16;
            bytes.extend_from_slice(&value.to_ne_bytes());
        }
    }
    bytes
}

#[derive(Default)]
struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    layer_shell: Option<ZwlrLayerShellV1>,
    inhibit_manager: Option<ZwpIdleInhibitManagerV1>,
    gamma_manager: Option<ZwlrGammaControlManagerV1>,
    outputs: Vec<wl_output::WlOutput>,
    /// The caffeine surface, its layer surface, buffer and inhibitor.
    caffeine: Option<(wl_surface::WlSurface, ZwlrLayerSurfaceV1, Option<ZwpIdleInhibitorV1>)>,
    /// Gamma controls with their ramp size, once known.
    gamma: Vec<(ZwlrGammaControlV1, Option<usize>)>,
    temperature: Option<u32>,
}

impl State {
    fn apply_gamma(&self) {
        let Some(kelvin) = self.temperature else { return };
        for (control, size) in &self.gamma {
            let Some(size) = size else { continue };
            let Ok(mut file) = tempfile::tempfile() else { continue };
            if file.write_all(&ramp(*size, kelvin)).is_err() {
                continue;
            }
            control.set_gamma(file.as_fd());
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "zwlr_layer_shell_v1" => state.layer_shell = Some(registry.bind(name, version.min(4), qh, ())),
                "zwp_idle_inhibit_manager_v1" => state.inhibit_manager = Some(registry.bind(name, 1, qh, ())),
                "zwlr_gamma_control_manager_v1" => state.gamma_manager = Some(registry.bind(name, 1, qh, ())),
                "wl_output" => state.outputs.push(registry.bind(name, version.min(4), qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for State {
    fn event(state: &mut Self, layer: &ZwlrLayerSurfaceV1, event: zwlr_layer_surface_v1::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let zwlr_layer_surface_v1::Event::Configure { serial, .. } = event {
            layer.ack_configure(serial);
            let (Some(shm), Some((surface, _, inhibitor))) = (&state.shm, &mut state.caffeine) else { return };
            // a 1×1 transparent pixel, so the surface is mapped
            if let Ok(mut file) = tempfile::tempfile()
                && file.write_all(&[0; 4]).is_ok()
            {
                let pool = shm.create_pool(file.as_fd(), 4, qh, ());
                let buffer = pool.create_buffer(0, 1, 1, 4, wl_shm::Format::Argb8888, qh, ());
                surface.attach(Some(&buffer), 0, 0);
                pool.destroy();
            }
            if inhibitor.is_none()
                && let Some(manager) = &state.inhibit_manager
            {
                *inhibitor = Some(manager.create_inhibitor(surface, qh, ()));
            }
            surface.commit();
        }
    }
}

impl Dispatch<ZwlrGammaControlV1, ()> for State {
    fn event(state: &mut Self, control: &ZwlrGammaControlV1, event: zwlr_gamma_control_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_gamma_control_v1::Event::GammaSize { size } => {
                if let Some(entry) = state.gamma.iter_mut().find(|(c, _)| c == control) {
                    entry.1 = Some(size as usize);
                }
                state.apply_gamma();
            }
            zwlr_gamma_control_v1::Event::Failed => {
                crate::log::warn!("night light: the compositor refused the gamma control");
                state.gamma.retain(|(c, _)| c != control);
            }
            _ => {}
        }
    }
}

macro_rules! ignore {
    ($($ty:ty),*) => {$(
        impl Dispatch<$ty, ()> for State {
            fn event(_: &mut Self, _: &$ty, _: <$ty as wayland_client::Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(wl_compositor::WlCompositor, wl_shm::WlShm, wl_shm_pool::WlShmPool, wl_buffer::WlBuffer, wl_surface::WlSurface, wl_output::WlOutput, ZwlrLayerShellV1, ZwpIdleInhibitManagerV1, ZwpIdleInhibitorV1, ZwlrGammaControlManagerV1);

fn handle(state: &mut State, request: Request, qh: &QueueHandle<State>) -> Result<(), String> {
    match request {
        Request::Caffeine(true) if state.caffeine.is_none() => {
            let (Some(compositor), Some(layer_shell)) = (&state.compositor, &state.layer_shell) else { return Err("no layer shell".into()) };
            if state.inhibit_manager.is_none() {
                return Err("the compositor has no idle inhibit protocol".into());
            }
            let surface = compositor.create_surface(qh, ());
            let layer = layer_shell.get_layer_surface(&surface, None, Layer::Bottom, "rashell-caffeine".into(), qh, ());
            layer.set_size(1, 1);
            surface.commit();
            state.caffeine = Some((surface, layer, None));
        }
        Request::Caffeine(false) => {
            if let Some((surface, layer, inhibitor)) = state.caffeine.take() {
                if let Some(inhibitor) = inhibitor {
                    inhibitor.destroy();
                }
                layer.destroy();
                surface.destroy();
            }
        }
        Request::Caffeine(true) => {}
        Request::NightLight(Some(kelvin)) => {
            let Some(manager) = &state.gamma_manager else { return Err("the compositor has no gamma control protocol".into()) };
            state.temperature = Some(kelvin);
            if state.gamma.is_empty() {
                state.gamma = state.outputs.iter().map(|o| (manager.get_gamma_control(o, qh, ()), None)).collect();
            }
            state.apply_gamma();
        }
        Request::NightLight(None) => {
            state.temperature = None;
            // destroying the controls restores the gamma
            for (control, _) in state.gamma.drain(..) {
                control.destroy();
            }
        }
    }
    Ok(())
}

fn run(shared: &Shared, rx: Receiver<Request>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    loop {
        // requests from widgets
        loop {
            match rx.try_recv() {
                Ok(request) => {
                    let result = handle(&mut state, request, &qh);
                    let mut status = shared.lock();
                    match (&result, request) {
                        (Ok(()), Request::Caffeine(on)) => status.caffeine = on,
                        (Ok(()), Request::NightLight(temperature)) => status.night_light = temperature,
                        (Err(e), _) => crate::log::warn!("{e}"),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        conn.flush().map_err(|e| e.to_string())?;
        queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
        // wait for events, a little, then look at requests again
        if let Some(guard) = queue.prepare_read() {
            let fd = guard.connection_fd().as_raw_fd();
            let mut poll = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd
            let ready = unsafe { libc::poll(&mut poll, 1, 100) };
            if ready > 0 {
                guard.read().map_err(|e| e.to_string())?;
            }
        }
        queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temperatures() {
        assert_eq!(temperature_rgb(6600).map(|c| (c * 100.0).round()), [100.0, 100.0, 100.0]);
        let warm = temperature_rgb(3000);
        assert!(warm[0] > warm[1] && warm[1] > warm[2], "{warm:?}");
        let bytes = ramp(4, 6500);
        assert_eq!(bytes.len(), 4 * 3 * 2);
        // the last red entry is full red
        assert_eq!(u16::from_ne_bytes([bytes[6], bytes[7]]), 65535);
    }
}
