//! Drawing helpers that look like the rest of the shell, following
//! `docs/design/ui-style.md`: list rows, section headings, buttons, key
//! hints and empty states.
//!
//! The helpers follow the shell's [`Theme`] and are part of the stable API:
//! their signatures don't change within an API version. Plain ratatui
//! drawing into the buffer works too; [`Ui::hit`] makes any area clickable.

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use crate::widgets::kit::theme::Theme;

/// Passed to [`RashellWidget::render`](crate::widgets::kit::RashellWidget::render): the
/// theme, where the pointer is, and the clickable areas drawn.
#[derive(Debug, Clone)]
pub struct Ui {
    theme: Theme,
    hover: Option<Position>,
    hits: Vec<(Rect, u64)>,
    vertical: bool,
    peek: bool,
}

impl Ui {
    pub fn new(theme: Theme, hover: Option<Position>) -> Self {
        Self { theme, hover, hits: Vec::new(), vertical: false, peek: false }
    }

    /// A `Ui` drawing bar segments the way `surface` wants them (vertical, peek).
    pub fn for_surface(theme: Theme, hover: Option<Position>, surface: &crate::widgets::kit::SurfaceInfo) -> Self {
        Self { theme, hover, hits: Vec::new(), vertical: surface.is_vertical(), peek: surface.is_peek() }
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

    /// Draws `spans` as one bar segment, highlighted while hovered,
    /// clickable as `id`, and returns how far it reaches along the bar.
    ///
    /// In a horizontal bar it is drawn at `(x, y)` and the width is
    /// returned. In a vertical bar `x` is the offset along the bar (the
    /// row): each word goes on its own line, centered. With peek only the
    /// first word is shown. Measure segments with
    /// [`SurfaceInfo::extent`](crate::widgets::kit::SurfaceInfo::extent).
    pub fn segment(&mut self, buf: &mut Buffer, x: u16, y: u16, spans: &[Span], id: Option<u64>) -> u16 {
        let area = buf.area;
        if self.vertical || self.peek {
            let words = visible_words(spans, self.peek);
            if words.is_empty() {
                return 0;
            }
            let rect = if self.vertical {
                let rect = Rect::new(0, x, area.width, words.len() as u16).intersection(area);
                for (i, word) in words.iter().enumerate() {
                    let row = x + i as u16;
                    if row >= area.bottom() {
                        break;
                    }
                    let w = (word.width() as u16).min(area.width);
                    buf.set_span((area.width - w) / 2, row, word, w);
                }
                rect
            } else {
                // peek in a horizontal bar: " word "
                let mut cx = x + 1;
                for word in &words {
                    let (nx, _) = buf.set_span(cx, y, word, area.right().saturating_sub(cx));
                    cx = nx + 1;
                }
                Rect::new(x, y, cx.saturating_sub(x), 1).intersection(area)
            };
            if id.is_some() && self.hovered(rect) {
                buf.set_style(rect, self.theme.hover());
            }
            if let Some(id) = id {
                self.hit(rect, id);
            }
            return if self.vertical { rect.height } else { rect.width };
        }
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

    /// Shows a loaded image (see [`Ctx::load_image`](crate::widgets::kit::Ctx::load_image))
    /// in `rect`, scaled to fit its cells and keeping its aspect ratio.
    pub fn image(&mut self, buf: &mut Buffer, rect: Rect, id: crate::widgets::kit::image::ImageId) {
        crate::widgets::kit::image::draw(buf, rect, id);
    }

    /// Shows a loaded image in `rect` with half-block characters (two
    /// pixels per cell, the picture cropped to fill), for a terminal look.
    pub fn image_blocks(&mut self, buf: &mut Buffer, rect: Rect, id: crate::widgets::kit::image::ImageId) {
        crate::widgets::kit::image::draw_blocks(buf, rect, id);
    }

    /// Draws a clickable button at `(x, y)`: a chip, rounded with Nerd
    /// Font glyphs, filled with the accent when `active`. Returns its width,
    /// that of `[label]`.
    pub fn button(&mut self, buf: &mut Buffer, x: u16, y: u16, label: &str, id: u64, active: bool) -> u16 {
        let t = &self.theme;
        let full = Rect::new(x, y, label.chars().count() as u16 + 2, 1);
        let style = if active {
            crate::ui::ChipStyle { fg: t.bg, bg: t.accent, bold: true }
        } else if self.hovered(full) {
            crate::ui::ChipStyle { fg: t.fg, bg: t.border, bold: true }
        } else {
            crate::ui::ChipStyle { fg: t.fg, bg: t.surface, bold: false }
        };
        let rounded = t.icon_set == crate::widgets::kit::icons::IconSet::Nerd;
        let rect = crate::ui::chip(buf, x, y, label, style, rounded);
        if rect.is_empty() {
            return 0;
        }
        self.hit(rect, id);
        rect.width
    }

    /// Draws a selectable full width row, highlighted when selected or hovered.
    pub fn row(&mut self, buf: &mut Buffer, rect: Rect, line: Line, id: u64, selected: bool) {
        let rect = rect.intersection(buf.area);
        if rect.is_empty() {
            return;
        }
        let highlighted = self.highlighted(rect, selected);
        let style = if highlighted { self.theme.hover().add_modifier(Modifier::BOLD) } else { Style::new() };
        buf.set_style(rect, style);
        buf.set_line(rect.x, rect.y, &line, rect.width);
        self.hit(rect, id);
    }

    /// Whether a row is highlighted: the one under the pointer while the
    /// pointer is on the surface, the keyboard's selection otherwise.
    fn highlighted(&self, rect: Rect, selected: bool) -> bool {
        if self.hover.is_some() { self.hovered(rect) } else { selected }
    }

    /// A list row: an icon in its own color, the label, and a dim detail
    /// at the right edge; highlighted across its width, clickable as `id`.
    /// Pass `Span::raw("")` for no detail.
    #[allow(clippy::too_many_arguments)]
    pub fn item(&mut self, buf: &mut Buffer, rect: Rect, icon: Span, label: Span, detail: Span, id: u64, selected: bool) {
        let rect = rect.intersection(buf.area);
        if rect.is_empty() {
            return;
        }
        if self.highlighted(rect, selected) {
            buf.set_style(rect, self.theme.hover());
        }
        // ` I  label ……… detail `: the icon gets two cells, Nerd glyphs draw wider
        let icon_w = icon.content.chars().count().max(2) as u16;
        let mut x = rect.x + 1;
        if x < rect.right() {
            buf.set_span(x, rect.y, &icon, rect.right() - x);
        }
        x += icon_w + 1;
        let detail_w = detail.content.chars().count() as u16;
        let detail_x = rect.right().saturating_sub(detail_w + 1);
        let room = if detail_w > 0 { detail_x.saturating_sub(x + 1) } else { rect.right().saturating_sub(x + 1) };
        if x < rect.right() && room > 0 {
            let label = Span::styled(ellipsize(&label.content, room as usize), label.style);
            buf.set_span(x, rect.y, &label, room);
        }
        if detail_w > 0 && detail_x > x {
            buf.set_span(detail_x, rect.y, &detail, detail_w);
        }
        self.hit(rect, id);
    }

    /// A section heading across `width` cells: an accent icon, the name in
    /// bold, and a rule to the edge.
    pub fn heading(&mut self, buf: &mut Buffer, x: u16, y: u16, width: u16, icon: &str, text: &str) {
        let rect = Rect::new(x, y, width, 1).intersection(buf.area);
        if rect.is_empty() {
            return;
        }
        let t = &self.theme;
        let line = Line::from(vec![
            Span::styled(format!("{icon}  "), Style::new().fg(t.accent)),
            Span::styled(format!("{text} "), Style::new().fg(t.fg).add_modifier(Modifier::BOLD)),
        ]);
        let used = self::width(&line.spans).min(rect.width);
        buf.set_line(rect.x, rect.y, &line, rect.width);
        if rect.width > used {
            buf.set_stringn(rect.x + used, rect.y, "─".repeat((rect.width - used) as usize), (rect.width - used) as usize, Style::new().fg(t.border));
        }
    }

    /// A footer of key hints on row `y`: each key a small chip, its action
    /// dim beside it, as many as fit.
    pub fn hints(&mut self, buf: &mut Buffer, y: u16, keys: &[(&str, &str)]) {
        if y >= buf.area.bottom() {
            return;
        }
        let t = self.theme;
        let rounded = t.icon_set == crate::widgets::kit::icons::IconSet::Nerd;
        let style = crate::ui::ChipStyle { fg: t.accent, bg: t.surface, bold: false };
        let mut x = buf.area.x + 1;
        for (key, action) in keys {
            let width = key.chars().count() as u16 + 2 + 1 + action.chars().count() as u16;
            if x + width > buf.area.right() {
                break;
            }
            let chip = crate::ui::chip(buf, x, y, key, style, rounded);
            x += chip.width + 1;
            buf.set_stringn(x, y, action, action.chars().count(), t.dimmed());
            x += action.chars().count() as u16 + 2;
        }
    }

    /// An empty state: a dim icon and a sentence, centered in `area`.
    pub fn empty(&mut self, buf: &mut Buffer, area: Rect, icon: &str, text: &str) {
        let area = area.intersection(buf.area);
        if area.is_empty() {
            return;
        }
        let dim = self.theme.dimmed();
        let lines = [icon, text];
        let top = area.y + area.height.saturating_sub(lines.len() as u16 + 1) / 2;
        for (i, line) in lines.iter().enumerate() {
            let y = top + (i as u16) * 2;
            if y >= area.bottom() {
                break;
            }
            let shown = ellipsize(line, area.width as usize);
            let x = area.x + area.width.saturating_sub(shown.chars().count() as u16) / 2;
            buf.set_stringn(x, y, shown, area.width as usize, dim);
        }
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

/// The words of spans with their styles; only the first one when `peek`.
pub(crate) fn visible_words<'a>(spans: &[Span<'a>], peek: bool) -> Vec<Span<'a>> {
    let mut words = Vec::new();
    for span in spans {
        for word in span.content.split_whitespace() {
            words.push(Span::styled(word.to_string(), span.style));
        }
    }
    if peek {
        words.truncate(1);
    }
    words
}

/// Width in cells of spans.
pub fn width(spans: &[Span]) -> u16 {
    spans.iter().map(|s| s.width()).sum::<usize>().min(u16::MAX as usize) as u16
}

/// A scrollbar in a one-column `track`: the thumb shows which of `total`
/// rows (`visible` of them, from `first`) are in view. Nothing when they
/// all fit.
pub fn scrollbar(buf: &mut Buffer, track: Rect, first: usize, visible: usize, total: usize, thumb: Color, rail: Color) {
    let track = track.intersection(buf.area);
    let height = track.height as usize;
    if height == 0 || track.width == 0 || total <= visible {
        return;
    }
    let size = (height * visible).div_ceil(total).clamp(1, height);
    let max_first = total - visible;
    let at = (first.min(max_first) * (height - size) + max_first / 2) / max_first;
    for row in 0..height {
        let (symbol, color) = if (at..at + size).contains(&row) { ("┃", thumb) } else { ("│", rail) };
        buf.set_string(track.x, track.y + row as u16, symbol, Style::new().fg(color));
    }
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
    fn style_pieces_draw_at_any_size() {
        for (w, h) in [(0, 0), (1, 1), (3, 2), (10, 3), (60, 12)] {
            let mut buf = Buffer::empty(Rect::new(0, 0, w, h));
            let mut ui = Ui::new(Theme::default(), Some(Position::new(1, 0)));
            ui.item(&mut buf, Rect::new(0, 0, w, 1), Span::raw("I"), Span::raw("a long label"), Span::raw("detail"), 1, true);
            ui.heading(&mut buf, 0, 1, w, "H", "Heading");
            ui.hints(&mut buf, h.saturating_sub(1), &[("enter", "run"), ("esc", "close")]);
            let area = buf.area;
            ui.empty(&mut buf, area, "E", "Nothing here");
        }
        let mut buf = Buffer::empty(Rect::new(0, 0, 30, 1));
        let mut ui = Ui::new(Theme::default(), None);
        let area = buf.area;
        ui.item(&mut buf, area, Span::raw("I"), Span::raw("label"), Span::raw("detail"), 1, false);
        let row: String = buf.content().iter().map(|c| c.symbol()).collect();
        assert_eq!(row, " I  label              detail ");
    }

    #[test]
    fn segments_are_clickable() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 10, 1));
        let mut ui = Ui::new(Theme::default(), None);
        let w = ui.segment(&mut buf, 0, 0, &[Span::raw("abcd")], Some(1));
        assert_eq!(w, 4);
        ui.hit(Rect::new(2, 0, 1, 1), 2);
        // later hits are on top: the runtime looks them up from the end
        assert_eq!(ui.hits, [(Rect::new(0, 0, 4, 1), 1), (Rect::new(2, 0, 1, 1), 2)]);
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
