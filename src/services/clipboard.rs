//! Clipboard history using the `wlr-data-control` protocol, so no external
//! tool is needed. History is only kept in memory.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::mpsc;

use wayland_client::backend::ObjectId;
use wayland_client::protocol::{wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::data_control::v1::client::{
    zwlr_data_control_device_v1::{self, ZwlrDataControlDeviceV1},
    zwlr_data_control_manager_v1::ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1::{self, ZwlrDataControlOfferV1},
    zwlr_data_control_source_v1::{self, ZwlrDataControlSourceV1},
};

use super::Shared;

/// Text types in order of preference.
const TEXT_TYPES: [&str; 5] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING"];
/// Set by password managers on secrets that should not be recorded.
const SECRET_HINT: &str = "x-kde-passwordManagerHint";
const MAX_SIZE: usize = 1 << 20;

#[derive(Clone)]
pub struct Clipboard {
    tx: mpsc::Sender<String>,
}

impl Clipboard {
    pub fn start(shared: Shared, max: usize) -> Self {
        let (tx, rx) = mpsc::channel();
        super::spawn("clipboard", move || {
            if let Err(e) = run(shared, max, rx) {
                crate::core::log::warn!("clipboard history disabled: {e}");
            }
        });
        Self { tx }
    }

    /// Puts `text` on the clipboard.
    pub fn copy(&self, text: String) {
        let _ = self.tx.send(text);
    }
}

struct State {
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ZwlrDataControlManagerV1>,
    offers: HashMap<ObjectId, (ZwlrDataControlOfferV1, Vec<String>)>,
    source: Option<(ZwlrDataControlSourceV1, String)>,
    finished: bool,
    shared: Shared,
    max: usize,
}

fn run(shared: Shared, max: usize, rx: mpsc::Receiver<String>) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State { seat: None, manager: None, offers: HashMap::new(), source: None, finished: false, shared, max };
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;

    let (Some(seat), Some(manager)) = (state.seat.clone(), state.manager.clone()) else {
        return Err("the compositor does not support wlr-data-control".into());
    };
    let mut device = manager.get_data_device(&seat, &qh, ());

    loop {
        while let Ok(text) = rx.try_recv() {
            let source = manager.create_data_source(&qh, ());
            for mime in TEXT_TYPES {
                source.offer(mime.into());
            }
            device.set_selection(Some(&source));
            if let Some((old, _)) = state.source.replace((source, text)) {
                old.destroy();
            }
        }
        if state.finished {
            state.finished = false;
            device = manager.get_data_device(&seat, &qh, ());
        }

        conn.flush().map_err(|e| e.to_string())?;
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            if unsafe { libc::poll(fds.as_mut_ptr(), 1, 100) } > 0 {
                guard.read().map_err(|e| e.to_string())?;
            }
        }
        queue.dispatch_pending(&mut state).map_err(|e| e.to_string())?;
    }
}

impl State {
    /// Reads the new selection on a separate thread and records it.
    fn record(&mut self, offer: &ZwlrDataControlOfferV1) {
        let Some((_, mimes)) = self.offers.get(&offer.id()) else { return };
        if mimes.iter().any(|m| m == SECRET_HINT) {
            return;
        }
        let Some(mime) = TEXT_TYPES.iter().find(|t| mimes.iter().any(|m| m == *t)) else { return };

        let mut fds = [0; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            return;
        }
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        offer.receive(mime.to_string(), write.as_fd());
        drop(write);

        let (shared, max) = (self.shared.clone(), self.max);
        std::thread::spawn(move || {
            let mut file = std::fs::File::from(read);
            let mut data = Vec::new();
            if Read::by_ref(&mut file).take(MAX_SIZE as u64).read_to_end(&mut data).is_err() {
                return;
            }
            let Ok(text) = String::from_utf8(data) else { return };
            if text.trim().is_empty() {
                return;
            }
            let history = &mut shared.lock().clipboard;
            history.retain(|t| t != &text);
            history.insert(0, text);
            history.truncate(max);
        });
    }

    /// Destroys every offer except `keep`.
    fn prune_offers(&mut self, keep: Option<ObjectId>) {
        self.offers.retain(|id, (offer, _)| {
            let keep = Some(id) == keep.as_ref();
            if !keep {
                offer.destroy();
            }
            keep
        });
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_registry::Event::Global { name, interface, version } = event {
            match interface.as_str() {
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "zwlr_data_control_manager_v1" => state.manager = Some(registry.bind(name, version.min(2), qh, ())),
                _ => {}
            }
        }
    }
}

impl Dispatch<ZwlrDataControlDeviceV1, ()> for State {
    fn event(state: &mut Self, _: &ZwlrDataControlDeviceV1, event: zwlr_data_control_device_v1::Event, _: &(), conn: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_device_v1::Event::DataOffer { id } => {
                state.offers.insert(id.id(), (id, Vec::new()));
            }
            zwlr_data_control_device_v1::Event::Selection { id } => {
                if let Some(offer) = &id {
                    state.record(offer);
                    let _ = conn.flush();
                }
                state.prune_offers(id.map(|o| o.id()));
            }
            zwlr_data_control_device_v1::Event::Finished => state.finished = true,
            _ => {}
        }
    }

    event_created_child!(State, ZwlrDataControlDeviceV1, [
        zwlr_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ZwlrDataControlOfferV1, ()),
    ]);
}

impl Dispatch<ZwlrDataControlOfferV1, ()> for State {
    fn event(state: &mut Self, offer: &ZwlrDataControlOfferV1, event: zwlr_data_control_offer_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        if let zwlr_data_control_offer_v1::Event::Offer { mime_type } = event
            && let Some((_, mimes)) = state.offers.get_mut(&offer.id()) {
                mimes.push(mime_type);
            }
    }
}

impl Dispatch<ZwlrDataControlSourceV1, ()> for State {
    fn event(state: &mut Self, source: &ZwlrDataControlSourceV1, event: zwlr_data_control_source_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            zwlr_data_control_source_v1::Event::Send { fd, .. } => {
                let Some((_, text)) = &state.source else { return };
                let text = text.clone();
                // the reader may be slow, never block the event loop on it
                std::thread::spawn(move || {
                    let mut file = std::fs::File::from(fd);
                    let _ = file.write_all(text.as_bytes());
                });
            }
            zwlr_data_control_source_v1::Event::Cancelled => {
                source.destroy();
                if state.source.as_ref().is_some_and(|(s, _)| s == source) {
                    state.source = None;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(_: &mut Self, _: &wl_seat::WlSeat, _: wl_seat::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<ZwlrDataControlManagerV1, ()> for State {
    fn event(_: &mut Self, _: &ZwlrDataControlManagerV1, _: <ZwlrDataControlManagerV1 as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
