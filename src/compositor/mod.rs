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
    /// Its size in logical pixels, when known.
    pub size: Option<(u32, u32)>,
}

/// What the compositor reports.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
    /// Keyboard layout names, and the index of the current one.
    pub keyboard_layouts: Vec<String>,
    pub current_layout: usize,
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
    /// Switches to the next (`next`) or previous keyboard layout.
    fn switch_layout(&self, next: bool) -> Result<(), String>;
    /// Every output (on or off) and how it is set up.
    fn output_states(&self) -> Vec<(String, crate::core::config::OutputSettings)> {
        Vec::new()
    }
    /// Changes how an output is set up, until the compositor restarts.
    fn configure_output(&self, _name: &str, _settings: &crate::core::config::OutputSettings) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }
    /// The name of the active keyboard layout.
    fn keyboard_layout(&self) -> Option<String> {
        None
    }
    /// Logical sizes of the outputs, by name.
    fn output_sizes(&self) -> Vec<(String, (u32, u32))> {
        Vec::new()
    }
    /// Takes a screenshot: `screen`, `window`, or anything else to choose
    /// an area interactively.
    fn screenshot(&self, kind: &str) -> Result<(), String>;
    /// Lets the user click a pixel, returns its color (0 to 1), `None` if cancelled.
    fn pick_color(&self) -> Result<Option<[f64; 3]>, String>;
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

/// Runs a shell command line through the compositor.
pub fn spawn_sh(command: &str) {
    let command = ["sh".to_string(), "-c".into(), command.into()];
    if let Err(e) = get().spawn(&command) {
        crate::core::log::debug!("{} spawn failed ({e}), spawning directly", get().name());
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

    fn switch_layout(&self, _: bool) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn screenshot(&self, _: &str) -> Result<(), String> {
        Err("not supported on this compositor".into())
    }

    fn pick_color(&self) -> Result<Option<[f64; 3]>, String> {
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

    #[test]
    fn generic_backend_refuses_compositor_actions() {
        assert!(Generic.focus_workspace(1).is_err());
        assert!(Generic.cycle_workspace(true).is_err());
    }
}
