//! The dock (`dock@<output>`, `[dock] enabled`): the windows of the
//! workspace, revealed by touching the bottom edge. See `docs/design/dock.md`.
//!
//! Two surfaces, since a layer surface can't change size once made:
//!
//! - a strip a few pixels tall along the bottom edge, invisible, only
//!   watching for the pointer;
//! - the dock window, made when the pointer touches the strip: centered at
//!   the bottom, the `dock` widget's tiles in a border. It is dropped once
//!   the pointer has been outside it and the strip for `autoclose_ms`.
//!
//! The widget's surface stays open while the dock runs, so the dock shows
//! up already drawn.

use std::time::{Duration, Instant};

use raclettui::event::EventReader;
use raclettui::{Anchor, KeyboardInteractivity, Layer};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Widget;

use crate::core::daemon::Instance;
use crate::popup::widget_button;
use crate::ui::{self, Input, Pointer, Term};
use crate::widgets::kit::SurfaceKind;
use crate::widgets::kit::messages::Input as WidgetInput;
use crate::widgets::{Host, Status, SurfaceHandle};

/// The most room the dock's widget gets, in cells.
const MAX: (u16, u16) = (160, 3);

/// The dock window while it shows.
struct Shown {
    term: Term,
    events: EventReader,
    pointer: Pointer,
    /// The widget's size it was made for.
    content: (u16, u16),
}

/// The size of the widget's latest frame, `(0, 0)` when it draws nothing.
fn content(handle: &SurfaceHandle) -> (u16, u16) {
    if !matches!(handle.status(), Status::Running | Status::NotResponding) {
        return (0, 0);
    }
    handle.frame(|f| (f.area.width, f.area.height))
}

/// Shows the dock of the instance's output until its lifetime is over.
pub fn run(instance: &Instance, host: Host) -> Result<(), String> {
    let config = &*instance.config;
    let settings = &config.dock;
    let font_size = config.font_size;

    // the strip along the bottom edge: nothing drawn, it only feels the pointer
    let strip = instance
        .builder("rashell-dock-trigger", font_size)
        .set_layer(Layer::Top)
        .set_keyboard_interactivity(KeyboardInteractivity::None)
        .set_bg_alpha(0.0)
        .set_anchor(Anchor::Bottom)
        .set_anchor(Anchor::Left)
        .set_anchor(Anchor::Right)
        .set_height(settings.trigger.max(1))
        .set_exclusive_zone(0);
    let (cell_w, cell_h) = ui::cell_metrics(&strip);
    let (mut strip_term, strip_events) = ui::open(strip).map_err(|e| e.to_string())?;
    strip_term.draw(|_| {}).map_err(|e| e.to_string())?;
    let mut strip_pointer = Pointer::default();

    let kind = SurfaceKind::Desktop { output: instance.output.clone(), name: "dock".into() };
    let handle = host.open("dock", kind, MAX);
    handle.set_cell_size((cell_w, cell_h));

    let theme = config.theme;
    let autoclose = Duration::from_millis(settings.autoclose_ms);
    let mut shown: Option<Shown> = None;
    let mut inside_at = Instant::now();

    while !instance.life.over() {
        // the strip: wait on it while the dock is down, glance at it otherwise
        let wait = if shown.is_some() { Duration::ZERO } else { Duration::from_millis(50) };
        let mut reveal = false;
        for input in strip_pointer.wait(&strip_events, wait)? {
            match input {
                Input::Hover(Some(_)) => reveal = true,
                Input::Closed => return Err("the compositor closed the dock's strip".into()),
                _ => {}
            }
        }
        if reveal {
            inside_at = Instant::now();
        }

        // the dock follows the widget's size: made again when it changes
        let wanted = content(&handle);
        if shown.as_ref().is_some_and(|s| s.content != wanted) {
            shown = None;
            if wanted != (0, 0) {
                reveal = true;
            }
        }
        if reveal && shown.is_none() && wanted != (0, 0) {
            let (cols, rows) = (u32::from(wanted.0) + 2, u32::from(wanted.1) + 2);
            let builder = instance
                .builder("rashell-dock", font_size)
                .set_layer(Layer::Top)
                .set_keyboard_interactivity(KeyboardInteractivity::None)
                .set_bg_alpha(settings.bg_alpha)
                .set_anchor(Anchor::Bottom)
                .set_width(cols * cell_w)
                .set_height(rows * cell_h)
                .set_margin(0, 0, settings.margin, 0)
                .set_exclusive_zone(0);
            let (term, events) = ui::open(builder).map_err(|e| e.to_string())?;
            shown = Some(Shown { term, events, pointer: Pointer::default(), content: wanted });
        }

        let Some(dock) = &mut shown else { continue };
        handle.set_cell_size(dock.term.backend().cell_size());
        dock.term
            .draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
                buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                theme.block().border_style(Style::new().fg(theme.border)).render(area, buf);
                let inner = Rect::new(1, 1, area.width.saturating_sub(2), area.height.saturating_sub(2));
                handle.frame(|frame| {
                    for y in 0..frame.area.height.min(inner.height) {
                        for x in 0..frame.area.width.min(inner.width) {
                            if let (Some(src), Some(dst)) = (frame.cell((x, y)), buf.cell_mut((inner.x + x, inner.y + y))) {
                                crate::widgets::blit(dst, src);
                            }
                        }
                    }
                });
            })
            .map_err(|e| e.to_string())?;

        // input on the tiles, inside the border
        let local = |p: ratatui::layout::Position| (p.x.checked_sub(1), p.y.checked_sub(1));
        for input in dock.pointer.wait(&dock.events, Duration::from_millis(33))? {
            match input {
                Input::Click(click, pos) => {
                    if let (Some(x), Some(y)) = local(pos) {
                        handle.input(WidgetInput::Click { x, y, button: widget_button(click) });
                    }
                }
                Input::Hover(pos) => {
                    let pos = pos.and_then(|p| match local(p) {
                        (Some(x), Some(y)) => Some((x, y)),
                        _ => None,
                    });
                    handle.input(WidgetInput::Hover(pos));
                }
                Input::Closed => shown = None,
                _ => {}
            }
        }

        // collapse once the pointer has been away from the dock and the strip
        let inside = strip_pointer.pos.is_some() || shown.as_ref().is_some_and(|s| s.pointer.pos.is_some());
        if inside {
            inside_at = Instant::now();
        } else if inside_at.elapsed() >= autoclose {
            shown = None;
            handle.input(WidgetInput::Hover(None));
        }
    }
    Ok(())
}
