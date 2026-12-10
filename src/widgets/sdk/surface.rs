//! Surfaces: the places in the shell a widget draws into.

use serde::{Deserialize, Serialize};

/// Identifies one surface of a widget, unique for the widget's lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SurfaceId(pub u32);

/// Where a surface is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum SurfaceKind {
    /// A slot in the bar of `output` (connector name, `None` when the
    /// compositor doesn't name outputs). One row high, the width is the
    /// widget's choice, see [`RashellWidget::size`](crate::widgets::sdk::RashellWidget::size).
    /// In a `vertical` bar it is the other way round: as wide as the bar,
    /// the height is the widget's choice. With `peek`, show only an icon
    /// (the first word) until the pointer is over it: the shell sets it
    /// back to `false` while hovered. [`SurfaceInfo::extent`] and
    /// [`Ui::segment`](crate::widgets::sdk::Ui::segment) handle both.
    Bar {
        output: Option<String>,
        #[serde(default)]
        vertical: bool,
        #[serde(default)]
        peek: bool,
    },
    /// A popup the widget opened with [`Ctx::open_popup`](crate::widgets::sdk::Ctx::open_popup),
    /// under the surface `parent` when it was opened from one. Its size is
    /// fixed when it opens (`max`), it gets keyboard input.
    Popup { parent: Option<SurfaceId>, output: Option<String> },
    /// A panel on the desktop, below the windows (`[[desktop]]` in the
    /// shell's configuration). `name` tells several panels of the same
    /// widget apart. Its size is fixed by the configuration (`max`).
    Desktop { output: Option<String>, name: String },
}

/// A popup to open, see [`Ctx::open_popup`](crate::widgets::sdk::Ctx::open_popup).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PopupSpec {
    /// Shown in the popup's border.
    pub title: String,
    /// Size of the content in `(columns, rows)`, without the border.
    pub size: (u16, u16),
    /// Close when the pointer stays away from the popup (the shell's
    /// `popup_autoclose_ms`). Off while typing into it, for instance.
    pub autoclose: bool,
    /// Close on Esc. When `false` the widget gets Esc and closes the popup
    /// itself, e.g. to cancel a text field first.
    pub esc_closes: bool,
    /// A full-height panel on this side of the screen instead of a popup
    /// under the widget; `size.1` is then only a minimum.
    pub side: Option<Side>,
}

/// A side of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

impl PopupSpec {
    /// A popup of `size` cells closing on Esc and when the pointer leaves.
    pub fn new(title: impl Into<String>, size: (u16, u16)) -> Self {
        Self { title: title.into(), size, autoclose: true, esc_closes: true, side: None }
    }

    /// Makes it a full-height side panel of `width` columns.
    pub fn sidebar(mut self, side: Side) -> Self {
        self.side = Some(side);
        self
    }
}

/// A surface and the room it has.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceInfo {
    pub id: SurfaceId,
    pub kind: SurfaceKind,
    /// The largest size the shell accepts, `(columns, rows)`.
    pub max: (u16, u16),
}

impl SurfaceKind {
    /// A horizontal bar on `output`.
    pub fn bar(output: Option<String>) -> Self {
        Self::Bar { output, vertical: false, peek: false }
    }
}

impl SurfaceInfo {
    /// The output of the surface, if it is on a known one.
    pub fn output(&self) -> Option<&str> {
        match &self.kind {
            SurfaceKind::Bar { output, .. } | SurfaceKind::Popup { output, .. } | SurfaceKind::Desktop { output, .. } => output.as_deref(),
        }
    }

    pub fn is_bar(&self) -> bool {
        matches!(self.kind, SurfaceKind::Bar { .. })
    }

    pub fn is_popup(&self) -> bool {
        matches!(self.kind, SurfaceKind::Popup { .. })
    }

    pub fn is_desktop(&self) -> bool {
        matches!(self.kind, SurfaceKind::Desktop { .. })
    }

    /// A bar along a screen side.
    pub fn is_vertical(&self) -> bool {
        matches!(self.kind, SurfaceKind::Bar { vertical: true, .. })
    }

    /// Showing only an icon (see [`SurfaceKind::Bar`]).
    pub fn is_peek(&self) -> bool {
        matches!(self.kind, SurfaceKind::Bar { peek: true, .. })
    }

    /// The size a bar segment of `spans` takes on this surface (as
    /// [`Ui::segment`](crate::widgets::sdk::Ui::segment) draws it), within `max`.
    pub fn extent(&self, spans: &[ratatui::text::Span]) -> (u16, u16) {
        if !self.is_vertical() && !self.is_peek() {
            // drawn as is
            let width = crate::widgets::sdk::ui::width(spans).min(self.max.0);
            return (width, if width == 0 { 0 } else { 1.min(self.max.1) });
        }
        let words = crate::widgets::sdk::ui::visible_words(spans, self.is_peek());
        if words.is_empty() {
            return (0, 0);
        }
        if self.is_vertical() {
            (self.max.0, (words.len() as u16).min(self.max.1))
        } else {
            let width: usize = words.iter().map(|w| w.width()).sum::<usize>() + words.len() + 1;
            ((width.min(u16::MAX as usize) as u16).min(self.max.0), 1.min(self.max.1))
        }
    }

    /// Adds the extents of several segments along the bar.
    pub fn extent_sum(&self, extents: impl IntoIterator<Item = (u16, u16)>) -> (u16, u16) {
        let (mut along, mut across) = (0u16, 0u16);
        for (w, h) in extents {
            if self.is_vertical() {
                along = along.saturating_add(h);
                across = across.max(w);
            } else {
                along = along.saturating_add(w);
                across = across.max(h);
            }
        }
        if self.is_vertical() { (across.min(self.max.0), along.min(self.max.1)) } else { (along.min(self.max.0), across.min(self.max.1)) }
    }
}
