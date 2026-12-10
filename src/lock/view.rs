//! Drawing the lock: its layouts (center, corner, split, minimal), the big
//! clock, the password box, the information line and the starry
//! background. Only what [`View`] holds is drawn: nothing untrusted.

use super::*;

/// How the lock is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    /// Clock, date and password box in the middle.
    Center,
    /// The same at the bottom left.
    Corner,
    /// The clock on the left half, the box on the right.
    Split,
    /// A small clock in a corner and a password line.
    Minimal,
}

impl Layout {
    pub(super) fn parse(name: &str) -> Self {
        match name {
            "corner" => Layout::Corner,
            "split" => Layout::Split,
            "minimal" => Layout::Minimal,
            _ => Layout::Center,
        }
    }
}

/// Where checking the password stands. The field's color tells, no text:
/// yellow while checking, green when accepted, red when refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Check {
    Idle,
    Verifying,
    Accepted,
    /// Until something is typed again.
    Rejected,
}

/// What the lock screen shows.
pub(super) struct View<'a> {
    pub(super) theme: &'a Theme,
    pub(super) user: &'a str,
    pub(super) host: &'a str,
    /// The icon set's padlocks, closed and open: the open one while the
    /// password is checked and once accepted.
    pub(super) padlock: (&'a str, &'a str),
    pub(super) typed: usize,
    pub(super) check: Check,
    pub(super) caps: bool,
    pub(super) t: f32,
    pub(super) layout: Layout,
    /// How visible everything is: 0 black, 1 fully shown (fading in and out).
    pub(super) fade: f32,
    /// Shaking after a wrong password, from 1 down to 0.
    pub(super) shake: f32,
    /// A glow after each keystroke, from 1 down to 0.
    pub(super) pulse: f32,
    pub(super) info: &'a Info,
}


/// 3x5 pixel digits for the clock.
pub(super) const DIGITS: [[&str; 5]; 11] = [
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

/// The lock's own background: a few slowly twinkling stars.
pub(super) fn stars(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    if area.is_empty() {
        return;
    }
    let mut seed = 7u64;
    for _ in 0..(area.width as u32 * area.height as u32 / 60) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let (x, y) = ((seed % area.width as u64) as u16, ((seed >> 16) % area.height as u64) as u16);
        let b = (((seed >> 32) % 100) as f32 / 100.0 * 6.0 + v.t * 0.8).sin() * 0.5 + 0.5;
        buf[(x, y)].set_char(if b > 0.8 { '+' } else { '.' }).set_fg(crate::wallpaper::mix(theme.bg, theme.dim, b));
    }
}

/// Width and height in cells of the clock at `scale`.
pub(super) fn clock_size(time: &str, scale: u16) -> (u16, u16) {
    let glyph_w = 3 * 2 * scale;
    (time.len() as u16 * (glyph_w + 2 * scale) - 2 * scale, 5 * scale)
}

/// The largest clock scale (1 or 2) that fits `width` and `height`.
pub(super) fn fitting_scale(time: &str, width: u16, height: u16) -> u16 {
    let (w2, h2) = clock_size(time, 2);
    if w2 + 4 <= width && h2 + 16 <= height { 2 } else { 1 }
}

/// Draws the big clock with its top left at `(x, y)`.
pub(super) fn draw_clock(buf: &mut Buffer, area: Rect, time: &str, mut x: u16, y: u16, scale: u16, theme: &Theme) {
    let glyph_w = 3 * 2 * scale;
    for c in time.chars() {
        let index = c.to_digit(10).map(|d| d as usize).unwrap_or(10);
        for (py, row) in DIGITS[index].iter().enumerate() {
            for (px, pixel) in row.chars().enumerate() {
                if pixel != '#' {
                    continue;
                }
                let color = crate::wallpaper::mix(theme.accent, theme.magenta, py as f32 / 5.0);
                for dy in 0..scale {
                    for dx in 0..2 * scale {
                        let (cx, cy) = (x + px as u16 * 2 * scale + dx, y + py as u16 * scale + dy);
                        if area.contains((cx, cy).into()) {
                            buf[(cx, cy)].set_char('█').set_fg(color);
                        }
                    }
                }
            }
        }
        x += glyph_w + 2 * scale;
    }
}

/// The information line: battery, media, notifications, layout.
pub(super) fn info_line(v: &View) -> String {
    let i = v.info;
    let mut parts = Vec::new();
    if let Some((percent, charging)) = i.battery {
        parts.push(format!("{}{percent:.0}%", if charging { "⚡ " } else { "▮ " }));
    }
    if i.media {
        parts.push("♫ playing".to_string());
    }
    if let Some(n) = i.notifications.filter(|n| *n > 0) {
        parts.push(format!("✉ {n}"));
    }
    if let Some(layout) = &i.layout {
        parts.push(format!("⌨ {layout}"));
    }
    parts.join("   ")
}

/// A line of text over a cleared strip, centered on `x` (or from it).
pub(super) fn label(buf: &mut Buffer, area: Rect, text: &str, (x, y): (u16, u16), centered: bool, style: Style, theme: &Theme) {
    if text.is_empty() || y >= area.bottom() || y < area.y {
        return;
    }
    let w = (text.chars().count() as u16 + 4).min(area.width);
    let left = if centered { x.saturating_sub(w / 2).max(area.x) } else { x };
    let rect = Rect::new(left, y, w, 1).intersection(area);
    Clear.render(rect, buf);
    buf.set_style(rect, Style::new().bg(theme.bg));
    buf.set_stringn(rect.x + 2.min(rect.width), y, ui::ellipsize(text, rect.width.saturating_sub(4) as usize), rect.width.saturating_sub(2) as usize, style);
}

/// The color of the password field: the check's, else the accent,
/// brightened by each keystroke.
fn field_color(v: &View) -> Color {
    let theme = v.theme;
    match v.check {
        Check::Verifying => theme.yellow,
        Check::Accepted => theme.green,
        Check::Rejected => theme.red,
        Check::Idle => crate::wallpaper::mix(theme.accent, Color::Rgb(255, 255, 255), v.pulse * 0.6),
    }
}

/// The padlock: open while the password is checked and once accepted.
fn padlock<'a>(v: &View<'a>) -> &'a str {
    if matches!(v.check, Check::Verifying | Check::Accepted) { v.padlock.1 } else { v.padlock.0 }
}

/// The password box at `rect`.
pub(super) fn password_box(buf: &mut Buffer, rect: Rect, v: &View) {
    let theme = v.theme;
    let field = field_color(v);
    let title = Line::from(vec![
        Span::styled(format!(" {} ", padlock(v)), Style::new().fg(field)),
        Span::styled(format!(" {}@{} ", v.user, v.host), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
    ]);
    let block = theme.block().border_style(Style::new().fg(field)).title(title).style(Style::new().bg(theme.surface));
    let inner = block.inner(rect);
    Clear.render(rect, buf);
    block.render(rect, buf);

    let max_dots = inner.width.saturating_sub(14) as usize;
    let dots: String = "•".repeat(v.typed.min(max_dots));
    let cursor = if ((v.t * 2.0) as u64).is_multiple_of(2) { "▏" } else { " " };
    // only a warning: the check is told by the colors
    let message = if v.caps { Span::styled("caps lock is on", Style::new().fg(theme.yellow).add_modifier(Modifier::BOLD)) } else { Span::raw("") };
    let dots_color = if v.check == Check::Idle { theme.fg } else { field };
    let lines = vec![
        Line::default(),
        Line::from(vec![
            Span::styled(" password: ", Style::new().fg(theme.dim)),
            Span::styled(dots, Style::new().fg(dots_color)),
            Span::styled(cursor, Style::new().fg(theme.accent)),
        ]),
        Line::default(),
        Line::from(vec![Span::raw(" "), message]),
    ];
    Paragraph::new(lines).style(Style::new().bg(theme.surface)).render(inner, buf);
}

/// The clock, the date, the password box and the information line over
/// the background, arranged by the layout, then faded.
pub(super) fn draw(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;
    if area.is_empty() {
        return;
    }
    let now = chrono::Local::now();
    let time = now.format("%H:%M").to_string();
    let date = now.format("%A, %d %B %Y").to_string();
    let info = info_line(v);
    // a wrong password shakes the box sideways
    let shake = ((v.shake * 40.0).sin() * v.shake * 3.0).round() as i32;
    let box_w = 44.min(area.width);
    let box_h = 7.min(area.height);
    let moved = |x: u16| (i32::from(x) + shake).clamp(i32::from(area.x), i32::from(area.right().saturating_sub(box_w))) as u16;
    let text = Style::new().fg(theme.fg);
    let dim = Style::new().fg(theme.dim);
    match v.layout {
        Layout::Center | Layout::Corner => {
            let scale = if v.layout == Layout::Center { fitting_scale(&time, area.width, area.height) } else { 1 };
            let (clock_w, clock_h) = clock_size(&time, scale);
            let total = clock_h + 2 + 1 + 2 + box_h + 2;
            let (x_of, mut y) = if v.layout == Layout::Center {
                (Box::new(|w: u16| area.x + area.width.saturating_sub(w) / 2) as Box<dyn Fn(u16) -> u16>, area.y + area.height.saturating_sub(total) / 2)
            } else {
                (Box::new(|_: u16| area.x + 3) as Box<dyn Fn(u16) -> u16>, area.y + area.height.saturating_sub(total + 2))
            };
            draw_clock(buf, area, &time, x_of(clock_w), y, scale, theme);
            y += clock_h + 2;
            let centered = v.layout == Layout::Center;
            let anchor = if centered { area.x + area.width / 2 } else { x_of(0) };
            label(buf, area, &date, (anchor, y), centered, text, theme);
            y += 3;
            let rect = Rect::new(moved(x_of(box_w)), y, box_w, box_h).intersection(area);
            password_box(buf, rect, v);
            y += box_h + 1;
            label(buf, area, &info, (anchor, y), centered, dim, theme);
        }
        Layout::Split => {
            let half = area.width / 2;
            let left = Rect::new(area.x, area.y, half, area.height);
            let scale = fitting_scale(&time, half, area.height);
            let (clock_w, clock_h) = clock_size(&time, scale);
            let y = area.y + area.height.saturating_sub(clock_h + 3) / 2;
            draw_clock(buf, left, &time, left.x + half.saturating_sub(clock_w) / 2, y, scale, theme);
            label(buf, left, &date, (left.x + half / 2, y + clock_h + 2), true, text, theme);
            let right_x = area.x + half + (area.width - half).saturating_sub(box_w) / 2;
            let by = area.y + area.height.saturating_sub(box_h + 2) / 2;
            password_box(buf, Rect::new(moved(right_x), by, box_w, box_h).intersection(area), v);
            label(buf, area, &info, (area.x + half + (area.width - half) / 2, by + box_h + 1), true, dim, theme);
        }
        Layout::Minimal => {
            label(buf, area, &format!("{time}  ·  {date}"), (area.x + 1, area.y + 1), false, text, theme);
            let dots: String = "•".repeat(v.typed.min(area.width.saturating_sub(16) as usize));
            let prompt = if v.caps && v.check == Check::Idle { "caps lock is on".to_string() } else { format!("{} {}@{} › {dots}▏", padlock(v), v.user, v.host) };
            let color = if v.caps && v.check == Check::Idle { theme.yellow } else { field_color(v) };
            let y = area.bottom().saturating_sub(3);
            label(buf, area, &prompt, ((i32::from(area.x + area.width / 2) + shake).max(0) as u16, y), true, Style::new().fg(color), theme);
            label(buf, area, &info, (area.x + area.width / 2, y + 1), true, dim, theme);
        }
    }
    // the corner layout has its text at the bottom already
    let hint = if matches!(v.layout, Layout::Minimal | Layout::Corner) { "" } else { "enter unlock · esc clear" };
    label(buf, area, hint, (area.x + area.width / 2, area.bottom().saturating_sub(2)), true, dim, theme);

    // fading in on lock and out on unlock
    if v.fade < 1.0 {
        let black = Color::Rgb(0, 0, 0);
        for cell in buf.content.iter_mut() {
            cell.fg = crate::wallpaper::mix(cell.fg, black, 1.0 - v.fade);
            cell.bg = crate::wallpaper::mix(cell.bg, black, 1.0 - v.fade);
        }
    }
}
