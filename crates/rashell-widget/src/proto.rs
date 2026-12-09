//! The wire protocol between the shell and a widget process.
//!
//! The shell starts a widget with one end of a Unix socket pair on the file
//! descriptor named by `RASHELL_WIDGET_FD` (3). Each message is a
//! little endian `u32` length followed by a [postcard] encoded [`HostMsg`]
//! (shell to widget) or [`WidgetMsg`] (widget to shell). A message that
//! doesn't decode, e.g. a variant added in a newer version, is skipped.
//!
//! [postcard]: https://docs.rs/postcard

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::api::{Action, Reply, StateUpdate, TopicKind};
use crate::cells::CellRun;
use crate::image::{ImageId, ImageSource};
use crate::launcher::{Item, Query};
use crate::surface::{PopupSpec, SurfaceId, SurfaceInfo};
use crate::theme::Theme;

/// Environment variable with the protocol's file descriptor.
pub const FD_ENV: &str = "RASHELL_WIDGET_FD";
/// The file descriptor the shell passes the socket on.
pub const FD: i32 = 3;
/// Messages larger than this are refused (16 MiB).
pub const MAX_LEN: usize = 16 << 20;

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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum HostMsg {
    /// The first message. `params` is JSON.
    Hello { api: u32, name: String, params: String, theme: Theme },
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum WidgetMsg {
    /// Answers [`HostMsg::Hello`].
    Ready { api: u32 },
    Subscribe(TopicKind),
    Unsubscribe(TopicKind),
    /// New content of a surface: `width * height` cells, of which `runs`
    /// changed. A frame with another size than the previous one has every cell.
    Frame { surface: SurfaceId, width: u16, height: u16, runs: Vec<CellRun> },
    /// An action, answered by [`HostMsg::Reply`] with the same `id`.
    /// `surface` is the surface whose input led to it, if any.
    Request { id: u64, surface: Option<SurfaceId>, action: Action },
    Log { level: Level, text: String },
    /// Opens a popup, under `parent` when given. The shell answers with
    /// [`HostMsg::SurfaceOpened`] of a [`Popup`](crate::SurfaceKind::Popup) surface.
    OpenPopup { parent: Option<SurfaceId>, spec: PopupSpec },
    /// Closes a popup surface.
    ClosePopup(SurfaceId),
    /// Decodes an image for [`Ui::image`](crate::Ui::image).
    LoadImage { id: ImageId, source: ImageSource },
    /// The image is no longer needed.
    DropImage(ImageId),
    /// Results of a launcher query. Several answers to one query replace
    /// each other (a provider can answer quickly, then completely).
    Results { query: u64, items: Vec<Item> },
}

/// Writes one message.
pub fn write<T: Serialize>(out: &mut impl Write, msg: &T) -> io::Result<()> {
    let bytes = postcard::to_stdvec(msg).map_err(io::Error::other)?;
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(&bytes);
    out.write_all(&frame)?;
    out.flush()
}

/// Reads one message's bytes. `None` at the end of the stream.
pub fn read_frame(input: &mut impl Read) -> io::Result<Option<Vec<u8>>> {
    let mut len = [0; 4];
    match input.read_exact(&mut len) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_LEN {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("message of {len} bytes")));
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

/// Decodes a message read with [`read_frame`].
pub fn decode<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    postcard::from_bytes(bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Compositor, CompositorAction, ShellAction, Workspace};
    use crate::cells::CellData;
    use crate::surface::SurfaceKind;

    fn round_trip<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(msg: T) {
        let mut buf = Vec::new();
        write(&mut buf, &msg).unwrap();
        let mut input = buf.as_slice();
        let bytes = read_frame(&mut input).unwrap().unwrap();
        assert_eq!(decode::<T>(&bytes).unwrap(), msg);
        assert!(read_frame(&mut input).unwrap().is_none());
    }

    #[test]
    fn messages_round_trip() {
        let surface = SurfaceInfo { id: SurfaceId(3), kind: SurfaceKind::Bar { output: Some("DP-1".into()) }, max: (80, 1) };
        round_trip(HostMsg::Hello { api: 1, name: "clock".into(), params: "{\"format\":\"%H\"}".into(), theme: Theme::default() });
        round_trip(HostMsg::SurfaceOpened(surface));
        round_trip(HostMsg::Input { surface: SurfaceId(1), input: Input::Click { x: 2, y: 0, button: Button::Right } });
        round_trip(HostMsg::Input { surface: SurfaceId(1), input: Input::Hover(None) });
        round_trip(HostMsg::Reply { id: 9, result: Err("nope".into()) });
        let compositor = Compositor {
            name: "niri".into(),
            workspaces: vec![Workspace { id: 1, idx: 1, name: None, output: None, is_active: true, is_focused: true, is_urgent: false }],
            windows: vec![],
        };
        round_trip(HostMsg::State(StateUpdate::Compositor(compositor)));
        round_trip(WidgetMsg::Frame {
            surface: SurfaceId(1),
            width: 4,
            height: 1,
            runs: vec![CellRun { x: 1, y: 0, cells: vec![CellData { symbol: "é".into(), fg: 5, bg: 0x1ff_ffff, modifier: 1 }] }],
        });
        round_trip(WidgetMsg::Request { id: 1, surface: None, action: CompositorAction::Spawn(vec!["foot".into()]).into() });
        round_trip(WidgetMsg::Request { id: 2, surface: Some(SurfaceId(1)), action: ShellAction::Activate("clock".into()).into() });
    }

    #[test]
    fn oversized_and_truncated_frames_are_errors() {
        let mut input: &[u8] = &u32::MAX.to_le_bytes();
        assert!(read_frame(&mut input).is_err());
        let mut input: &[u8] = &[5, 0, 0, 0, 1, 2];
        assert!(read_frame(&mut input).is_err());
        assert!(decode::<HostMsg>(&[200, 1, 2]).is_err());
    }
}
