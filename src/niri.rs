//! A small client for the niri IPC socket (`$NIRI_SOCKET`).
//!
//! Messages are JSON documents, one per line. The structures are parsed
//! leniently from [`serde_json::Value`]s so that newer niri versions adding
//! fields or events keep working.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Clone, Deserialize)]
pub struct Workspace {
    pub id: u64,
    pub idx: u64,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub output: Option<String>,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_focused: bool,
    #[serde(default)]
    pub is_urgent: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Window {
    pub id: u64,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<u64>,
    #[serde(default)]
    pub is_focused: bool,
    #[serde(default)]
    pub is_urgent: bool,
    #[serde(default)]
    pub layout: Option<Layout>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Layout {
    #[serde(default)]
    pub pos_in_scrolling_layout: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Default)]
pub struct NiriState {
    pub connected: bool,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
}

impl NiriState {
    pub fn focused_output(&self) -> Option<&str> {
        self.workspaces.iter().find(|w| w.is_focused).and_then(|w| w.output.as_deref())
    }

    /// Workspaces of the focused output, sorted by index.
    pub fn output_workspaces(&self) -> Vec<&Workspace> {
        let output = self.focused_output();
        let mut list: Vec<_> = self
            .workspaces
            .iter()
            .filter(|w| output.is_none() || w.output.as_deref() == output)
            .collect();
        list.sort_by_key(|w| w.idx);
        list
    }

    /// Windows of the active workspace of the focused output, in layout order.
    pub fn workspace_windows(&self) -> Vec<&Window> {
        let Some(ws) = self.workspaces.iter().find(|w| w.is_focused) else { return Vec::new() };
        let mut list: Vec<_> = self.windows.iter().filter(|w| w.workspace_id == Some(ws.id)).collect();
        list.sort_by_key(|w| {
            w.layout.as_ref().and_then(|l| l.pos_in_scrolling_layout).unwrap_or((usize::MAX, 0))
        });
        list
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
pub fn request(req: Value) -> Result<Value, String> {
    let stream = connect().map_err(|e| e.to_string())?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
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
pub fn action(name: &str, args: Value) {
    if let Err(e) = request(json!({ "Action": { name: args } })) {
        eprintln!("rashell: niri action {name} failed: {e}");
    }
}

pub fn focus_workspace(id: u64) {
    action("FocusWorkspace", json!({ "reference": { "Id": id } }));
}

pub fn focus_window(id: u64) {
    action("FocusWindow", json!({ "id": id }));
}

/// Spawns a command through niri, so it is not a child of rashell.
/// Falls back to spawning it directly when niri is unreachable.
pub fn spawn(command: &[String]) {
    if request(json!({ "Action": { "Spawn": { "command": command } } })).is_err()
        && let Some((program, args)) = command.split_first() {
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            crate::ui::spawn_detached(program, &args);
        }
}

pub fn spawn_sh(command: &str) {
    spawn(&["sh".into(), "-c".into(), command.into()]);
}

/// Follows the niri event stream forever, calling `update` with the new state
/// after every event. Reconnects when niri restarts.
pub fn follow(mut update: impl FnMut(&NiriState)) {
    let mut state = NiriState::default();
    loop {
        if let Ok(stream) = connect() {
            let mut writer = &stream;
            if writeln!(writer, "\"EventStream\"").is_ok() {
                let reader = BufReader::new(&stream);
                // the first line acknowledges the request
                for line in reader.lines().skip(1) {
                    let Ok(line) = line else { break };
                    if let Ok(event) = serde_json::from_str::<Value>(&line) {
                        state.connected = true;
                        state.apply(&event);
                        update(&state);
                    }
                }
            }
        }
        state = NiriState::default();
        update(&state);
        std::thread::sleep(Duration::from_secs(2));
    }
}
