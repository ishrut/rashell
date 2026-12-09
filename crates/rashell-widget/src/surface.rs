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
    /// widget's choice, see [`RashellWidget::size`](crate::RashellWidget::size).
    Bar { output: Option<String> },
    /// A popup the widget opened with [`Ctx::open_popup`](crate::Ctx::open_popup),
    /// under the surface `parent` when it was opened from one. Its size is
    /// fixed when it opens (`max`), it gets keyboard input.
    Popup { parent: Option<SurfaceId>, output: Option<String> },
    /// A panel on the desktop, below the windows (`[[desktop]]` in the
    /// shell's configuration). `name` tells several panels of the same
    /// widget apart. Its size is fixed by the configuration (`max`).
    Desktop { output: Option<String>, name: String },
}

/// A popup to open, see [`Ctx::open_popup`](crate::Ctx::open_popup).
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
}

impl PopupSpec {
    /// A popup of `size` cells closing on Esc and when the pointer leaves.
    pub fn new(title: impl Into<String>, size: (u16, u16)) -> Self {
        Self { title: title.into(), size, autoclose: true, esc_closes: true }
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

impl SurfaceInfo {
    /// The output of the surface, if it is on a known one.
    pub fn output(&self) -> Option<&str> {
        match &self.kind {
            SurfaceKind::Bar { output } | SurfaceKind::Popup { output, .. } | SurfaceKind::Desktop { output, .. } => output.as_deref(),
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
}
