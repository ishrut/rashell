//! Compositor integration behind one interface.
//!
//! The bar, the launcher and the power menu talk to the compositor through
//! [`Backend`]: workspaces, windows, focusing, spawning, logging out. The
//! state is the same for every compositor ([`State`]), so components don't
//! know which one they run on.
//!
//! Only niri is implemented. On other compositors [`Generic`] is used:
//! workspace and window modules stay empty (hidden) and actions that need
//! the compositor report that they are unsupported, everything else works.
//! New backends go next to `niri.rs` and into [`detect`].

pub mod niri;

use std::sync::OnceLock;

/// A workspace, in compositor-independent terms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    pub id: u64,
    /// Position on its output, from 1.
    pub idx: u64,
    pub name: Option<String>,
    /// Connector name of the output, e.g. `DP-1`.
    pub output: Option<String>,
    /// The workspace shown on its output.
    pub is_active: bool,
    /// The workspace with keyboard focus (at most one).
    pub is_focused: bool,
    pub is_urgent: bool,
}

/// A toplevel window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: u64,
    pub title: Option<String>,
    pub app_id: Option<String>,
    pub workspace_id: Option<u64>,
    pub is_focused: bool,
    pub is_urgent: bool,
    /// Sort key of the window in its workspace (column, row for niri).
    pub order: (usize, usize),
}

/// What the compositor reports.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
}

impl State {
    pub fn focused_output(&self) -> Option<&str> {
        self.workspaces.iter().find(|w| w.is_focused).and_then(|w| w.output.as_deref())
    }

    /// Workspaces of `output`, or of the focused output when `None`, by index.
    pub fn output_workspaces(&self, output: Option<&str>) -> Vec<&Workspace> {
        let output = output.or_else(|| self.focused_output());
        let mut list: Vec<_> = self
            .workspaces
            .iter()
            .filter(|w| output.is_none() || w.output.as_deref() == output)
            .collect();
        list.sort_by_key(|w| w.idx);
        list
    }

    /// Windows of the workspace shown on `output` (the focused one when
    /// `None`), in layout order.
    pub fn workspace_windows(&self, output: Option<&str>) -> Vec<&Window> {
        let workspace = match output {
            Some(output) => self.workspaces.iter().find(|w| w.is_active && w.output.as_deref() == Some(output)),
            None => self.workspaces.iter().find(|w| w.is_focused),
        };
        let Some(ws) = workspace else { return Vec::new() };
        let mut list: Vec<_> = self.windows.iter().filter(|w| w.workspace_id == Some(ws.id)).collect();
        list.sort_by_key(|w| w.order);
        list
    }
}

/// A compositor rashell can talk to.
pub trait Backend: Send + Sync {
    /// Short name, e.g. `niri`.
    fn name(&self) -> &'static str;
    /// Follows the compositor's events forever, calling `update` with the
    /// new state after each change. Reconnects on its own.
    fn follow(&self, update: &mut dyn FnMut(&State));
    fn focus_workspace(&self, id: u64) -> Result<(), String>;
    /// Focuses the next (`down`) or previous workspace.
    fn cycle_workspace(&self, down: bool) -> Result<(), String>;
    fn focus_window(&self, id: u64) -> Result<(), String>;
    /// Starts a program so that it is not a child of rashell.
    fn spawn(&self, command: &[String]) -> Result<(), String>;
    fn power_off_monitors(&self) -> Result<(), String>;
    /// Ends the session.
    fn quit(&self) -> Result<(), String>;
}

/// Picks the backend for the running compositor.
pub fn detect() -> Box<dyn Backend> {
    if std::env::var_os("NIRI_SOCKET").is_some() {
        Box::new(niri::Niri)
    } else {
        Box::new(Generic)
    }
}

/// The backend of this process, detected on first use.
pub fn get() -> &'static dyn Backend {
    static BACKEND: OnceLock<Box<dyn Backend>> = OnceLock::new();
    BACKEND.get_or_init(detect).as_ref()
}

/// Runs a backend action, logging a failure.
fn report(what: &str, result: Result<(), String>) {
    if let Err(e) = result {
        crate::log::warn!("{} {what}: {e}", get().name());
    }
}

pub fn focus_workspace(id: u64) {
    report("focus workspace", get().focus_workspace(id));
}

pub fn cycle_workspace(down: bool) {
    report("switch workspace", get().cycle_workspace(down));
}

pub fn focus_window(id: u64) {
    report("focus window", get().focus_window(id));
}

pub fn power_off_monitors() {
    report("power off monitors", get().power_off_monitors());
}

pub fn quit() {
    report("quit", get().quit());
}

/// Runs a shell command line through the compositor.
pub fn spawn_sh(command: &str) {
    let command = ["sh".to_string(), "-c".into(), command.into()];
    if let Err(e) = get().spawn(&command) {
        crate::log::debug!("{} spawn failed ({e}), spawning directly", get().name());
        crate::ui::spawn_detached("sh", &["-c", command[2].as_str()]);
    }
}

/// Any compositor without a dedicated backend: no workspaces or windows.
pub struct Generic;

impl Backend for Generic {
    fn name(&self) -> &'static str {
        "generic"
    }

    fn follow(&self, update: &mut dyn FnMut(&State)) {
        update(&State::default());
        loop {
            std::thread::park();
        }
    }

    fn focus_workspace(&self, _: u64) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn cycle_workspace(&self, _: bool) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn focus_window(&self, _: u64) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn spawn(&self, command: &[String]) -> Result<(), String> {
        let (program, args) = command.split_first().ok_or("empty command")?;
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        crate::ui::spawn_detached(program, &args);
        Ok(())
    }

    fn power_off_monitors(&self) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn quit(&self) -> Result<(), String> {
        // ends the logind session, whatever the compositor
        let session = std::env::var("XDG_SESSION_ID").map_err(|_| "XDG_SESSION_ID is not set")?;
        crate::ui::spawn_detached("loginctl", &["terminate-session", &session]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ws(id: u64, idx: u64, output: &str, active: bool, focused: bool) -> Workspace {
        Workspace { id, idx, name: None, output: Some(output.into()), is_active: active, is_focused: focused, is_urgent: false }
    }

    fn win(id: u64, workspace: u64, column: usize) -> Window {
        Window { id, title: None, app_id: None, workspace_id: Some(workspace), is_focused: false, is_urgent: false, order: (column, 0) }
    }

    #[test]
    fn workspaces_and_windows_follow_the_output() {
        let state = State {
            workspaces: vec![ws(2, 2, "A", false, false), ws(1, 1, "A", true, true), ws(3, 1, "B", true, false)],
            windows: vec![win(10, 1, 2), win(11, 1, 1), win(12, 3, 1)],
        };
        assert_eq!(state.focused_output(), Some("A"));
        let ids = |list: Vec<&Workspace>| list.iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids(state.output_workspaces(None)), [1, 2]);
        assert_eq!(ids(state.output_workspaces(Some("B"))), [3]);
        let ids = |list: Vec<&Window>| list.iter().map(|w| w.id).collect::<Vec<_>>();
        assert_eq!(ids(state.workspace_windows(None)), [11, 10]);
        assert_eq!(ids(state.workspace_windows(Some("B"))), [12]);
        assert!(state.workspace_windows(Some("C")).is_empty());
    }

    #[test]
    fn generic_backend_refuses_compositor_actions() {
        assert!(Generic.focus_workspace(1).is_err());
        assert!(Generic.cycle_workspace(true).is_err());
    }
}
