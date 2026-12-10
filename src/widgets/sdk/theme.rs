//! The shell's look, sent to every widget so it blends in.

use ratatui::style::{Color, Modifier, Style};
use serde::{Deserialize, Serialize};

use crate::widgets::sdk::cells::color;
use crate::widgets::sdk::icons::{self, IconSet, Icons};

/// Colors and icon set of the shell (`[theme]` and `icons` in its
/// configuration). Widgets get it in [`Ctx::theme`](crate::widgets::sdk::Ctx::theme) and
/// again with [`Event::Theme`](crate::widgets::sdk::Event::Theme) when it changes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    /// Background of the bar and popups.
    #[serde(with = "color")]
    pub bg: Color,
    /// Background of raised elements: hovered and selected rows.
    #[serde(with = "color")]
    pub surface: Color,
    #[serde(with = "color")]
    pub fg: Color,
    /// Secondary text.
    #[serde(with = "color")]
    pub dim: Color,
    #[serde(with = "color")]
    pub border: Color,
    #[serde(with = "color")]
    pub accent: Color,
    #[serde(with = "color")]
    pub red: Color,
    #[serde(with = "color")]
    pub green: Color,
    #[serde(with = "color")]
    pub yellow: Color,
    #[serde(with = "color")]
    pub blue: Color,
    #[serde(with = "color")]
    pub magenta: Color,
    #[serde(with = "color")]
    pub cyan: Color,
    pub icon_set: IconSet,
}

impl Default for Theme {
    /// Gruvbox dark, the shell's default.
    fn default() -> Self {
        Self {
            bg: Color::Rgb(0x1d, 0x20, 0x21),
            surface: Color::Rgb(0x32, 0x30, 0x2f),
            fg: Color::Rgb(0xeb, 0xdb, 0xb2),
            dim: Color::Rgb(0x92, 0x83, 0x74),
            border: Color::Rgb(0x50, 0x49, 0x45),
            accent: Color::Rgb(0xfe, 0x80, 0x19),
            red: Color::Rgb(0xfb, 0x49, 0x34),
            green: Color::Rgb(0xb8, 0xbb, 0x26),
            yellow: Color::Rgb(0xfa, 0xbd, 0x2f),
            blue: Color::Rgb(0x83, 0xa5, 0x98),
            magenta: Color::Rgb(0xd3, 0x86, 0x9b),
            cyan: Color::Rgb(0x8e, 0xc0, 0x7c),
            icon_set: IconSet::Unicode,
        }
    }
}

impl Theme {
    /// The glyphs of the shell's icon set.
    pub fn icons(&self) -> &'static Icons {
        icons::get(self.icon_set)
    }

    /// Plain text.
    pub fn text(&self) -> Style {
        Style::new().fg(self.fg)
    }

    /// Secondary text.
    pub fn dimmed(&self) -> Style {
        Style::new().fg(self.dim)
    }

    /// Highlighted: the active workspace, the focused item.
    pub fn highlight(&self) -> Style {
        Style::new().fg(self.bg).bg(self.accent).add_modifier(Modifier::BOLD)
    }

    /// Something under the pointer.
    pub fn hover(&self) -> Style {
        Style::new().bg(self.surface)
    }
}
