//! Popup windows showing a widget's popup surface.
//!
//! A widget opens a popup with `ctx.open_popup` (see `rashell_widget`): the
//! host opens a layer surface here, under the bar slot it came from or
//! centered under the bar edge for key bindings, draws the border and the
//! title, and passes input to the widget. Popups close with Esc (unless the
//! widget handles it), when the widget closes them, or when the pointer
//! stays away for `popup_autoclose_ms`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use raclettui::event::{KeyCode, KeyEvent, KeyModifiers};
use raclettui::{Anchor, KeyboardInteractivity, Layer};
use crate::widgets::kit::messages::{Button, Input as WidgetInput, Key, KeyCode as WidgetKey};
use crate::widgets::kit::PopupSpec;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::Widget;

use crate::core::config::Config;
use crate::ui::{self, Click, Input, Pointer};
use crate::widgets::{Status, SurfaceHandle};

/// Where a popup goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Left edge of the slot that opened it, in pixels. `u32::MAX` centers
    /// it (opened by a key binding).
    pub x: u32,
    /// Width of the bar in pixels.
    pub bar_width: u32,
    /// Output of the bar.
    pub output: Option<String>,
}

/// The widget key for a key event, `None` for keys widgets don't get.
pub fn widget_key(key: &KeyEvent) -> Option<Key> {
    let code = match key.code {
        KeyCode::Char(c) => WidgetKey::Char(c),
        KeyCode::Enter => WidgetKey::Enter,
        KeyCode::Esc => WidgetKey::Esc,
        KeyCode::Backspace => WidgetKey::Backspace,
        KeyCode::Delete => WidgetKey::Delete,
        KeyCode::Tab => WidgetKey::Tab,
        KeyCode::BackTab => WidgetKey::BackTab,
        KeyCode::Up => WidgetKey::Up,
        KeyCode::Down => WidgetKey::Down,
        KeyCode::Left => WidgetKey::Left,
        KeyCode::Right => WidgetKey::Right,
        KeyCode::Home => WidgetKey::Home,
        KeyCode::End => WidgetKey::End,
        KeyCode::PageUp => WidgetKey::PageUp,
        KeyCode::PageDown => WidgetKey::PageDown,
        KeyCode::F(n) => WidgetKey::F(n),
        _ => return None,
    };
    let m = key.modifiers;
    let mut modifiers = 0;
    for (flag, bit) in [(KeyModifiers::SHIFT, Key::SHIFT), (KeyModifiers::CONTROL, Key::CTRL), (KeyModifiers::ALT, Key::ALT), (KeyModifiers::SUPER, Key::SUPER)] {
        if m.contains(flag) {
            modifiers |= bit;
        }
    }
    Some(Key { code, modifiers })
}

pub fn widget_button(click: Click) -> Button {
    match click {
        Click::Left => Button::Left,
        Click::Right => Button::Right,
        Click::Middle => Button::Middle,
    }
}

/// Shows a widget's popup surface until it closes.
pub fn show(handle: &SurfaceHandle, spec: &PopupSpec, place: Option<Place>, config: &Config, close: &AtomicBool) -> Result<(), String> {
    let edge = match config.bar.position {
        crate::core::config::Position::Top | crate::core::config::Position::Left | crate::core::config::Position::Right => Anchor::Top,
        crate::core::config::Position::Bottom => Anchor::Bottom,
    };
    let builder = ui::builder(config, "rashell-popup", config.font_size)
        .set_layer(Layer::Overlay)
        .set_bg_alpha(config.notifications.bg_alpha);
    let (cell_w, cell_h) = ui::cell_metrics(&builder);
    let (cols, rows) = (spec.size.0 + 2, spec.size.1 + 2);
    let (width, height) = (u32::from(cols) * cell_w, u32::from(rows) * cell_h);
    let builder = builder.set_width(width);
    let builder = match spec.side {
        // a full-height panel at the side, the keyboard on demand
        Some(side) => {
            let side = if side == crate::widgets::kit::Side::Left { Anchor::Left } else { Anchor::Right };
            builder.set_anchor(Anchor::Top).set_anchor(Anchor::Bottom).set_anchor(side).set_margin(4, 4, 4, 4).set_keyboard_interactivity(KeyboardInteractivity::OnDemand)
        }
        None => builder.set_height(height).set_anchor(edge),
    };
    let builder = match &place {
        _ if spec.side.is_some() => builder,
        // under its slot, kept on screen
        Some(place) if place.x != u32::MAX => {
            let left = place.x.min(place.bar_width.saturating_sub(width + 8)).max(8) as i32;
            builder.set_anchor(Anchor::Left).set_margin(4, 0, 4, left).set_keyboard_interactivity(KeyboardInteractivity::OnDemand)
        }
        // a key binding: centered, with the keyboard
        _ => builder.set_margin(4, 0, 4, 0).set_keyboard_interactivity(KeyboardInteractivity::Exclusive),
    };
    let builder = match place.and_then(|p| p.output) {
        Some(output) => builder.set_output(output),
        None => builder,
    };
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

    let theme = config.theme;
    let autoclose = Duration::from_millis(config.bar.popup_autoclose_ms);
    let mut pointer = Pointer::default();

    while !close.load(Ordering::Acquire) {
        if matches!(handle.status(), Status::Failed(_)) {
            return Ok(());
        }
        handle.set_cell_size(term.backend().cell_size());
        let mut inner = Rect::default();
        term.draw(|f| {
            let area = f.area();
            let buf = f.buffer_mut();
            let block = theme
                .block()
                .border_style(Style::new().fg(theme.accent))
                .title(Span::styled(format!(" {} ", spec.title), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
                .style(Style::new().bg(theme.bg).fg(theme.fg));
            inner = block.inner(area);
            block.render(area, buf);
            // a side panel is as tall as the screen lets it be
            if spec.side.is_some() {
                handle.set_max((inner.width, inner.height));
            }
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

        let local = |p: ratatui::layout::Position| inner.contains(p).then(|| (p.x - inner.x, p.y - inner.y));
        for input in pointer.wait(&events, Duration::from_millis(33))? {
            match input {
                Input::Key(key) if key.is_press() => {
                    if key.code == KeyCode::Esc && spec.esc_closes {
                        return Ok(());
                    }
                    if let Some(key) = widget_key(&key) {
                        handle.input(WidgetInput::Key(key));
                    }
                }
                Input::Click(click, pos) => {
                    if let Some((x, y)) = local(pos) {
                        handle.input(WidgetInput::Click { x, y, button: widget_button(click) });
                    }
                }
                Input::Scroll(steps, pos) => {
                    if let Some((x, y)) = local(pos) {
                        handle.input(WidgetInput::Scroll { x, y, steps });
                    }
                }
                Input::Hover(pos) => handle.input(WidgetInput::Hover(pos.and_then(local))),
                Input::Closed => return Ok(()),
                _ => {}
            }
        }
        if spec.autoclose && !autoclose.is_zero() && pointer.away_for(autoclose) {
            return Ok(());
        }
    }
    Ok(())
}
