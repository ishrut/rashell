//! Cell helpers: empty buffers, and colors packed into a `u32` (for the
//! theme's serialization).

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};

/// A buffer of `width * height` cells at the origin.
pub fn empty(width: u16, height: u16) -> Buffer {
    Buffer::empty(Rect::new(0, 0, width, height))
}

const RGB: u32 = 1 << 24;
const INDEXED: u32 = 1 << 8;

/// Packs a color: `0` reset, `1..=16` the named colors, `0x100 | i` indexed,
/// `0x1000000 | rgb` true color.
pub fn color_to_u32(color: Color) -> u32 {
    match color {
        Color::Reset => 0,
        Color::Black => 1,
        Color::Red => 2,
        Color::Green => 3,
        Color::Yellow => 4,
        Color::Blue => 5,
        Color::Magenta => 6,
        Color::Cyan => 7,
        Color::Gray => 8,
        Color::DarkGray => 9,
        Color::LightRed => 10,
        Color::LightGreen => 11,
        Color::LightYellow => 12,
        Color::LightBlue => 13,
        Color::LightMagenta => 14,
        Color::LightCyan => 15,
        Color::White => 16,
        Color::Indexed(i) => INDEXED | u32::from(i),
        Color::Rgb(r, g, b) => RGB | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
    }
}

/// Inverse of [`color_to_u32`]. Unknown values are [`Color::Reset`].
pub fn color_from_u32(value: u32) -> Color {
    const NAMED: [Color; 17] = [
        Color::Reset,
        Color::Black,
        Color::Red,
        Color::Green,
        Color::Yellow,
        Color::Blue,
        Color::Magenta,
        Color::Cyan,
        Color::Gray,
        Color::DarkGray,
        Color::LightRed,
        Color::LightGreen,
        Color::LightYellow,
        Color::LightBlue,
        Color::LightMagenta,
        Color::LightCyan,
        Color::White,
    ];
    if value & RGB != 0 {
        Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
    } else if value & INDEXED != 0 {
        Color::Indexed(value as u8)
    } else {
        NAMED.get(value as usize).copied().unwrap_or(Color::Reset)
    }
}

/// `#[serde(with = "crate::widgets::kit::cells::color")]` for [`Color`] fields.
pub mod color {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(color: &Color, s: S) -> Result<S::Ok, S::Error> {
        color_to_u32(*color).serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Color, D::Error> {
        u32::deserialize(d).map(color_from_u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_round_trip() {
        for color in [Color::Reset, Color::Red, Color::White, Color::Indexed(0), Color::Indexed(255), Color::Rgb(1, 2, 3), Color::Rgb(0, 0, 0)] {
            assert_eq!(color_from_u32(color_to_u32(color)), color);
        }
    }
}
