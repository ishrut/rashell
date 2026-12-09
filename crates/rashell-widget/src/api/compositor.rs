//! Workspaces and windows, the same for every compositor.

use serde::{Deserialize, Serialize};

/// A workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: u64,
    /// Position on its output, from 1.
    pub idx: u64,
    pub name: Option<String>,
    /// Connector name of its output, e.g. `DP-1`.
    pub output: Option<String>,
    /// Shown on its output.
    pub is_active: bool,
    /// Has keyboard focus (at most one workspace).
    pub is_focused: bool,
    pub is_urgent: bool,
}

/// A toplevel window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub id: u64,
    pub title: Option<String>,
    pub app_id: Option<String>,
    pub workspace_id: Option<u64>,
    pub is_focused: bool,
    pub is_urgent: bool,
    /// Sort key in its workspace (column, row for niri).
    pub order: (usize, usize),
}

/// Workspaces and windows.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compositor {
    /// Short name of the compositor, e.g. `niri`.
    pub name: String,
    pub workspaces: Vec<Workspace>,
    pub windows: Vec<Window>,
}

impl Compositor {
    /// The output of the focused workspace.
    pub fn focused_output(&self) -> Option<&str> {
        self.workspaces.iter().find(|w| w.is_focused).and_then(|w| w.output.as_deref())
    }

    /// Workspaces of `output`, or of the focused output when `None`, by index.
    pub fn output_workspaces(&self, output: Option<&str>) -> Vec<&Workspace> {
        let output = output.or_else(|| self.focused_output());
        let mut list: Vec<_> = self.workspaces.iter().filter(|w| output.is_none() || w.output.as_deref() == output).collect();
        list.sort_by_key(|w| w.idx);
        list
    }

    /// Windows of the workspace shown on `output` (the focused workspace
    /// when `None`), in layout order.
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

    /// Whether a workspace has windows.
    pub fn occupied(&self, workspace: u64) -> bool {
        self.windows.iter().any(|w| w.workspace_id == Some(workspace))
    }
}

/// Compositor actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompositorAction {
    FocusWorkspace(u64),
    /// Focus the next (`down`) or previous workspace.
    CycleWorkspace { down: bool },
    FocusWindow(u64),
    /// Start a program (not as a child of the widget or the shell).
    Spawn(Vec<String>),
    /// Start a `sh -c` command line.
    SpawnShell(String),
    /// The next (`next`) or previous keyboard layout.
    SwitchLayout { next: bool },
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
        let state = Compositor {
            name: "niri".into(),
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
        assert!(state.occupied(1) && !state.occupied(2));
    }
}
