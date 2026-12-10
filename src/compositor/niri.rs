//! The niri backend: a small client for the niri IPC socket (`$NIRI_SOCKET`).
//!
//! Messages are JSON documents, one per line. The structures are parsed
//! leniently from [`serde_json::Value`]s so that newer niri versions adding
//! fields or events keep working, then converted to the compositor
//! independent [`State`](super::State).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

use super::{Backend, State};

#[derive(Debug, Clone, Deserialize)]
struct Workspace {
    id: u64,
    idx: u64,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    output: Option<String>,
    #[serde(default)]
    is_active: bool,
    #[serde(default)]
    is_focused: bool,
    #[serde(default)]
    is_urgent: bool,
}

#[derive(Debug, Clone, Deserialize)]
struct Window {
    id: u64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    app_id: Option<String>,
    #[serde(default)]
    workspace_id: Option<u64>,
    #[serde(default)]
    is_focused: bool,
    #[serde(default)]
    is_urgent: bool,
    #[serde(default)]
    layout: Option<Layout>,
}

#[derive(Debug, Clone, Deserialize)]
struct Layout {
    #[serde(default)]
    pos_in_scrolling_layout: Option<(usize, usize)>,
    #[serde(default)]
    window_size: Option<(u32, u32)>,
}

#[derive(Debug, Clone, Default)]
struct NiriState {
    workspaces: Vec<Workspace>,
    windows: Vec<Window>,
    layouts: Vec<String>,
    current_layout: usize,
}

impl NiriState {
    fn to_state(&self) -> State {
        State {
            workspaces: self
                .workspaces
                .iter()
                .map(|w| super::Workspace {
                    id: w.id,
                    idx: w.idx,
                    name: w.name.clone(),
                    output: w.output.clone(),
                    is_active: w.is_active,
                    is_focused: w.is_focused,
                    is_urgent: w.is_urgent,
                })
                .collect(),
            windows: self
                .windows
                .iter()
                .map(|w| super::Window {
                    id: w.id,
                    title: w.title.clone(),
                    app_id: w.app_id.clone(),
                    workspace_id: w.workspace_id,
                    is_focused: w.is_focused,
                    is_urgent: w.is_urgent,
                    order: w.layout.as_ref().and_then(|l| l.pos_in_scrolling_layout).unwrap_or((usize::MAX, 0)),
                    size: w.layout.as_ref().and_then(|l| l.window_size),
                })
                .collect(),
            keyboard_layouts: self.layouts.clone(),
            current_layout: self.current_layout,
        }
    }

    /// Applies an event of the event stream.
    fn apply(&mut self, event: &Value) {
        let Some((name, body)) = event.as_object().and_then(|o| o.iter().next()) else { return };
        match name.as_str() {
            "WorkspacesChanged" => {
                if let Some(list) = parse(&body["workspaces"]) {
                    self.workspaces = list;
                }
            }
            "WorkspaceActivated" => {
                let (Some(id), focused) = (body["id"].as_u64(), body["focused"].as_bool().unwrap_or(false)) else {
                    return;
                };
                let output = self.workspaces.iter().find(|w| w.id == id).and_then(|w| w.output.clone());
                for ws in &mut self.workspaces {
                    if ws.output == output {
                        ws.is_active = ws.id == id;
                    }
                    if focused {
                        ws.is_focused = ws.id == id;
                    }
                }
            }
            "WorkspaceUrgencyChanged" => {
                if let (Some(id), Some(urgent)) = (body["id"].as_u64(), body["urgent"].as_bool()) {
                    self.workspaces.iter_mut().filter(|w| w.id == id).for_each(|w| w.is_urgent = urgent);
                }
            }
            "WindowsChanged" => {
                if let Some(list) = parse(&body["windows"]) {
                    self.windows = list;
                }
            }
            "WindowOpenedOrChanged" => {
                let Some(window) = parse::<Window>(&body["window"]) else { return };
                if window.is_focused {
                    self.windows.iter_mut().for_each(|w| w.is_focused = false);
                }
                match self.windows.iter_mut().find(|w| w.id == window.id) {
                    Some(existing) => *existing = window,
                    None => self.windows.push(window),
                }
            }
            "WindowClosed" => {
                if let Some(id) = body["id"].as_u64() {
                    self.windows.retain(|w| w.id != id);
                }
            }
            "WindowFocusChanged" => {
                let id = body["id"].as_u64();
                self.windows.iter_mut().for_each(|w| w.is_focused = Some(w.id) == id);
            }
            "WindowUrgencyChanged" => {
                if let (Some(id), Some(urgent)) = (body["id"].as_u64(), body["urgent"].as_bool()) {
                    self.windows.iter_mut().filter(|w| w.id == id).for_each(|w| w.is_urgent = urgent);
                }
            }
            "KeyboardLayoutsChanged" => {
                let layouts = &body["keyboard_layouts"];
                self.layouts = parse(&layouts["names"]).unwrap_or_default();
                self.current_layout = layouts["current_idx"].as_u64().unwrap_or(0) as usize;
            }
            "KeyboardLayoutSwitched" => {
                self.current_layout = body["idx"].as_u64().unwrap_or(0) as usize;
            }
            "WindowLayoutsChanged" => {
                let Some(changes) = body["changes"].as_array() else { return };
                for change in changes {
                    let (Some(id), Some(layout)) = (change[0].as_u64(), parse(&change[1])) else { continue };
                    if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
                        w.layout = Some(layout);
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
    T::deserialize(v).ok()
}

fn connect() -> std::io::Result<UnixStream> {
    let path = std::env::var_os("NIRI_SOCKET")
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "NIRI_SOCKET is not set, is niri running?"))?;
    UnixStream::connect(path)
}

/// Sends a request and returns the `Ok` value of the reply.
/// How an output of niri's `Outputs` answer is set up.
fn output_settings(output: &Value) -> crate::core::config::OutputSettings {
    let logical = &output["logical"];
    let mode = output["current_mode"].as_u64().and_then(|i| output["modes"].get(i as usize)).map(|m| {
        let hz = m["refresh_rate"].as_f64().unwrap_or(0.0) / 1000.0;
        format!("{}x{}@{hz:.3}", m["width"], m["height"])
    });
    let transform = logical["transform"].as_str().map(|t| match t {
        "Normal" => "normal".to_string(),
        "Flipped" => "flipped".to_string(),
        t => t.replace("Flipped", "flipped-"),
    });
    crate::core::config::OutputSettings {
        off: output["current_mode"].is_null(),
        mode,
        scale: logical["scale"].as_f64(),
        position: logical["x"].as_i64().zip(logical["y"].as_i64()).map(|(x, y)| [x as i32, y as i32]),
        transform,
        vrr: output["vrr_enabled"].as_bool(),
    }
}

/// niri's output actions for settings, in the order to apply them.
fn output_actions(settings: &crate::core::config::OutputSettings) -> Result<Vec<Value>, String> {
    if settings.off {
        return Ok(vec![json!("Off")]);
    }
    let mut actions = vec![json!("On")];
    if let Some(mode) = &settings.mode {
        let mode = if mode == "auto" {
            json!("Automatic")
        } else {
            let (size, hz) = mode.split_once('@').map_or((mode.as_str(), None), |(s, h)| (s, Some(h)));
            let (w, h) = size.split_once('x').ok_or_else(|| format!("mode `{mode}` isn't WIDTHxHEIGHT[@HZ]"))?;
            let (w, h): (u32, u32) = (w.trim().parse().map_err(|_| format!("bad width in `{mode}`"))?, h.trim().parse().map_err(|_| format!("bad height in `{mode}`"))?);
            let refresh = hz.map(|hz| hz.trim().parse::<f64>().map_err(|_| format!("bad refresh rate in `{mode}`"))).transpose()?;
            json!({ "Specific": { "width": w, "height": h, "refresh": refresh } })
        };
        actions.push(json!({ "Mode": { "mode": mode } }));
    }
    if let Some(scale) = settings.scale {
        actions.push(json!({ "Scale": { "scale": { "Specific": scale } } }));
    }
    if let Some(transform) = &settings.transform {
        let value = match transform.to_lowercase().as_str() {
            "normal" => "Normal".to_string(),
            "flipped" => "Flipped".to_string(),
            t @ ("90" | "180" | "270") => t.to_string(),
            t => match t.strip_prefix("flipped-") {
                Some(angle @ ("90" | "180" | "270")) => format!("Flipped{angle}"),
                _ => return Err(format!("unknown transform `{transform}`")),
            },
        };
        actions.push(json!({ "Transform": { "transform": value } }));
    }
    if let Some([x, y]) = settings.position {
        actions.push(json!({ "Position": { "position": { "Specific": { "x": x, "y": y } } } }));
    }
    if let Some(vrr) = settings.vrr {
        actions.push(json!({ "Vrr": { "vrr": { "vrr": vrr, "on_demand": false } } }));
    }
    Ok(actions)
}

pub fn request(req: Value) -> Result<Value, String> {
    request_waiting(req, Duration::from_secs(2))
}

/// Like [`request`], waiting up to `timeout` for the answer (picking waits for a click).
fn request_waiting(req: Value, timeout: Duration) -> Result<Value, String> {
    let stream = connect().map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(timeout)).ok();
    let mut writer = &stream;
    writeln!(writer, "{req}").map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).map_err(|e| e.to_string())?;
    let reply: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match reply {
        Value::Object(mut o) if o.contains_key("Ok") => Ok(o.remove("Ok").unwrap_or(Value::Null)),
        Value::Object(o) if o.contains_key("Err") => Err(o["Err"].to_string()),
        other => Err(format!("unexpected reply {other}")),
    }
}

/// Runs a niri action, e.g. `action("FocusWorkspace", json!({"reference": {"Id": 1}}))`.
fn action(name: &str, args: Value) -> Result<(), String> {
    request(json!({ "Action": { name: args } })).map(drop)
}

/// The niri backend, see the [module documentation](self).
pub struct Niri;

impl Backend for Niri {
    fn name(&self) -> &'static str {
        "niri"
    }

    /// Follows the niri event stream. Reconnects when niri restarts.
    fn follow(&self, update: &mut dyn FnMut(&State)) {
        loop {
            let mut niri = NiriState::default();
            if let Ok(stream) = connect() {
                let mut writer = &stream;
                if writeln!(writer, "\"EventStream\"").is_ok() {
                    let reader = BufReader::new(&stream);
                    // the first line acknowledges the request
                    for line in reader.lines().skip(1) {
                        let Ok(line) = line else { break };
                        if let Ok(event) = serde_json::from_str::<Value>(&line) {
                            niri.apply(&event);
                            update(&niri.to_state());
                        }
                    }
                }
            }
            update(&State::default());
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn focus_workspace(&self, id: u64) -> Result<(), String> {
        action("FocusWorkspace", json!({ "reference": { "Id": id } }))
    }

    fn cycle_workspace(&self, down: bool) -> Result<(), String> {
        action(if down { "FocusWorkspaceDown" } else { "FocusWorkspaceUp" }, json!({}))
    }

    fn focus_window(&self, id: u64) -> Result<(), String> {
        action("FocusWindow", json!({ "id": id }))
    }

    fn spawn(&self, command: &[String]) -> Result<(), String> {
        action("Spawn", json!({ "command": command }))
    }

    fn power_off_monitors(&self) -> Result<(), String> {
        action("PowerOffMonitors", json!({}))
    }

    fn switch_layout(&self, next: bool) -> Result<(), String> {
        action("SwitchLayout", json!({ "layout": if next { "Next" } else { "Prev" } }))
    }

    fn output_states(&self) -> Vec<(String, crate::core::config::OutputSettings)> {
        let Ok(Value::Object(outputs)) = request(json!("Outputs")).map(|r| r["Outputs"].clone()) else { return Vec::new() };
        let mut states: Vec<_> = outputs.into_iter().map(|(name, o)| (name, output_settings(&o))).collect();
        states.sort_by(|a, b| a.0.cmp(&b.0));
        states
    }

    fn configure_output(&self, name: &str, settings: &crate::core::config::OutputSettings) -> Result<(), String> {
        for action in output_actions(settings)? {
            let reply = request(json!({ "Output": { "output": name, "action": action } }))?;
            // niri answers OutputConfigChanged::OutputWasMissing for unknown outputs
            if reply.to_string().contains("Missing") {
                return Err(format!("no output named {name}"));
            }
        }
        Ok(())
    }

    fn keyboard_layout(&self) -> Option<String> {
        let layouts = request(json!("KeyboardLayouts")).ok()?;
        let layouts = &layouts["KeyboardLayouts"];
        let index = layouts["current_idx"].as_u64()? as usize;
        layouts["names"].get(index)?.as_str().map(String::from)
    }

    fn output_sizes(&self) -> Vec<(String, (u32, u32))> {
        let Ok(Value::Object(outputs)) = request(json!("Outputs")).map(|r| r["Outputs"].clone()) else { return Vec::new() };
        outputs
            .into_iter()
            .filter_map(|(name, o)| {
                let logical = &o["logical"];
                Some((name, (logical["width"].as_u64()? as u32, logical["height"].as_u64()? as u32)))
            })
            .collect()
    }

    fn screenshot(&self, kind: &str) -> Result<(), String> {
        match kind {
            "screen" => action("ScreenshotScreen", json!({ "write_to_disk": true, "show_pointer": false })),
            "window" => action("ScreenshotWindow", json!({ "id": null, "write_to_disk": true })),
            _ => action("Screenshot", json!({ "show_pointer": false })),
        }
    }

    fn pick_color(&self) -> Result<Option<[f64; 3]>, String> {
        let reply = request_waiting(json!("PickColor"), Duration::from_secs(60))?;
        Ok(parse(&reply["PickedColor"]["rgb"]))
    }

    fn quit(&self) -> Result<(), String> {
        action("Quit", json!({ "skip_confirmation": true }))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn output_settings_round_trip_through_actions() {
        let output = serde_json::json!({
            "current_mode": 1,
            "modes": [{ "width": 1280, "height": 720, "refresh_rate": 60000 }, { "width": 1920, "height": 1080, "refresh_rate": 143912 }],
            "logical": { "x": 1280, "y": 0, "width": 1920, "height": 1080, "scale": 1.25, "transform": "Flipped90" },
            "vrr_enabled": false
        });
        let settings = output_settings(&output);
        assert_eq!(settings.mode.as_deref(), Some("1920x1080@143.912"));
        assert_eq!((settings.scale, settings.position, settings.transform.as_deref(), settings.off), (Some(1.25), Some([1280, 0]), Some("flipped-90"), false));
        let actions = output_actions(&settings).unwrap();
        assert_eq!(actions[0], json!("On"));
        assert!(actions.contains(&json!({ "Mode": { "mode": { "Specific": { "width": 1920, "height": 1080, "refresh": 143.912 } } } })));
        assert!(actions.contains(&json!({ "Transform": { "transform": "Flipped90" } })));
        assert!(actions.contains(&json!({ "Position": { "position": { "Specific": { "x": 1280, "y": 0 } } } })));
        assert!(output_settings(&serde_json::json!({ "current_mode": null })).off);
        let off = crate::core::config::OutputSettings { off: true, ..Default::default() };
        assert_eq!(output_actions(&off).unwrap(), [json!("Off")]);
        let bad = crate::core::config::OutputSettings { mode: Some("huge".into()), ..Default::default() };
        assert!(output_actions(&bad).is_err());
        let auto = crate::core::config::OutputSettings { mode: Some("auto".into()), transform: Some("90".into()), ..Default::default() };
        assert_eq!(output_actions(&auto).unwrap()[1..], [json!({ "Mode": { "mode": "Automatic" } }), json!({ "Transform": { "transform": "90" } })]);
    }

    use super::*;

    #[test]
    fn events_update_the_state() {
        let mut niri = NiriState::default();
        niri.apply(&json!({"WorkspacesChanged": {"workspaces": [
            {"id": 1, "idx": 1, "output": "A", "is_active": true, "is_focused": true},
            {"id": 2, "idx": 2, "output": "A", "is_active": false, "is_focused": false, "some_new_field": 3}
        ]}}));
        niri.apply(&json!({"WindowOpenedOrChanged": {"window": {"id": 7, "title": "t", "workspace_id": 2, "is_focused": true,
            "layout": {"pos_in_scrolling_layout": [3, 1]}}}}));
        niri.apply(&json!({"WorkspaceActivated": {"id": 2, "focused": true}}));
        let state = niri.to_state();
        let focused: Vec<_> = state.workspaces.iter().filter(|w| w.is_focused).map(|w| (w.id, w.output.as_deref())).collect();
        assert_eq!(focused, [(2, Some("A"))]);
        assert_eq!(state.windows.len(), 1);
        assert_eq!((state.windows[0].workspace_id, state.windows[0].order), (Some(2), (3, 1)));
        niri.apply(&json!({"WindowClosed": {"id": 7}}));
        assert!(niri.to_state().windows.is_empty());
        // unknown events are ignored
        niri.apply(&json!({"SomethingNew": {}}));
    }
}
