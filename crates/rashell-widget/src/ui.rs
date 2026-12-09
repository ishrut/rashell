//! Drawing helpers that look like the rest of the shell.
//!
//! The helpers follow the shell's [`Theme`] and are part of the stable API:
//! their signatures don't change within an API version. Plain ratatui
//! drawing into the buffer works too; [`Ui::hit`] makes any area clickable.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use crate::theme::Theme;

/// Passed to [`RashellWidget::render`](crate::RashellWidget::render): the
/// theme, where the pointer is, and the clickable areas drawn.
#[derive(Debug, Clone)]
pub struct Ui {
    theme: Theme,
    hover: Option<Position>,
    hits: Vec<(Rect, u64)>,
}

impl Ui {
    pub fn new(theme: Theme, hover: Option<Position>) -> Self {
        Self { theme, hover, hits: Vec::new() }
    }

    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The cell under the pointer, if it is over this surface.
    pub fn hover(&self) -> Option<Position> {
        self.hover
    }

    /// Whether the pointer is over `rect`.
    pub fn hovered(&self, rect: Rect) -> bool {
        self.hover.is_some_and(|p| rect.contains(p))
    }

    /// Makes `rect` clickable: clicks, scrolls and hovers over it carry `id`
    /// as their `hit`. Later areas are on top of earlier ones.
    pub fn hit(&mut self, rect: Rect, id: u64) {
        if !rect.is_empty() {
            self.hits.push((rect, id));
        }
    }

    /// The id of the topmost area at `pos`.
    pub fn hit_at(&self, pos: Position) -> Option<u64> {
        self.hits.iter().rev().find(|(rect, _)| rect.contains(pos)).map(|(_, id)| *id)
    }

    /// Draws `spans` at `(x, y)` as one bar segment, highlighted while
    /// hovered, clickable as `id`. Returns the width drawn (clipped to the
    /// buffer).
    pub fn segment(&mut self, buf: &mut Buffer, x: u16, y: u16, spans: &[Span], id: Option<u64>) -> u16 {
        let area = buf.area;
        if y >= area.bottom() || x >= area.right() {
            return 0;
        }
        let mut cx = x;
        for span in spans {
            let (nx, _) = buf.set_span(cx, y, span, area.right().saturating_sub(cx));
            cx = nx;
        }
        let rect = Rect::new(x, y, cx - x, 1);
        if id.is_some() && self.hovered(rect) {
            buf.set_style(rect, self.theme.hover());
        }
        if let Some(id) = id {
            self.hit(rect, id);
        }
        rect.width
    }

    /// Shows a loaded image (see [`Ctx::load_image`](crate::Ctx::load_image))
    /// in `rect`, scaled to fit its cells and keeping its aspect ratio.
    pub fn image(&mut self, buf: &mut Buffer, rect: Rect, id: crate::image::ImageId) {
        crate::image::draw(buf, rect, id);
    }

    /// Draws a clickable `[label]` button at `(x, y)`, returns its width.
    pub fn button(&mut self, buf: &mut Buffer, x: u16, y: u16, label: &str, id: u64, active: bool) -> u16 {
        let text = format!("[{label}]");
        let rect = Rect::new(x, y, text.chars().count() as u16, 1).intersection(buf.area);
        if rect.is_empty() {
            return 0;
        }
        let style = if self.hovered(rect) {
            Style::new().fg(self.theme.bg).bg(self.theme.accent)
        } else if active {
            Style::new().fg(self.theme.accent).add_modifier(Modifier::BOLD)
        } else {
            self.theme.text()
        };
        buf.set_stringn(rect.x, rect.y, &text, rect.width as usize, style);
        self.hit(rect, id);
        rect.width
    }

    /// Draws a selectable full width row, highlighted when selected or hovered.
    pub fn row(&mut self, buf: &mut Buffer, rect: Rect, line: Line, id: u64, selected: bool) {
        let rect = rect.intersection(buf.area);
        if rect.is_empty() {
            return;
        }
        let style = if selected {
            self.theme.hover().add_modifier(Modifier::BOLD)
        } else if self.hovered(rect) {
            self.theme.hover()
        } else {
            Style::new()
        };
        buf.set_style(rect, style);
        buf.set_line(rect.x, rect.y, &line, rect.width);
        self.hit(rect, id);
    }

    /// Plain text.
    pub fn text(&self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), self.theme.text())
    }

    /// Secondary text.
    pub fn dim(&self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), self.theme.dimmed())
    }

    /// The clickable areas drawn so far.
    pub(crate) fn into_hits(self) -> Vec<(Rect, u64)> {
        self.hits
    }
}

/// A horizontal gauge like `━━━━━━──────` of `width` cells.
pub fn gauge(width: u16, fraction: f32, fill: ratatui::style::Color, empty: ratatui::style::Color) -> Vec<Span<'static>> {
    let filled = ((fraction.clamp(0.0, 1.0) * f32::from(width)).round() as u16).min(width);
    vec![
        Span::styled("━".repeat(usize::from(filled)), Style::new().fg(fill)),
        Span::styled("─".repeat(usize::from(width - filled)), Style::new().fg(empty)),
    ]
}

/// Keeps `selected` visible in a list of `visible` rows, returns the first row.
pub fn scroll_offset(offset: &mut usize, selected: usize, visible: usize) -> usize {
    if selected < *offset {
        *offset = selected;
    } else if visible > 0 && selected >= *offset + visible {
        *offset = selected + 1 - visible;
    }
    *offset
}

/// Formats milliseconds as `m:ss`.
pub fn clock(millis: u64) -> String {
    let secs = millis / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Truncates `text` to `width` characters, ending it with an ellipsis.
pub fn ellipsize(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    if width > 0 {
        out.push('…');
    }
    out
}

/// Width in cells of spans.
pub fn width(spans: &[Span]) -> u16 {
    spans.iter().map(|s| s.width()).sum::<usize>().min(u16::MAX as usize) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_handle_any_buffer() {
        for (w, h) in [(0, 0), (1, 1), (3, 1), (20, 4)] {
            let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
            let mut ui = Ui::new(Theme::default(), Some(Position::new(1, 0)));
            let spans = [ui.text("hello"), ui.dim(" world")];
            ui.segment(&mut buf, 0, 0, &spans, Some(1));
            ui.segment(&mut buf, 25, 7, &spans, Some(2));
            ui.button(&mut buf, 2, 0, "ok", 3, true);
            ui.row(&mut buf, Rect::new(0, 1, 50, 1), Line::from("row"), 4, false);
        }
    }

    #[test]
    fn hits_are_topmost_first() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut ui = Ui::new(Theme::default(), None);
        let w = ui.segment(&mut buf, 0, 0, &[Span::raw("abcd")], Some(1));
        assert_eq!(w, 4);
        ui.hit(Rect::new(2, 0, 1, 1), 2);
        assert_eq!(ui.hit_at(Position::new(0, 0)), Some(1));
        assert_eq!(ui.hit_at(Position::new(2, 0)), Some(2));
        assert_eq!(ui.hit_at(Position::new(5, 0)), None);
    }

    #[test]
    fn gauges_and_offsets() {
        let spans = gauge(10, 0.3, ratatui::style::Color::Red, ratatui::style::Color::Blue);
        assert_eq!(width(&spans), 10);
        assert_eq!(gauge(0, 2.0, ratatui::style::Color::Red, ratatui::style::Color::Blue).len(), 2);
        let mut offset = 0;
        assert_eq!(scroll_offset(&mut offset, 12, 5), 8);
        assert_eq!(scroll_offset(&mut offset, 3, 5), 3);
        assert_eq!(clock(83_000), "1:23");
    }

    #[test]
    fn ellipsize_cuts() {
        assert_eq!(ellipsize("hello", 10), "hello");
        assert_eq!(ellipsize("hello", 3), "he…");
        assert_eq!(ellipsize("hello", 0), "");
    }
}
