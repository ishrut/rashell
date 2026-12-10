//! On-screen displays: volume, microphone, brightness, caps lock, keyboard
//! layout and power profile changes, and toasts from scripts
//! (`rashell msg toast`).
//!
//! A watcher compares the services' state every 100 ms, so changes show
//! whatever made them (media keys, `wpctl`, a widget). Levels draw as a
//! vertical bar at the right edge (or horizontal at the top or bottom),
//! text as a small pill. The window lets clicks through and goes away
//! after `[osd] timeout_ms`.

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use raclettui::{Anchor, KeyboardInteractivity, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

use crate::core::bus::Bus;
use crate::core::config::{Config, OsdPosition};
use crate::services::Shared;
use crate::ui;

/// Something to show.
#[derive(Debug, Clone, PartialEq)]
pub enum Show {
    /// A level from 0 to 1 (more when amplified), with an icon and, for
    /// toasts, a label.
    Level { icon: String, value: f32, muted: bool, label: Option<String> },
    /// A line of text with an icon.
    Text { icon: String, text: String },
}

/// The state the OSD follows.
#[derive(Debug, Clone, Default, PartialEq)]
struct Snapshot {
    sink: Option<(u32, f32, bool)>,
    source: Option<(u32, f32, bool)>,
    brightness: Option<u8>,
    caps_lock: bool,
    layout: Option<String>,
    profile: Option<String>,
}

fn snapshot(shared: &Shared) -> Snapshot {
    let status = shared.lock();
    let device = |d: Option<&crate::widgets::kit::api::audio::Device>| d.map(|d| (d.id, d.volume, d.muted));
    Snapshot {
        sink: device(status.audio.default_sink()),
        source: device(status.audio.default_source()),
        brightness: status.brightness.displays.first().map(|d| d.percent),
        caps_lock: crate::widgets::lock_led("capslock"),
        layout: status.compositor.keyboard_layouts.get(status.compositor.current_layout).cloned(),
        profile: status.power.profile.clone(),
    }
}

/// What changed between two snapshots, as something to show.
fn changes(old: &Snapshot, new: &Snapshot, config: &Config) -> Option<Show> {
    let wants = |name: &str| config.osd.show.iter().any(|s| s == name);
    let icons = config.icons;
    let set = crate::widgets::kit::icons::get(icons);
    match (old.sink, new.sink) {
        // the same device louder, quieter or muted
        (Some((a, v0, m0)), Some((b, v1, m1))) if a == b && ((v0 - v1).abs() > 0.004 || m0 != m1) && wants("volume") => {
            return Some(Show::Level { icon: if m1 { set.muted } else { set.volume }.into(), value: v1, muted: m1, label: None });
        }
        _ => {}
    }
    match (old.source, new.source) {
        (Some((a, v0, m0)), Some((b, v1, m1))) if a == b && ((v0 - v1).abs() > 0.004 || m0 != m1) && wants("mic") => {
            return Some(Show::Level { icon: set.mic.into(), value: v1, muted: m1, label: None });
        }
        _ => {}
    }
    if let (Some(a), Some(b)) = (old.brightness, new.brightness)
        && a != b
        && wants("brightness")
    {
        return Some(Show::Level { icon: set.brightness.into(), value: f32::from(b) / 100.0, muted: false, label: None });
    }
    if old.caps_lock != new.caps_lock && wants("caps_lock") {
        return Some(Show::Text { icon: set.caps_lock.into(), text: if new.caps_lock { "caps lock on" } else { "caps lock off" }.into() });
    }
    if old.layout.is_some() && old.layout != new.layout && wants("layout") {
        return Some(Show::Text { icon: set.keyboard.into(), text: new.layout.clone().unwrap_or_default() });
    }
    if old.profile.is_some() && old.profile != new.profile && wants("profile") {
        let profile = new.profile.clone().unwrap_or_default();
        let icon = match profile.as_str() {
            "power-saver" => set.power_saver,
            "performance" => set.performance,
            _ => set.balanced,
        };
        return Some(Show::Text { icon: icon.into(), text: profile.replace('-', " ") });
    }
    None
}

/// Where to send what to show, once the OSD runs.
static SENDER: std::sync::Mutex<Option<Sender<Show>>> = std::sync::Mutex::new(None);

/// Shows something, if the OSD runs; returns whether it does.
pub fn show(show: Show) -> bool {
    SENDER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|tx| tx.send(show).is_ok())
}

/// A toast from text: `text`, or a level when it ends in a percentage
/// (`"volume 40%"`).
pub fn toast(text: &str) -> Show {
    let icon = crate::widgets::kit::icons::get(crate::core::config::IconSet::Unicode).bell.to_string();
    if let Some((label, last)) = text.trim().rsplit_once(' ')
        && let Some(Ok(percent)) = last.strip_suffix('%').map(str::parse::<f32>)
    {
        return Show::Level { icon, value: percent / 100.0, muted: false, label: Some(label.trim().to_string()) };
    }
    Show::Text { icon, text: text.trim().to_string() }
}

/// Starts the OSD: a watcher of `shared` and the window.
pub fn start(bus: &Bus, shared: Shared) {
    let (tx, rx) = mpsc::channel();
    *SENDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx.clone());
    let watcher_bus = bus.clone();
    let watcher_tx = tx.clone();
    crate::services::spawn("osd-watch", move || {
        // the services fill in at start: nothing to show for that
        std::thread::sleep(Duration::from_secs(3));
        let mut last = snapshot(&shared);
        while !watcher_bus.stopping() {
            std::thread::sleep(Duration::from_millis(100));
            let now = snapshot(&shared);
            let config = watcher_bus.config().get();
            if config.osd.enabled
                && let Some(show) = changes(&last, &now, &config)
                && watcher_tx.send(show).is_err()
            {
                return;
            }
            last = now;
        }
    });
    let window_bus = bus.clone();
    crate::services::spawn("osd", move || {
        if let Err(e) = run(&window_bus, rx) {
            crate::core::log::warn!("no on-screen display: {e}");
        }
    });
}

/// Size of the window for `show`, in cells.
fn shape(show: &Show, position: OsdPosition) -> (u16, u16) {
    match (show, position) {
        // a label doesn't fit a vertical bar: labelled levels lie down
        (Show::Level { label: None, .. }, OsdPosition::Left | OsdPosition::Right) => (6, 14),
        (Show::Level { label, .. }, _) => (32 + label.as_ref().map_or(0, |l| label_width(l) + 1), 3),
        (Show::Text { text, .. }, _) => ((text.chars().count() as u16 + 8).clamp(12, 48), 3),
    }
}

/// Cells a level's label takes.
fn label_width(label: &str) -> u16 {
    label.chars().count().min(24) as u16
}

/// Draws an OSD.
pub fn draw(show: &Show, position: OsdPosition, theme: &crate::core::config::Theme, buf: &mut Buffer, area: Rect) {
    if area.is_empty() {
        return;
    }
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    theme.block().border_style(Style::new().fg(theme.border)).render(area, buf);
    let inner = Rect::new(area.x + 1, area.y + 1, area.width.saturating_sub(2), area.height.saturating_sub(2));
    if inner.is_empty() {
        return;
    }
    let accent = Style::new().fg(theme.accent);
    match show {
        Show::Level { icon, value, muted, label } => {
            let color = if *muted { theme.dim } else if *value > 1.0 { theme.red } else { theme.accent };
            let percent = format!("{:.0}", value * 100.0);
            let vertical = matches!(position, OsdPosition::Left | OsdPosition::Right) && label.is_none();
            if vertical {
                // the number on top, the icon below, the bar between
                let center = |text: &str| inner.x + inner.width.saturating_sub(text.chars().count() as u16) / 2;
                buf.set_stringn(center(&percent), inner.y, &percent, inner.width as usize, Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
                let bottom = inner.bottom() - 1;
                buf.set_stringn(center(icon), bottom, icon, inner.width as usize, accent);
                let bar = Rect::new(inner.x + inner.width.saturating_sub(2) / 2, inner.y + 2, 2.min(inner.width), inner.height.saturating_sub(4));
                const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
                let filled = (value.clamp(0.0, 1.0) * f32::from(bar.height) * 8.0).round() as u16;
                for row in 0..bar.height {
                    let y = bar.bottom() - 1 - row;
                    let fill = filled.saturating_sub(row * 8).min(8) as usize;
                    let (symbol, style) = if fill == 0 { ("│", Style::new().fg(theme.border)) } else { (EIGHTHS[fill], Style::new().fg(color)) };
                    for x in bar.left()..bar.right() {
                        buf.set_string(x, y, if fill == 0 && x > bar.left() { " " } else { symbol }, style);
                    }
                }
            } else {
                let y = inner.y + inner.height / 2;
                buf.set_stringn(inner.x + 1, y, icon, 2, accent);
                // the label after the icon, the bar after the label
                let mut start = 4;
                if let Some(text) = label.as_deref().filter(|l| !l.is_empty()) {
                    let width = label_width(text).min(inner.width.saturating_sub(start));
                    buf.set_stringn(inner.x + start, y, crate::ui::ellipsize(text, width as usize), width as usize, Style::new().fg(theme.fg));
                    start += width + 1;
                }
                let number = format!("{percent:>3}%");
                let bar_w = inner.width.saturating_sub(start + 1 + number.len() as u16 + 1);
                let filled = (value.clamp(0.0, 1.0) * f32::from(bar_w)).round() as u16;
                for x in 0..bar_w {
                    let (symbol, style) = if x < filled { ("━", Style::new().fg(color)) } else { ("─", Style::new().fg(theme.border)) };
                    buf.set_string(inner.x + start + x, y, symbol, style);
                }
                if inner.width > start + bar_w + 1 {
                    buf.set_stringn(inner.x + start + 1 + bar_w, y, number, (inner.width - start - 1 - bar_w) as usize, Style::new().fg(theme.fg));
                }
            }
        }
        Show::Text { icon, text } => {
            let y = inner.y + inner.height / 2;
            let line = format!("{icon}  {text}");
            let x = inner.x + inner.width.saturating_sub(line.chars().count() as u16) / 2;
            buf.set_stringn(x, y, icon, inner.width as usize, accent);
            let tx = x + icon.chars().count() as u16 + 2;
            buf.set_stringn(tx, y, ui::ellipsize(text, inner.right().saturating_sub(tx) as usize), inner.right().saturating_sub(tx) as usize, Style::new().fg(theme.fg));
        }
    }
}

fn run(bus: &Bus, rx: Receiver<Show>) -> Result<(), String> {
    // the open window, the size it was made for, and when it goes
    let mut window: Option<(ui::Term, raclettui::event::EventReader, (u16, u16))> = None;
    let mut until = Instant::now();
    let mut showing: Option<Show> = None;
    let mut pointer = ui::Pointer::default();
    while !bus.stopping() {
        let next = match &window {
            Some(_) => rx.recv_timeout(Duration::from_millis(30)).ok(),
            None => match rx.recv_timeout(Duration::from_millis(500)) {
                Ok(show) => Some(show),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
            },
        };
        let config = bus.config().get();
        let position = config.osd.position;
        if let Some(show) = next {
            let size = shape(&show, position);
            if window.as_ref().is_none_or(|w| w.2 != size) {
                // the old window goes before the new one opens
                drop(window.take());
                let builder = ui::builder(&config, "rashell-osd", config.font_size)
                    .set_layer(Layer::Overlay)
                    .set_keyboard_interactivity(KeyboardInteractivity::None)
                    .set_click_through(true)
                    .set_exclusive_zone(-1)
                    .set_bg_alpha(config.osd.bg_alpha);
                let (cw, ch) = ui::cell_metrics(&builder);
                let builder = builder.set_width(u32::from(size.0) * cw).set_height(u32::from(size.1) * ch);
                let builder = match position {
                    OsdPosition::Right => builder.set_anchor(Anchor::Right).set_margin(0, 16, 0, 0),
                    OsdPosition::Left => builder.set_anchor(Anchor::Left).set_margin(0, 0, 0, 16),
                    OsdPosition::Top => builder.set_anchor(Anchor::Top).set_margin(48, 0, 0, 0),
                    OsdPosition::Bottom => builder.set_anchor(Anchor::Bottom).set_margin(0, 0, 64, 0),
                };
                let (term, events) = ui::open(builder).map_err(|e| e.to_string())?;
                window = Some((term, events, size));
            }
            showing = Some(show);
            until = Instant::now() + Duration::from_millis(config.osd.timeout_ms);
        }
        if Instant::now() >= until {
            window = None;
            showing = None;
            continue;
        }
        if let (Some((term, events, _)), Some(show)) = (window.as_mut(), &showing) {
            let theme = config.theme;
            term.draw(|f| {
                let area = f.area();
                draw(show, position, &theme, f.buffer_mut(), area);
            })
            .map_err(|e| e.to_string())?;
            // nothing to read, but the queue is kept empty
            let _ = pointer.wait(events, Duration::ZERO);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_become_osds() {
        let config = Config::default();
        let base = Snapshot { sink: Some((1, 0.5, false)), source: Some((2, 1.0, false)), brightness: Some(40), caps_lock: false, layout: Some("us".into()), profile: Some("balanced".into()) };
        assert_eq!(changes(&base, &base, &config), None);
        let louder = Snapshot { sink: Some((1, 0.55, false)), ..base.clone() };
        assert!(matches!(changes(&base, &louder, &config), Some(Show::Level { value, .. }) if (value - 0.55).abs() < 1e-6));
        // another default device is not a volume change
        let other = Snapshot { sink: Some((9, 0.2, false)), ..base.clone() };
        assert_eq!(changes(&base, &other, &config), None);
        let caps = Snapshot { caps_lock: true, ..base.clone() };
        assert!(matches!(changes(&base, &caps, &config), Some(Show::Text { text, .. }) if text == "caps lock on"));
        let layout = Snapshot { layout: Some("de".into()), ..base.clone() };
        assert!(matches!(changes(&base, &layout, &config), Some(Show::Text { text, .. }) if text == "de"));
        let dim = Snapshot { brightness: Some(30), ..base.clone() };
        assert!(matches!(changes(&base, &dim, &config), Some(Show::Level { .. })));
        let mut quiet = Config::default();
        quiet.osd.show.retain(|s| s != "brightness");
        assert_eq!(changes(&base, &dim, &quiet), None);
    }

    #[test]
    fn toasts() {
        assert!(matches!(toast("volume 40%"), Show::Level { value, label: Some(l), .. } if (value - 0.4).abs() < 1e-6 && l == "volume"));
        // the text stays, and lies down even where levels stand up
        let show = toast("Battery at 20%");
        assert!(matches!(&show, Show::Level { label: Some(l), .. } if l == "Battery at"));
        assert_eq!(shape(&show, OsdPosition::Right), (32 + 11, 3));
        assert!(matches!(toast(" saved "), Show::Text { text, .. } if text == "saved"));
        assert!(matches!(toast("50%"), Show::Text { .. }));
    }

    #[test]
    fn draws_at_any_size() {
        let theme = crate::core::config::Theme::default();
        let shows = [
            Show::Level { icon: "◂)".into(), value: 0.42, muted: false, label: None },
            Show::Level { icon: "x".into(), value: 1.3, muted: true, label: None },
            Show::Level { icon: "x".into(), value: 0.2, muted: false, label: Some("a rather long label for a level".into()) },
            Show::Text { icon: "⌨".into(), text: "us (intl)".into() }];
        for show in &shows {
            for position in [OsdPosition::Right, OsdPosition::Bottom] {
                for (w, h) in [(0, 0), (1, 1), (2, 3), (6, 14), (32, 3), (60, 20)] {
                    let area = Rect::new(0, 0, w, h);
                    let mut buf = Buffer::empty(area);
                    draw(show, position, &theme, &mut buf, area);
                }
            }
        }
    }
}
