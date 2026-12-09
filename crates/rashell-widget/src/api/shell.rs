//! The shell itself: launcher, popups, wallpaper, session.

use serde::{Deserialize, Serialize};

/// State of the shell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shell {
    /// Version of rashell.
    pub version: String,
    /// The selected wallpaper.
    pub wallpaper: String,
    /// Every wallpaper name.
    pub wallpapers: Vec<String>,
    /// The user's name and host, for greetings.
    pub user: String,
    pub host: String,
}

/// Ends or pauses the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Session {
    Lock,
    Logout,
    Suspend,
    Hibernate,
    Reboot,
    Poweroff,
}

/// Shell actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellAction {
    /// Toggle (`None`), open or close the launcher.
    Launcher(Option<bool>),
    /// Asks another widget to open its popup (like `rashell popup <name>`).
    Activate(String),
    Session(Session),
    /// Reload the shell's configuration file.
    Reload,
    /// `set <name>`, `next` or `prev`.
    Wallpaper(String),
    /// Turns the monitors off until the next input.
    PowerOffMonitors,
}
