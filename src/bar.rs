//! The status bar: a one row layer surface spanning the screen edge.
//!
//! The bar is a row of slots in three groups (left, center, right), each a
//! widget surface (see [`crate::widgets`]). The bar lays the slots out with
//! the widths the widgets ask for, copies their frames in, and passes them
//! clicks, scrolls and hovers.

use std::time::Duration;

use raclettui::{Anchor, Layer};
use rashell_widget::proto::Input as WidgetInput;
use rashell_widget::SurfaceKind;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position as Pos, Rect};
use ratatui::style::Style;
use ratatui::text::Span;

use crate::config::{Config, Position};
use crate::daemon::Instance;
use crate::popup::{self, Place};
use crate::ui::{self, Hitboxes, Input, Pointer};
use crate::widgets::{self, Host, SurfaceHandle};

/// A widget slot, by group and index.
type Slot = (usize, usize);

/// What a slot draws this frame.
enum Piece {
    /// The widget's frame, `width` cells wide.
    Frame { slot: Slot, width: u16 },
    /// A widget that is building or failed.
    Placeholder { slot: Slot, span: Span<'static> },
}

impl Piece {
    fn width(&self) -> u16 {
        match self {
            Piece::Frame { width, .. } => *width,
            Piece::Placeholder { span, .. } => span.width() as u16,
        }
    }
}

struct Bar<'a> {
    config: &'a Config,
    instance: &'a Instance,
    groups: [Vec<SurfaceHandle>; 3],
}

/// Shows the bar on the instance's output until its lifetime is over.
pub fn run(instance: &Instance, host: Host) -> Result<(), String> {
    let config = &*instance.config;
    let slots = |names: &[String]| -> Vec<SurfaceHandle> {
        names
            .iter()
            .filter(|name| {
                let exists = host.exists(name, config);
                if !exists {
                    crate::log::warn!("no widget named `{name}`, see `rashell widget list`");
                }
                exists
            })
            .map(|name| host.open(name, SurfaceKind::Bar { output: instance.output.clone() }, (max_width(config, name, u16::MAX), 1)))
            .collect()
    };
    let bar = Bar { config, instance, groups: [slots(&config.bar.left), slots(&config.bar.center), slots(&config.bar.right)] };
    bar.run()
}

/// Room of a widget's bar slot: the bar's width, capped by `max_width`.
fn max_width(config: &Config, name: &str, bar_width: u16) -> u16 {
    config.widgets.get(name).and_then(|w| w.max_width).unwrap_or(u16::MAX).min(bar_width)
}

impl Bar<'_> {
    fn widget(&self, (group, index): Slot) -> Option<&SurfaceHandle> {
        self.groups.get(group)?.get(index)
    }

    fn run(&self) -> Result<(), String> {
        let edge = match self.config.bar.position {
            Position::Top => Anchor::Top,
            Position::Bottom => Anchor::Bottom,
        };
        let builder = self
            .instance
            .builder("rashell-bar", self.config.bar_font_size())
            .set_layer(Layer::Top)
            .set_anchor(edge)
            .set_anchor(Anchor::Left)
            .set_anchor(Anchor::Right)
            .set_bg_alpha(self.config.bar.bg_alpha);
        let (cell_w, cell_h) = ui::cell_metrics(&builder);
        let builder = builder.set_height(cell_h).set_exclusive_zone(cell_h as i32);
        let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

        let mut pointer = Pointer::default();
        let mut hitboxes: Hitboxes<Slot> = Hitboxes::new();
        // the slot under the pointer, told when the pointer leaves it
        let mut hovered: Option<Slot> = None;

        while !self.instance.life.over() {
            hitboxes.clear();
            let bar_px = term.backend().width();
            let cell = term.backend().cell_size();
            for handle in self.groups.iter().flatten() {
                handle.set_cell_size(cell);
            }
            term.draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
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
                            handle.input(WidgetInput::Click { x: pos.x - rect.x, y: pos.y - rect.y, button: popup::widget_button(click) });
                        }
                    }
                    Input::Scroll(steps, pos) => {
                        if let Some((rect, slot)) = hitboxes.at(pos)
                            && let Some(handle) = self.widget(slot)
                        {
                            handle.input(WidgetInput::Scroll { x: pos.x - rect.x, y: pos.y - rect.y, steps });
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

    /// What a slot draws.
    fn piece(&self, slot: Slot, handle: &SurfaceHandle, bar_width: u16) -> Option<Piece> {
        let theme = &self.config.theme;
        handle.set_max((max_width(self.config, handle.name(), bar_width), 1));
        match handle.status() {
            widgets::Status::Running => {
                let width = handle.frame(|f| if f.area.height == 0 { 0 } else { f.area.width });
                (width > 0).then_some(Piece::Frame { slot, width })
            }
            widgets::Status::Starting => None,
            widgets::Status::Building => {
                Some(Piece::Placeholder { slot, span: Span::styled(format!(" ⟳ {} ", handle.name()), Style::new().fg(theme.dim)) })
            }
            widgets::Status::Failed(_) => {
                Some(Piece::Placeholder { slot, span: Span::styled(format!(" ⚠ {} ", handle.name()), Style::new().fg(theme.red)) })
            }
        }
    }

    fn render(&self, buf: &mut Buffer, area: Rect, hitboxes: &mut Hitboxes<Slot>, cell_w: u32, bar_px: u32) {
        let theme = &self.config.theme;
        let sep = Span::styled("│", Style::new().fg(theme.border));
        let group = |g: usize| -> Vec<Piece> {
            self.groups[g].iter().enumerate().filter_map(|(i, handle)| self.piece((g, i), handle, area.width)).collect()
        };
        let (left, center, right) = (group(0), group(1), group(2));
        let width = |pieces: &[Piece]| -> u16 {
            let w: u16 = pieces.iter().map(Piece::width).fold(0, u16::saturating_add);
            w.saturating_add(pieces.len().saturating_sub(1) as u16)
        };

        let mut draw = |x: u16, pieces: &[Piece], limit: u16| {
            let mut x = x;
            for (i, piece) in pieces.iter().enumerate() {
                if i > 0 && x < limit {
                    buf.set_span(x, area.y, &sep, 1);
                    x += 1;
                }
                let w = piece.width().min(limit.saturating_sub(x));
                if w == 0 {
                    return;
                }
                match piece {
                    Piece::Frame { slot, .. } => {
                        let Some(handle) = self.widget(*slot) else { continue };
                        handle.frame(|frame| {
                            for cx in 0..w.min(frame.area.width) {
                                if let (Some(src), Some(dst)) = (frame.cell((cx, 0)), buf.cell_mut((x + cx, area.y))) {
                                    *dst = src.clone();
                                }
                            }
                        });
                        handle.set_place(Place { x: u32::from(x) * cell_w, bar_width: bar_px, output: self.instance.output.clone() });
                        hitboxes.push(Rect::new(x, area.y, w, 1), *slot);
                    }
                    Piece::Placeholder { slot, span } => {
                        buf.set_span(x, area.y, span, w);
                        hitboxes.push(Rect::new(x, area.y, w, 1), *slot);
                    }
                }
                x += w;
            }
        };

        let right_w = width(&right);
        let right_x = area.width.saturating_sub(right_w);
        draw(0, &left, right_x);
        let left_w = width(&left);
        let center_w = width(&center);
        let center_x = area.width.saturating_sub(center_w) / 2;
        if center_x > left_w && center_x + center_w < right_x {
            draw(center_x, &center, right_x);
        }
        draw(right_x, &right, area.width);
    }
}

/// Runs another rashell command in a new process.
pub fn spawn_self(args: &[&str]) {
    let exe = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "rashell".into());
    ui::spawn_detached(&exe, args);
}
