//! Popups opened from the bar modules.
//!
//! Each popup is a separate layer surface on its own thread, placed under
//! the module that opened it. Popups close with Esc, another click on their
//! module, or when the pointer stays away from them (`popup_autoclose_ms`).

mod bluetooth;
mod calendar;
mod clipboard;
mod network;
mod notifications;
mod player;
mod power;
mod volume;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use raclettui::event::{KeyCode, KeyEvent};
use raclettui::{Anchor, KeyboardInteractivity, Layer};
use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::config::{Config, Theme};
use crate::icons::{self, Icons};
use crate::services::{Services, Status};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PopupKind {
    Calendar,
    Player,
    Clipboard,
    Bluetooth,
    Network,
    Volume,
    Notifications,
    Power,
}

pub struct Handle {
    pub kind: PopupKind,
    close: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

impl Handle {
    pub fn close(&self) {
        self.close.store(true, Ordering::Relaxed);
    }

    pub fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }
}

pub enum Flow {
    Continue,
    Close,
}

/// Everything a popup needs to act.
pub struct Ctx {
    pub config: Config,
    pub services: Services,
    pub icons: &'static Icons,
}

/// State available while drawing.
pub struct Draw<'a, A> {
    pub status: &'a Status,
    pub theme: &'a Theme,
    pub icons: &'static Icons,
    pub hits: &'a mut Hitboxes<A>,
    pub hover: Option<Position>,
}

impl<A: Clone> Draw<'_, A> {
    pub fn hovered(&self, rect: Rect) -> bool {
        self.hover.is_some_and(|p| rect.contains(p))
    }

    /// Draws a clickable `[label]` button and returns its width.
    pub fn button(&mut self, f: &mut Frame, x: u16, y: u16, label: &str, action: A, active: bool) -> u16 {
        let text = format!("[{label}]");
        let rect = Rect::new(x, y, text.chars().count() as u16, 1).intersection(f.area());
        let style = if self.hovered(rect) {
            Style::new().fg(self.theme.bg).bg(self.theme.accent)
        } else if active {
            Style::new().fg(self.theme.accent).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(self.theme.fg)
        };
        f.render_widget(Paragraph::new(text).style(style), rect);
        self.hits.push(rect, action);
        rect.width
    }

    /// Draws a selectable full width row, highlighted when selected or hovered.
    pub fn row(&mut self, f: &mut Frame, rect: Rect, spans: Vec<Span<'static>>, action: A, selected: bool) {
        let style = if selected {
            Style::new().bg(self.theme.surface).add_modifier(Modifier::BOLD)
        } else if self.hovered(rect) {
            Style::new().bg(self.theme.surface)
        } else {
            Style::new()
        };
        f.render_widget(Paragraph::new(Line::from(spans)).style(style), rect);
        self.hits.push(rect, action);
    }

    pub fn dim(&self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), Style::new().fg(self.theme.dim))
    }

    pub fn text(&self, text: impl Into<String>) -> Span<'static> {
        Span::styled(text.into(), Style::new().fg(self.theme.fg))
    }

    pub fn colored(&self, text: impl Into<String>, color: ratatui::style::Color) -> Span<'static> {
        Span::styled(text.into(), Style::new().fg(color))
    }
}

pub trait Content: 'static {
    type Action: Clone;

    fn title(&self) -> String;
    /// Size in cells, including the border. Fixed for the popup's lifetime.
    fn size(&self) -> (u16, u16);
    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Self::Action>);
    fn key(&mut self, _key: &KeyEvent, _ctx: &Ctx) -> Flow {
        Flow::Continue
    }
    fn click(&mut self, _action: Self::Action, _click: Click, _ctx: &Ctx) -> Flow {
        Flow::Continue
    }
    fn scroll(&mut self, _action: Option<Self::Action>, _steps: i32, _ctx: &Ctx) {}
    /// Whether the popup is waiting for text input and must not close itself.
    fn typing(&self) -> bool {
        false
    }
}

impl PopupKind {
    pub const NAMES: [&str; 8] = ["calendar", "player", "clipboard", "bluetooth", "network", "volume", "notifications", "power"];

    pub fn parse(name: &str) -> Option<Self> {
        const KINDS: [PopupKind; 8] = [
            PopupKind::Calendar,
            PopupKind::Player,
            PopupKind::Clipboard,
            PopupKind::Bluetooth,
            PopupKind::Network,
            PopupKind::Volume,
            PopupKind::Notifications,
            PopupKind::Power,
        ];
        PopupKind::NAMES.iter().position(|n| *n == name).map(|i| KINDS[i])
    }
}

/// Where a popup opened from the bar goes.
#[derive(Debug, Clone)]
pub struct Place {
    /// Left edge of the module that opened it, in pixels.
    pub x: u32,
    /// Width of the bar in pixels.
    pub bar_width: u32,
    /// Output of the bar.
    pub output: Option<String>,
}

/// Opens a popup on its own thread: below a bar module when `place` is
/// given, otherwise centered under the screen edge with the keyboard
/// grabbed (for key bindings).
pub fn open(kind: PopupKind, place: Option<Place>, config: Config, services: Services) -> Handle {
    let close = Arc::new(AtomicBool::new(false));
    let done = Arc::new(AtomicBool::new(false));
    let (thread_close, thread_done) = (close.clone(), done.clone());
    crate::services::spawn("popup", move || {
        if let Err(e) = show(kind, place, config, services, &thread_close) {
            crate::log::warn!("popup failed: {e}");
        }
        thread_done.store(true, Ordering::Relaxed);
    });
    Handle { kind, close, done }
}

/// `rashell popup <name>`: a popup centered under the screen edge that grabs
/// the keyboard, to be bound to a key.
pub fn standalone(config: Config, name: &str) -> Result<(), String> {
    let kind = PopupKind::parse(name).ok_or_else(|| format!("unknown popup `{name}`, one of: {}", PopupKind::NAMES.join(", ")))?;
    let services = Services::start(config.notifications.history_size);
    // give the services a moment to fill in their state
    std::thread::sleep(Duration::from_millis(400));
    show(kind, None, config, services, &AtomicBool::new(false))
}

fn show(kind: PopupKind, place: Option<Place>, config: Config, services: Services, close: &AtomicBool) -> Result<(), String> {
    let ctx = Ctx { icons: icons::get(config.icons), config, services };
    let thread_close = close;
    match kind {
            PopupKind::Calendar => run(calendar::Calendar::new(), ctx, place, thread_close),
            PopupKind::Player => run(player::Player, ctx, place, thread_close),
            PopupKind::Clipboard => run(clipboard::Clipboard::default(), ctx, place, thread_close),
            PopupKind::Bluetooth => run(bluetooth::Bluetooth::default(), ctx, place, thread_close),
            PopupKind::Network => run(network::Network::default(), ctx, place, thread_close),
            PopupKind::Volume => run(volume::Volume, ctx, place, thread_close),
            PopupKind::Notifications => run(notifications::Notifications::default(), ctx, place, thread_close),
            PopupKind::Power => run(power::Power::default(), ctx, place, thread_close),
    }
}

fn run<C: Content>(mut content: C, ctx: Ctx, place: Option<Place>, close: &AtomicBool) -> Result<(), String> {
    let config = &ctx.config;
    let edge = match config.bar.position {
        crate::config::Position::Top => Anchor::Top,
        crate::config::Position::Bottom => Anchor::Bottom,
    };
    let builder = ui::builder(config, "rashell-popup", config.font_size)
        .set_layer(Layer::Overlay)
        .set_bg_alpha(config.notifications.bg_alpha);
    let (cell_w, cell_h) = ui::cell_metrics(&builder);
    let (cols, rows) = content.size();
    let (width, height) = (cols as u32 * cell_w, rows as u32 * cell_h);
    let builder = builder.set_width(width).set_height(height);
    let builder = match place {
        // keep the popup on screen, aligned with the module when possible
        Some(place) => {
            let left = place.x.min(place.bar_width.saturating_sub(width + 8)).max(8) as i32;
            let builder = builder
                .set_anchor(edge)
                .set_anchor(Anchor::Left)
                .set_margin(4, 0, 4, left)
                .set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
            match place.output {
                Some(output) => builder.set_output(output),
                None => builder,
            }
        }
        None => builder
            .set_anchor(edge)
            .set_margin(4, 0, 4, 0)
            .set_keyboard_interactivity(KeyboardInteractivity::Exclusive),
    };
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

    let theme = config.theme;
    let autoclose = Duration::from_millis(config.bar.popup_autoclose_ms);
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<C::Action> = Hitboxes::new();

    while !close.load(Ordering::Relaxed) {
        hits.clear();
        term.draw(|f| {
            let status = ctx.services.shared.lock();
            let area = f.area();
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme.accent))
                .title(Span::styled(format!(" {} ", content.title()), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
                .style(Style::new().bg(theme.bg).fg(theme.fg));
            let inner = block.inner(area);
            f.render_widget(block, area);
            let mut draw = Draw { status: &status, theme: &theme, icons: ctx.icons, hits: &mut hits, hover: pointer.pos };
            content.draw(f, inner, &mut draw);
        })
        .map_err(|e| e.to_string())?;

        for input in pointer.wait(&events, Duration::from_millis(100))? {
            let flow = match input {
                Input::Key(key) if key.is_press() => {
                    if key.code == KeyCode::Esc && !content.typing() {
                        Flow::Close
                    } else {
                        content.key(&key, &ctx)
                    }
                }
                Input::Click(click, pos) => match hits.at(pos) {
                    Some((_, action)) => content.click(action, click, &ctx),
                    None => Flow::Continue,
                },
                Input::Scroll(steps, pos) => {
                    content.scroll(hits.at(pos).map(|h| h.1), steps, &ctx);
                    Flow::Continue
                }
                Input::Closed => Flow::Close,
                _ => Flow::Continue,
            };
            if let Flow::Close = flow {
                return Ok(());
            }
        }
        if !autoclose.is_zero() && !content.typing() && pointer.away_for(autoclose) {
            return Ok(());
        }
    }
    Ok(())
}

/// A horizontal gauge like `━━━━━━──────`, returns the spans.
pub fn gauge(width: u16, fraction: f32, fill: ratatui::style::Color, empty: ratatui::style::Color) -> Vec<Span<'static>> {
    let filled = ((fraction.clamp(0.0, 1.0) * width as f32).round() as u16).min(width);
    vec![
        Span::styled("━".repeat(filled as usize), Style::new().fg(fill)),
        Span::styled("─".repeat((width - filled) as usize), Style::new().fg(empty)),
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

/// Formats a duration as `m:ss`.
pub fn clock(d: Duration) -> String {
    let secs = d.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}
