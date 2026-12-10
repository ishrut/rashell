//! What passes between the shell and a widget's thread: input on its
//! surfaces, and the messages each side sends the other.
//!
//! The shell sends [`HostMsg`]s into the widget's channel; the widget's
//! [`Ctx`](super::Ctx) hands [`WidgetMsg`]s to the shell with a direct
//! call on the widget's thread.

use ratatui::buffer::Buffer;
use serde::{Deserialize, Serialize};

use crate::widgets::sdk::api::{Reply, StateUpdate, TopicKind};
use crate::widgets::sdk::image::{ImageId, ImageSource};
use crate::widgets::sdk::launcher::{Item, Query};
use crate::widgets::sdk::surface::{PopupSpec, SurfaceId, SurfaceInfo};
use crate::widgets::sdk::theme::Theme;

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// A key, for popups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum KeyCode {
    Char(char),
    Enter,
    Esc,
    Backspace,
    Delete,
    Tab,
    BackTab,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
}

/// A key press with its modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Key {
    pub code: KeyCode,
    /// [`Key::SHIFT`], [`Key::CTRL`], [`Key::ALT`], [`Key::SUPER`].
    pub modifiers: u8,
}

impl Key {
    pub const SHIFT: u8 = 1;
    pub const CTRL: u8 = 2;
    pub const ALT: u8 = 4;
    pub const SUPER: u8 = 8;

    pub fn new(code: KeyCode) -> Self {
        Self { code, modifiers: 0 }
    }

    pub fn ctrl(&self) -> bool {
        self.modifiers & Self::CTRL != 0
    }

    pub fn alt(&self) -> bool {
        self.modifiers & Self::ALT != 0
    }

    pub fn shift(&self) -> bool {
        self.modifiers & Self::SHIFT != 0
    }
}

/// Input on a surface, positions in cells relative to the surface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Input {
    Click { x: u16, y: u16, button: Button },
    /// Positive steps scroll down.
    Scroll { x: u16, y: u16, steps: i32 },
    /// The pointer moved to a cell, or left the surface.
    Hover(Option<(u16, u16)>),
    /// A key pressed in a popup.
    Key(Key),
}

/// Severity of a [`WidgetMsg::Log`] line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
}

/// From the shell to a widget.
// one at a time through a channel: their size doesn't matter
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum HostMsg {
    SurfaceOpened(SurfaceInfo),
    /// The room a surface has changed.
    SurfaceChanged(SurfaceInfo),
    SurfaceClosed(SurfaceId),
    State(StateUpdate),
    Input { surface: SurfaceId, input: Input },
    Reply { id: u64, result: Result<Reply, String> },
    Theme(Theme),
    /// New params (JSON) after the configuration changed.
    Params(String),
    /// A message for the widget from `rashell msg widget send` (JSON).
    External(String),
    /// Exit now.
    Shutdown,
    /// The user asked for the widget, e.g. `rashell popup <name>` bound to
    /// a key: open its popup, on `output` when given.
    Activate { output: Option<String> },
    /// A launcher query, for providers.
    Query(Query),
    /// An image from [`WidgetMsg::LoadImage`] is ready (`ok`) or failed.
    ImageLoaded { id: ImageId, ok: bool },
    /// The user chose an item of this provider: run `action` (`"default"`
    /// for Enter or a click).
    Choose { item: String, action: String },
}

/// From a widget to the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum WidgetMsg {
    /// The widget was created and handles messages from now on.
    Ready,
    Subscribe(TopicKind),
    Unsubscribe(TopicKind),
    /// New content of a surface.
    Frame { surface: SurfaceId, buffer: Buffer },
    Log { level: Level, text: String },
    /// Opens a popup, under `parent` when given. The shell answers with
    /// [`HostMsg::SurfaceOpened`] of a [`Popup`](crate::widgets::sdk::SurfaceKind::Popup) surface.
    OpenPopup { parent: Option<SurfaceId>, spec: PopupSpec },
    /// Closes a popup surface.
    ClosePopup(SurfaceId),
    /// Decodes an image for [`Ui::image`](crate::widgets::sdk::Ui::image).
    LoadImage { id: ImageId, source: ImageSource },
    /// The image is no longer needed.
    DropImage(ImageId),
    /// Results of a launcher query. Several answers to one query replace
    /// each other (a provider can answer quickly, then completely).
    Results { query: u64, items: Vec<Item> },
}
