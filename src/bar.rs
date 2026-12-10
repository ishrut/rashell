//! A bar: a layer surface along a screen edge, holding widget slots.
//!
//! Slots come in three groups (left/top, center, right/bottom), each a
//! widget surface (see [`crate::widgets`]). The bar lays them out along its
//! axis with the size each widget asks for, copies their frames in, and
//! passes them clicks, scrolls and hovers. `[widgets.<name>] on_click = ...`
//! and friends replace a widget's own handling of an input.
//!
//! A bar can be horizontal (top, bottom) or vertical (left, right), styled
//! (flat, segmented, pills, frame), floating, and hidden until the pointer
//! reaches it (`auto_hide`).

use std::time::{Duration, Instant};

use raclettui::{Anchor, Layer};
use crate::widgets::kit::SurfaceKind;
use crate::widgets::kit::messages::Input as WidgetInput;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position as Pos, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::Span;
use ratatui::widgets::{Borders, Widget};

use crate::core::bus::Command;
use crate::core::config::{BarConfig, BarStyle, Config, Edges, Position};
use crate::core::daemon::Instance;
use crate::popup::{self, Place};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};
use crate::widgets::{self, Host, SurfaceHandle};

/// A widget slot, by group and index.
type Slot = (usize, usize);

/// How long the pointer must be away before an auto-hiding bar hides.
const HIDE_DELAY: Duration = Duration::from_millis(600);

/// What a slot draws this frame.
enum Piece {
    /// The widget's frame, `len` cells along the bar.
    Frame { slot: Slot, len: u16 },
    /// A widget that is building or failed.
    Placeholder { slot: Slot, span: Span<'static> },
}

struct Bar<'a> {
    config: &'a Config,
    bar: &'a BarConfig,
    instance: &'a Instance,
    host: &'a Host,
    groups: [Vec<SurfaceHandle>; 3],
}

/// Shows bar `index` (see `Config::bars_on`) on the instance's output until
/// its lifetime is over.
pub fn run(instance: &Instance, host: Host, index: usize) -> Result<(), String> {
    let config = &*instance.config;
    let bar = config.bar_at(index).ok_or("no such bar")?;
    let vertical = bar.position.vertical();
    let slots = |names: &[String]| -> Vec<SurfaceHandle> {
        names
            .iter()
            .filter(|name| {
                let exists = host.exists(name, config);
                if !exists {
                    crate::core::log::warn!("no widget named `{name}`, see `rashell widget list`");
                }
                exists
            })
            .map(|name| {
                let kind = SurfaceKind::Bar { output: instance.output.clone(), vertical, peek: bar.peek.contains(name) };
                host.open(name, kind, (1, 1))
            })
            .collect()
    };
    let groups = [slots(&bar.left), slots(&bar.center), slots(&bar.right)];
    Bar { config, bar, instance, host: &host, groups }.run()
}

impl Bar<'_> {
    fn widget(&self, (group, index): Slot) -> Option<&SurfaceHandle> {
        self.groups.get(group)?.get(index)
    }

    fn vertical(&self) -> bool {
        self.bar.position.vertical()
    }

    /// The sides with a border line.
    fn edges(&self) -> Edges {
        self.bar.edges()
    }

    fn run(&self) -> Result<(), String> {
        let bar = self.bar;
        let edge = match bar.position {
            Position::Top => Anchor::Top,
            Position::Bottom => Anchor::Bottom,
            Position::Left => Anchor::Left,
            Position::Right => Anchor::Right,
        };
        let builder = self
            .instance
            .builder("rashell-bar", bar.font_size.unwrap_or(self.config.font_size))
            .set_layer(Layer::Top)
            .set_anchor(edge)
            .set_bg_alpha(bar.bg_alpha);
        let (cell_w, cell_h) = ui::cell_metrics(&builder);
        let edges = self.edges();
        let (builder, thickness) = if self.vertical() {
            let width = u32::from(bar.size.max(1) + u16::from(edges.left) + u16::from(edges.right)) * cell_w;
            (builder.set_anchor(Anchor::Top).set_anchor(Anchor::Bottom).set_width(width), width)
        } else {
            let height = u32::from(1 + u16::from(edges.top) + u16::from(edges.bottom)) * cell_h;
            (builder.set_anchor(Anchor::Left).set_anchor(Anchor::Right).set_height(height), height)
        };
        let gap = if bar.floating { bar.margin } else { 0 };
        let builder = builder.set_margin(gap, gap, gap, gap);
        // an auto-hiding bar doesn't push windows away
        let zone = if bar.auto_hide { 0 } else { thickness as i32 + gap };
        let builder = builder.set_exclusive_zone(zone);
        let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

        let mut pointer = Pointer::default();
        let mut hitboxes: Hitboxes<Slot> = Hitboxes::new();
        // the slot under the pointer, told when the pointer leaves it
        let mut hovered: Option<Slot> = None;
        let mut hidden = false;
        let mut last_inside = Instant::now();

        while !self.instance.life.over() {
            if bar.auto_hide {
                if pointer.pos.is_some() {
                    last_inside = Instant::now();
                }
                let hide = pointer.pos.is_none() && last_inside.elapsed() >= HIDE_DELAY;
                if hide != hidden {
                    hidden = hide;
                    term.backend_mut().set_bg_alpha(if hidden { 0.0 } else { bar.bg_alpha });
                    term.clear().map_err(|e| e.to_string())?;
                }
            }
            hitboxes.clear();
            let bar_px = term.backend().width();
            let cell = term.backend().cell_size();
            for handle in self.groups.iter().flatten() {
                handle.set_cell_size(cell);
            }
            term.draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
                if hidden {
                    return;
                }
                buf.set_style(area, Style::new().bg(self.config.theme.bg).fg(self.config.theme.fg));
                self.render(buf, area, &mut hitboxes, cell_w, bar_px);
            })
            .map_err(|e| e.to_string())?;

            // widgets draw on their own time: look for new frames often
            for input in pointer.wait(&events, Duration::from_millis(33))? {
                match input {
                    Input::Click(click, pos) => {
                        if let Some((rect, slot)) = hitboxes.at(pos)
                            && let Some(handle) = self.widget(slot)
                        {
                            let key = match click {
                                Click::Left => "on_click",
                                Click::Right => "on_right_click",
                                Click::Middle => "on_middle_click",
                            };
                            if !self.configured_action(handle, key) {
                                handle.input(WidgetInput::Click { x: pos.x - rect.x, y: pos.y - rect.y, button: popup::widget_button(click) });
                            }
                        }
                    }
                    Input::Scroll(steps, pos) => {
                        if let Some((rect, slot)) = hitboxes.at(pos)
                            && let Some(handle) = self.widget(slot)
                        {
                            let key = if steps > 0 { "on_scroll_down" } else { "on_scroll_up" };
                            if !self.configured_action(handle, key) {
                                handle.input(WidgetInput::Scroll { x: pos.x - rect.x, y: pos.y - rect.y, steps });
                            }
                        }
                    }
                    Input::Hover(pos) => {
                        let now = pos.and_then(|p| hitboxes.at(p).map(|(rect, slot)| (slot, Pos::new(p.x - rect.x, p.y - rect.y))));
                        if let Some(previous) = hovered
                            && now.is_none_or(|(slot, _)| slot != previous)
                            && let Some(handle) = self.widget(previous)
                        {
                            handle.input(WidgetInput::Hover(None));
                        }
                        if let Some((slot, local)) = now
                            && let Some(handle) = self.widget(slot)
                        {
                            handle.input(WidgetInput::Hover(Some((local.x, local.y))));
                        }
                        hovered = now.map(|(slot, _)| slot);
                    }
                    Input::Closed => return Err("the compositor closed the bar".into()),
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// Runs `[widgets.<name>] <key>` if configured: `popup` opens the
    /// widget's popup, `launcher` the launcher, anything else is a shell
    /// command. Returns whether it was configured.
    fn configured_action(&self, handle: &SurfaceHandle, key: &str) -> bool {
        let Some(action) = self.config.widgets.get(handle.name()).and_then(|w| w.params.get(key)).and_then(|v| v.as_str()) else {
            return false;
        };
        match action {
            "default" => return false,
            "popup" => {
                if let Err(e) = self.host.activate(handle.name(), self.instance.output.clone()) {
                    crate::core::log::warn!("{e}");
                }
            }
            "launcher" => {
                self.instance.life.bus.send(Command::Launcher(None));
            }
            other if other.starts_with("popup:") => {
                if let Err(e) = self.host.activate(&other["popup:".len()..], self.instance.output.clone()) {
                    crate::core::log::warn!("{e}");
                }
            }
            command => crate::compositor::spawn_sh(command),
        }
        true
    }

    /// Room of a widget's slot: (across, along) the bar, `max_width` capping along.
    fn room(&self, name: &str, along: u16, across: u16) -> (u16, u16) {
        let cap = self.config.widgets.get(name).and_then(|w| w.max_width).unwrap_or(u16::MAX).min(along);
        if self.vertical() { (across, cap) } else { (cap, across) }
    }

    /// What a slot draws.
    fn piece(&self, slot: Slot, handle: &SurfaceHandle, along: u16, across: u16) -> Option<Piece> {
        let theme = &self.config.theme;
        let placeholder = |text: String, color: Color| {
            let text = if self.vertical() { text.split_whitespace().next().unwrap_or("").to_string() } else { text };
            Piece::Placeholder { slot, span: Span::styled(text, Style::new().fg(color)) }
        };
        match handle.status() {
            // a widget not responding keeps its last frame
            widgets::Status::Running | widgets::Status::NotResponding => {
                let len = handle.frame(|f| {
                    if f.area.is_empty() {
                        0
                    } else if self.vertical() {
                        f.area.height
                    } else {
                        f.area.width
                    }
                });
                if len == 0 {
                    // nothing shown yet: all the room to size itself in;
                    // shown widgets get theirs where they are laid out
                    handle.set_max(self.room(handle.name(), along, across));
                }
                (len > 0).then_some(Piece::Frame { slot, len })
            }
            widgets::Status::Starting => {
                handle.set_max(self.room(handle.name(), along, across));
                None
            }
            widgets::Status::Failed(_) => Some(placeholder(format!(" ⚠ {} ", handle.name()), theme.red)),
        }
    }

    fn piece_len(&self, piece: &Piece) -> u16 {
        let caps = if self.bar.style == BarStyle::Pills && !self.vertical() { 2 } else { 0 };
        let len = match piece {
            Piece::Frame { len, .. } => *len,
            Piece::Placeholder { span, .. } => {
                if self.vertical() {
                    1
                } else {
                    span.width() as u16
                }
            }
        };
        len + caps
    }

    fn render(&self, buf: &mut Buffer, full: Rect, hitboxes: &mut Hitboxes<Slot>, cell_w: u32, bar_px: u32) {
        let theme = &self.config.theme;
        let style = self.bar.style;
        let edges = self.edges();
        let mut sides = Borders::NONE;
        for (on, side) in [(edges.top, Borders::TOP), (edges.bottom, Borders::BOTTOM), (edges.left, Borders::LEFT), (edges.right, Borders::RIGHT)] {
            if on {
                sides |= side;
            }
        }
        if sides != Borders::NONE {
            theme.block().borders(sides).border_style(Style::new().fg(theme.border)).render(full, buf);
        }
        let (top, left) = (u16::from(edges.top), u16::from(edges.left));
        let area = Rect::new(
            full.x + left,
            full.y + top,
            full.width.saturating_sub(left + u16::from(edges.right)),
            full.height.saturating_sub(top + u16::from(edges.bottom)),
        );
        let vertical = self.vertical();
        let (along, across) = if vertical { (area.height, area.width) } else { (area.width, area.height.min(1)) };
        // a cell at an offset along the bar
        let at = |offset: u16| if vertical { (area.x, area.y + offset) } else { (area.x + offset, area.y) };
        let group = |g: usize| -> Vec<Piece> {
            self.groups[g].iter().enumerate().filter_map(|(i, handle)| self.piece((g, i), handle, along, across)).collect()
        };
        let (start, center, end) = (group(0), group(1), group(2));
        let gaps = matches!(style, BarStyle::Flat | BarStyle::Segmented | BarStyle::Pills) as u16;
        let len = |pieces: &[Piece]| -> u16 {
            let l: u16 = pieces.iter().map(|p| self.piece_len(p)).fold(0, u16::saturating_add);
            l.saturating_add(pieces.len().saturating_sub(1) as u16 * gaps)
        };

        // `fit`: the group shortens to its limit (the start, before the
        // center); the others size themselves in the whole bar
        let mut draw = |offset: u16, pieces: &[Piece], limit: u16, fit: bool| {
            let mut offset = offset;
            for (i, piece) in pieces.iter().enumerate() {
                if i > 0 && offset < limit {
                    if style == BarStyle::Flat {
                        let (x, y) = at(offset);
                        let sep = if vertical { "─".repeat(area.width as usize) } else { "│".into() };
                        buf.set_stringn(x, y, sep, area.width as usize, Style::new().fg(theme.border));
                    }
                    offset += gaps;
                }
                let total = self.piece_len(piece).min(limit.saturating_sub(offset));
                // pill caps around the content
                let pill = style == BarStyle::Pills && !vertical;
                // the room this widget has: up to the limit of its group, so
                // a widget that would overflow shortens itself. It includes
                // the room of the widgets after it, which keeps it stable.
                if let Piece::Frame { slot, .. } = piece
                    && let Some(handle) = self.widget(*slot)
                {
                    let room = if fit { limit.saturating_sub(offset).saturating_sub(if pill { 2 } else { 0 }) } else { along };
                    if room > 0 {
                        handle.set_max(self.room(handle.name(), room, across));
                    }
                }
                if total == 0 {
                    return;
                }
                let content_offset = offset + u16::from(pill);
                let content_len = total.saturating_sub(if pill { 2 } else { 0 });
                let (x, y) = at(content_offset);
                let rect = if vertical { Rect::new(x, y, across, content_len) } else { Rect::new(x, y, content_len, 1) };
                let slot = match piece {
                    Piece::Frame { slot, .. } => {
                        let Some(handle) = self.widget(*slot) else { continue };
                        handle.frame(|frame| {
                            for dy in 0..frame.area.height.min(rect.height) {
                                for dx in 0..frame.area.width.min(rect.width) {
                                    if let (Some(src), Some(dst)) = (frame.cell((dx, dy)), buf.cell_mut((rect.x + dx, rect.y + dy))) {
                                        crate::widgets::blit(dst, src);
                                    }
                                }
                            }
                        });
                        let place_x = if vertical { full.x } else { rect.x };
                        handle.set_place(Place { x: u32::from(place_x) * cell_w, bar_width: bar_px, output: self.instance.output.clone() });
                        *slot
                    }
                    Piece::Placeholder { slot, span } => {
                        buf.set_span(rect.x, rect.y, span, rect.width);
                        *slot
                    }
                };
                if matches!(style, BarStyle::Segmented | BarStyle::Pills) {
                    // raise the slot, keeping the backgrounds widgets set themselves
                    for p in rect.positions() {
                        if let Some(cell) = buf.cell_mut(p)
                            && (cell.bg == Color::Reset || cell.bg == theme.bg)
                        {
                            cell.bg = theme.surface;
                        }
                    }
                }
                if pill {
                    let (lx, ly) = at(offset);
                    let (rx, ry) = at(offset + total - 1);
                    buf.set_string(lx, ly, "\u{e0b6}", Style::new().fg(theme.surface));
                    buf.set_string(rx, ry, "\u{e0b4}", Style::new().fg(theme.surface));
                }
                hitboxes.push(rect, slot);
                offset += total;
            }
        };

        // the end keeps its place, the center comes next (moved towards the
        // start if the end reaches it), the start gets what is left
        let end_offset = along.saturating_sub(len(&end));
        let center_len = len(&center);
        let (center_offset, start_limit) = match center_layout(along, center_len, end_offset) {
            Some(offset) => (Some(offset), offset.saturating_sub(1)),
            None => (None, end_offset.saturating_sub(1)),
        };
        draw(0, &start, start_limit, true);
        if let Some(offset) = center_offset {
            draw(offset, &center, end_offset.saturating_sub(1), false);
        }
        draw(end_offset, &end, along, false);
    }
}

/// Where the center group starts: centered, or moved towards the start so
/// it ends a cell before the end group. `None` when there is no center or no
/// room for it.
fn center_layout(along: u16, center_len: u16, end_offset: u16) -> Option<u16> {
    if center_len == 0 {
        return None;
    }
    let centered = along.saturating_sub(center_len) / 2;
    let latest = end_offset.checked_sub(center_len + 1)?;
    // a cell for the start group at least
    let offset = centered.min(latest);
    (offset >= 1).then_some(offset)
}

#[cfg(test)]
mod tests {
    use crate::core::config::Config;

    #[test]
    fn bars_per_output() {
        let config = Config::parse(
            r#"
            [output.HDMI-A-1]
            bar = false
            [[bars]]
            position = "left"
            outputs = ["HDMI-A-1"]
            left = ["workspaces"]
            [[bars]]
            position = "bottom"
            style = "pills"
            "#,
        )
        .unwrap();
        assert_eq!(config.bars_on(Some("DP-1")), [0, 2]);
        assert_eq!(config.bars_on(Some("HDMI-A-1")), [1, 2]);
        assert!(config.bar_at(1).unwrap().position.vertical());
        assert!(Config::parse("[bar]\nstyle = \"wavy\"\n").is_err());
    }

    #[test]
    fn the_center_stays_when_the_sides_are_long() {
        use super::center_layout;
        // room enough: centered
        assert_eq!(center_layout(100, 10, 80), Some(45));
        // the end reaches past the middle: moved towards the start
        assert_eq!(center_layout(192, 18, 97), Some(78));
        // no room or no center
        assert_eq!(center_layout(20, 18, 15), None);
        assert_eq!(center_layout(100, 0, 80), None);
        assert_eq!(center_layout(0, 0, 0), None);
    }

    #[test]
    fn border_sides() {
        let config = Config::parse("[bar]\nborder = [\"bottom\", \"left\", \"right\"]\n").unwrap();
        let edges = config.bar.edges();
        assert!(edges.bottom && edges.left && edges.right && !edges.top);
        let frame = Config::parse("[bar]\nstyle = \"frame\"\n").unwrap();
        assert!(frame.bar.edges().top);
        assert!(Config::parse("[bar]\nborder = [\"diagonal\"]\n").is_err());
    }
}
