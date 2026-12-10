//! Follows the outputs (monitors) of the compositor.
//!
//! A thread keeps its own Wayland connection with the `wl_output` globals
//! bound and publishes the list to [`Bus::outputs`] whenever a monitor is
//! plugged in, unplugged or changes mode, so the daemon can start and stop
//! the per-output components.

use wayland_client::protocol::{wl_output, wl_registry};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use crate::core::bus::{Bus, Output};

struct Entry {
    global: u32,
    proxy: wl_output::WlOutput,
    output: Output,
    /// Set once the first `done` event arrived: the properties are complete.
    ready: bool,
}

#[derive(Default)]
struct State {
    outputs: Vec<Entry>,
    changed: bool,
}

impl State {
    fn list(&self) -> Vec<Output> {
        self.outputs.iter().filter(|e| e.ready).map(|e| e.output.clone()).collect()
    }
}

/// Follows the outputs forever, see the module documentation. Returns when
/// the connection fails.
pub fn follow(bus: &Bus) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    loop {
        if state.changed {
            state.changed = false;
            let list = state.list();
            if *bus.outputs().get() != list {
                crate::core::log::info!(
                    "outputs: {}",
                    list.iter().map(|o| o.name.as_deref().unwrap_or("?")).collect::<Vec<_>>().join(", ")
                );
                bus.outputs().set(list);
            }
        }
        if bus.stopping() {
            return Ok(());
        }
        queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
    }
}

/// The outputs right now, from a short lived connection.
pub fn current() -> Result<Vec<Output>, String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    conn.display().get_registry(&queue.handle(), ());
    let mut state = State::default();
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    Ok(state.list())
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                let proxy = registry.bind(name, version.min(4), qh, name);
                let output = Output { name: None, description: None, width: 0, height: 0, scale: 1 };
                state.outputs.push(Entry { global: name, proxy, output, ready: false });
            }
            wl_registry::Event::GlobalRemove { name } => {
                if let Some(i) = state.outputs.iter().position(|e| e.global == name) {
                    let entry = state.outputs.remove(i);
                    if entry.proxy.version() >= 3 {
                        entry.proxy.release();
                    }
                    state.changed = true;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_output::WlOutput, u32> for State {
    fn event(state: &mut Self, proxy: &wl_output::WlOutput, event: wl_output::Event, global: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(entry) = state.outputs.iter_mut().find(|e| e.global == *global) else { return };
        let output = &mut entry.output;
        match event {
            wl_output::Event::Name { name } => output.name = Some(name),
            wl_output::Event::Description { description } => output.description = Some(description),
            wl_output::Event::Scale { factor } => output.scale = factor,
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. } if flags.contains(wl_output::Mode::Current) => {
                output.width = width;
                output.height = height;
            }
            wl_output::Event::Done => {
                entry.ready = true;
                state.changed = true;
            }
            _ => {}
        }
        // version 1 outputs never send `done`
        if proxy.version() < 2 && !entry.ready {
            entry.ready = true;
            state.changed = true;
        }
    }
}
