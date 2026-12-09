//! The system tray: StatusNotifierItems of applications.

use serde::{Deserialize, Serialize};

/// How an item wants to be shown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayIcon {
    /// An icon theme name, with the item's own theme directory if any.
    Name { name: String, theme_path: Option<String> },
    /// Straight RGBA pixels (the largest the item sent).
    Pixels { width: u32, height: u32, data: Vec<u8> },
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayItem {
    /// Identifies the item in actions (`bus name` + object path).
    pub id: String,
    /// The application's id, e.g. `nm-applet`.
    pub app: String,
    pub title: String,
    pub tooltip: String,
    /// `Active`, `Passive` (may be hidden) or `NeedsAttention`.
    pub status: String,
    pub icon: TrayIcon,
    /// It has a menu (right click).
    pub has_menu: bool,
    /// Left click shows the menu instead of activating.
    pub menu_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tray {
    pub items: Vec<TrayItem>,
}

/// An entry of an item's menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuEntry {
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub separator: bool,
    /// `Some(checked)` for check boxes and radio buttons.
    pub toggle: Option<bool>,
    pub children: Vec<MenuEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrayAction {
    /// A left click.
    Activate(String),
    /// A middle click.
    SecondaryActivate(String),
    /// Scrolls over the item.
    Scroll(String, i32),
    /// The item's menu, answered with [`Reply::Menu`](super::Reply::Menu).
    Menu(String),
    /// Clicks a menu entry.
    MenuClick(String, i32),
}
