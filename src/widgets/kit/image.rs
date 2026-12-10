//! Pictures in widgets: icons, files and raw pixels.
//!
//! [`Ctx::load_image`](crate::widgets::kit::Ctx::load_image) hands a source to the shell,
//! which decodes it once (icon theme lookup, PNG, JPEG, SVG) and answers
//! with [`Event::ImageLoaded`](crate::widgets::kit::Event::ImageLoaded).
//! [`Ui::image`](crate::widgets::kit::Ui::image) then shows it in any rectangle of
//! cells: the widget draws placeholder cells, the shell puts the picture
//! there, scaled crisply to the pixels of those cells.
//! [`Ui::image_blocks`](crate::widgets::kit::Ui::image_blocks) draws it with half-block
//! characters instead, two pixels per cell, for a terminal look.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use serde::{Deserialize, Serialize};

/// Identifies an image of a widget.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ImageId(pub u32);

/// Where an image comes from.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImageSource {
    /// An icon of the icon theme by name (`firefox`, `audio-headset`), or
    /// an absolute path.
    Icon(String),
    /// A PNG, JPEG or SVG file; `file://` URLs work too.
    File(String),
    /// Straight RGBA pixels, row by row.
    Rgba { width: u32, height: u32, data: Vec<u8> },
}

/// First character of a placeholder cell (the same encoding as raclettui's
/// image widget, so the shell only rewrites the image id).
pub(crate) const MARKER: char = '\u{10EEEE}';
/// First character of a half-block placeholder.
pub(crate) const BLOCK_MARKER: char = '\u{10EEED}';
const SELECTOR: u32 = 0xE0100;
const BASE: u32 = 240;

/// The symbol of the placeholder for tile `(row, col)`.
#[cfg(test)]
pub(crate) fn placeholder(row: u32, col: u32) -> String {
    placeholder_with(MARKER, row, col)
}

fn placeholder_with(marker: char, row: u32, col: u32) -> String {
    let digit = |d: u32| char::from_u32(SELECTOR + d).unwrap_or('\u{E0100}');
    let (row, col) = (row.min(BASE * BASE - 1), col.min(BASE * BASE - 1));
    [marker, digit(row / BASE), digit(row % BASE), digit(col / BASE), digit(col % BASE)].iter().collect()
}

/// The tile `(row, col)` of a placeholder symbol.
pub fn decode_placeholder(symbol: &str) -> Option<(u32, u32)> {
    decode_with(MARKER, symbol)
}

/// The tile `(row, col)` of a half-block placeholder symbol.
pub fn decode_block_placeholder(symbol: &str) -> Option<(u32, u32)> {
    decode_with(BLOCK_MARKER, symbol)
}

fn decode_with(marker: char, symbol: &str) -> Option<(u32, u32)> {
    let mut chars = symbol.chars();
    if chars.next()? != marker {
        return None;
    }
    let mut digits = [0; 4];
    for d in &mut digits {
        let v = (chars.next()? as u32).checked_sub(SELECTOR)?;
        if v >= BASE {
            return None;
        }
        *d = v;
    }
    chars.next().is_none().then_some((digits[0] * BASE + digits[1], digits[2] * BASE + digits[3]))
}

/// The id a placeholder's foreground carries.
pub fn placeholder_id(color: Color) -> Option<u32> {
    match color {
        Color::Rgb(r, g, b) => Some(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)),
        _ => None,
    }
}

/// The foreground carrying image id `id`.
pub fn id_color(id: u32) -> Color {
    Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8)
}

/// Writes the placeholder cells of image `id` into `rect` of `buf`.
pub(crate) fn draw(buf: &mut Buffer, rect: Rect, id: ImageId) {
    draw_with(MARKER, buf, rect, id);
}

/// Writes half-block placeholder cells of image `id` into `rect` of `buf`.
pub(crate) fn draw_blocks(buf: &mut Buffer, rect: Rect, id: ImageId) {
    draw_with(BLOCK_MARKER, buf, rect, id);
}

fn draw_with(marker: char, buf: &mut Buffer, rect: Rect, id: ImageId) {
    let rect = rect.intersection(buf.area);
    for row in 0..rect.height {
        for col in 0..rect.width {
            if let Some(cell) = buf.cell_mut((rect.x + col, rect.y + row)) {
                cell.reset();
                cell.set_symbol(&placeholder_with(marker, u32::from(row), u32::from(col)));
                cell.fg = id_color(id.0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_round_trip() {
        for (r, c) in [(0, 0), (3, 239), (240, 1000)] {
            assert_eq!(decode_placeholder(&placeholder(r, c)), Some((r, c)));
        }
        assert_eq!(decode_placeholder("a"), None);
        // the two kinds don't mix
        let block = placeholder_with(BLOCK_MARKER, 3, 4);
        assert_eq!((decode_block_placeholder(&block), decode_placeholder(&block)), (Some((3, 4)), None));
        assert_eq!(placeholder_id(id_color(0x12_3456)), Some(0x12_3456));
        let mut buf = Buffer::empty(Rect::new(0, 0, 3, 2));
        draw(&mut buf, Rect::new(1, 0, 5, 5), ImageId(7));
        assert_eq!(decode_placeholder(buf[(2, 1)].symbol()), Some((1, 1)));
        assert_eq!(placeholder_id(buf[(2, 1)].fg), Some(7));
        assert_eq!(buf[(0, 0)].symbol(), " ");
    }
}
