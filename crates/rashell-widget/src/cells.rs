//! Cell diffs between a widget and the shell.
//!
//! A widget renders each surface into a ratatui [`Buffer`]. Only the cells
//! that changed since the previous frame are sent, as [`CellRun`]s of
//! consecutive cells in a row. The encoding is independent of ratatui's own
//! types, so a widget and the shell don't need the same ratatui version.

use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};
use serde::{Deserialize, Serialize};

/// One cell, as sent over the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellData {
    pub symbol: String,
    /// See [`color_to_u32`].
    pub fg: u32,
    pub bg: u32,
    pub modifier: u16,
}

impl CellData {
    fn from_cell(cell: &Cell) -> Self {
        Self {
            symbol: cell.symbol().to_string(),
            fg: color_to_u32(cell.fg),
            bg: color_to_u32(cell.bg),
            modifier: cell.modifier.bits(),
        }
    }

    fn apply(&self, cell: &mut Cell) {
        cell.reset();
        cell.set_symbol(&self.symbol);
        cell.fg = color_from_u32(self.fg);
        cell.bg = color_from_u32(self.bg);
        cell.modifier = Modifier::from_bits_truncate(self.modifier);
    }
}

/// Consecutive cells of one row, starting at `(x, y)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CellRun {
    pub x: u16,
    pub y: u16,
    pub cells: Vec<CellData>,
}

/// The runs turning `prev` into `next`. Every cell is sent when there is no
/// previous buffer or its size differs.
pub fn diff(prev: Option<&Buffer>, next: &Buffer) -> Vec<CellRun> {
    let area = next.area;
    let prev = prev.filter(|p| p.area == area);
    let mut runs = Vec::new();
    for y in 0..area.height {
        let mut run: Option<CellRun> = None;
        for x in 0..area.width {
            let pos = (area.x + x, area.y + y);
            let cell = &next[pos];
            if prev.is_some_and(|p| p[pos] == *cell) {
                if let Some(run) = run.take() {
                    runs.push(run);
                }
                continue;
            }
            run.get_or_insert_with(|| CellRun { x, y, cells: Vec::new() }).cells.push(CellData::from_cell(cell));
        }
        runs.extend(run);
    }
    runs
}

/// Applies runs to `buf`, in buffer-local coordinates. Cells outside of the
/// buffer are ignored.
pub fn apply(buf: &mut Buffer, runs: &[CellRun]) {
    let area = buf.area;
    for run in runs {
        for (i, data) in run.cells.iter().enumerate() {
            let (x, y) = (run.x as usize + i, run.y);
            if x >= area.width as usize || y >= area.height {
                break;
            }
            if let Some(cell) = buf.cell_mut((area.x + x as u16, area.y + y)) {
                data.apply(cell);
            }
        }
    }
}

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

/// `#[serde(with = "rashell_widget::cells::color")]` for [`Color`] fields.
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
    use ratatui::style::Style;

    #[test]
    fn colors_round_trip() {
        for color in [Color::Reset, Color::Red, Color::White, Color::Indexed(0), Color::Indexed(255), Color::Rgb(1, 2, 3), Color::Rgb(0, 0, 0)] {
            assert_eq!(color_from_u32(color_to_u32(color)), color);
        }
    }

    #[test]
    fn diff_then_apply_reproduces_the_buffer() {
        let mut prev = empty(10, 3);
        prev.set_string(0, 0, "hello", Style::new().fg(Color::Red));
        let mut next = prev.clone();
        next.set_string(2, 1, "wide 漢字", Style::new().bg(Color::Rgb(9, 8, 7)));
        next.set_string(9, 2, "x", Style::new());

        // full frame onto an empty buffer
        let mut copy = empty(10, 3);
        apply(&mut copy, &diff(None, &next));
        assert_eq!(copy, next);

        // only the changes onto the previous frame
        let runs = diff(Some(&prev), &next);
        assert!(runs.iter().all(|r| r.y != 0), "row 0 didn't change");
        let mut copy = prev.clone();
        apply(&mut copy, &runs);
        assert_eq!(copy, next);
        assert!(diff(Some(&next), &next).is_empty());
    }

    #[test]
    fn apply_ignores_cells_outside() {
        let mut buf = empty(2, 1);
        apply(&mut buf, &[CellRun { x: 1, y: 5, cells: vec![CellData { symbol: "a".into(), fg: 0, bg: 0, modifier: 0 }] }]);
        apply(&mut buf, &[CellRun { x: 1, y: 0, cells: vec![CellData { symbol: "a".into(), fg: 0, bg: 0, modifier: 0 }; 3] }]);
        assert_eq!(buf[(1, 0)].symbol(), "a");
        apply(&mut empty(0, 0), &diff(None, &next_of(3, 3)));
    }

    fn next_of(w: u16, h: u16) -> Buffer {
        let mut b = empty(w, h);
        b.set_string(0, 0, "abc", Style::new());
        b
    }
}
