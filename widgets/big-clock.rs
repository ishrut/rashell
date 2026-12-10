#!/usr/bin/env -S rashell widget run
//! A large clock and the date, centered, as a wallpaper script
//! (`rashell wallpaper set widget:big-clock`) or on the desktop. A click
//! shows or hides the seconds.
//!
//! ```cargo
//! [dependencies]
//! chrono = { version = "0.4", default-features = false, features = ["clock", "std"] }
//! ```
//!
//! ```rashell
//! name = "big-clock"
//! api = 1
//! surfaces = ["desktop"]
//! [params]
//! seconds = false
//! format = "%A %d %B"   # the date line, strftime
//! ```

use std::time::Duration;

use chrono::Local;
use rashell_widget::prelude::*;

/// 3x5 digits, `:` last.
const DIGITS: [[&str; 5]; 11] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    ["..#", "..#", "..#", "..#", "..#"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", "###", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", "..#", "..#", "..#"],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
    ["...", ".#.", "...", ".#.", "..."],
];

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    seconds: bool,
    format: String,
}

impl Default for Params {
    fn default() -> Self {
        Self { seconds: false, format: "%A %d %B".into() }
    }
}

struct BigClock {
    params: Params,
}

/// The largest scale at which `text` fits `area` (0 when it doesn't).
fn scale_for(text: &str, area: Rect) -> u16 {
    let n = text.chars().count() as u16;
    // each glyph is 3 pixels of 2 cells, a 1-pixel gap between glyphs
    let width_at = |s: u16| n * (3 * 2 * s) + n.saturating_sub(1) * 2 * s;
    (1..=8).rev().find(|s| width_at(*s) <= area.width && 5 * s + 2 <= area.height).unwrap_or(0)
}

impl RashellWidget for BigClock {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.every(Duration::from_secs(1));
        BigClock { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Timer(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Click { .. } => {
                self.params.seconds = !self.params.seconds;
                Redraw::Yes
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.max
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        buf.set_style(area, Style::new().bg(theme.bg));
        if area.is_empty() {
            return;
        }
        let now = Local::now();
        let time = now.format(if self.params.seconds { "%H:%M:%S" } else { "%H:%M" }).to_string();
        let scale = scale_for(&time, area);
        let width = time.chars().count() as u16 * 3 * 2 * scale + (time.chars().count() as u16).saturating_sub(1) * 2 * scale;
        let height = 5 * scale;
        let x0 = area.width.saturating_sub(width) / 2;
        let y0 = area.height.saturating_sub(height + 2) / 2;
        let mut x = x0;
        for c in time.chars() {
            let glyph = c.to_digit(10).map_or(10, |d| d as usize);
            for (py, row) in DIGITS[glyph].iter().enumerate() {
                for (px, pixel) in row.chars().enumerate() {
                    if pixel != '#' {
                        continue;
                    }
                    for dy in 0..scale {
                        for dx in 0..2 * scale {
                            let (cx, cy) = (x + px as u16 * 2 * scale + dx, y0 + py as u16 * scale + dy);
                            if let Some(cell) = buf.cell_mut((cx, cy)) {
                                cell.set_char('█').set_fg(theme.accent);
                            }
                        }
                    }
                }
            }
            x += 3 * 2 * scale + 2 * scale;
        }
        let date = now.format(&self.params.format).to_string();
        let y = (y0 + height + 1).min(area.height - 1);
        let dx = area.width.saturating_sub(date.chars().count() as u16) / 2;
        buf.set_stringn(dx, y, &date, area.width as usize, theme.dimmed());
        ui.hit(area, 0);
    }
}

fn main() {
    rashell_widget::run::<BigClock>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        Harness::<BigClock>::new("{}").assert_any_size().assert_desktop_any_size();
        Harness::<BigClock>::new(r#"{"seconds":true}"#).assert_desktop_any_size();
        assert_eq!(scale_for("12:34", Rect::new(0, 0, 200, 60)), 5);
        assert_eq!(scale_for("12:34", Rect::new(0, 0, 3, 3)), 0);
    }
}
