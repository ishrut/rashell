//! Output profiles (`[[display.profiles]]`): monitor setups applied through
//! the compositor, at runtime only (niri's config stays as it is).
//!
//! When the connected outputs change, the profile naming exactly those is
//! applied (`[display] auto`). A profile applied by hand
//! (`rashell msg display apply <name>`) asks to be kept: unless confirmed
//! within `revert_seconds`, the previous setup comes back, so a mode the
//! monitor can't show is never a trap.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use raclettui::event::KeyCode;
use raclettui::{KeyboardInteractivity, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

use crate::core::bus::Bus;
use crate::core::config::{Config, DisplayProfile, OutputSettings, Theme};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

/// The profile for a set of connected outputs.
pub fn matching<'a>(config: &'a Config, connected: &BTreeSet<String>) -> Option<&'a DisplayProfile> {
    config.display.profiles.iter().find(|p| p.outputs.keys().cloned().collect::<BTreeSet<_>>() == *connected)
}

/// Applies settings, outputs being turned off last so one stays on.
fn apply_settings(outputs: &[(String, OutputSettings)]) -> Result<(), String> {
    let compositor = crate::compositor::get();
    let mut errors = Vec::new();
    for (name, settings) in outputs.iter().filter(|(_, s)| !s.off).chain(outputs.iter().filter(|(_, s)| s.off)) {
        if let Err(e) = compositor.configure_output(name, settings) {
            errors.push(format!("{name}: {e}"));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("; ")) }
}

/// Applies a profile by name; with `confirm`, reverts unless kept.
pub fn apply(bus: &Bus, name: &str, confirm: bool) -> Result<(), String> {
    let config = bus.config().get();
    let profile = config.display.profiles.iter().find(|p| p.name == name).ok_or_else(|| format!("no display profile named `{name}`"))?.clone();
    let before = crate::compositor::get().output_states();
    let wanted: Vec<(String, OutputSettings)> = profile.outputs.into_iter().collect();
    apply_settings(&wanted)?;
    crate::core::log::info!("applied the display profile {name}");
    if confirm {
        let bus = bus.clone();
        crate::services::spawn("display-confirm", move || {
            let seconds = bus.config().get().display.revert_seconds.max(3);
            let kept = ask(&bus, seconds).unwrap_or_else(|e| {
                crate::core::log::warn!("could not ask to keep the display settings: {e}");
                false
            });
            if !kept {
                crate::core::log::info!("reverting the display settings");
                if let Err(e) = apply_settings(&before) {
                    crate::core::log::warn!("reverting: {e}");
                }
            }
        });
    }
    Ok(())
}

/// The current setup, as a profile to paste into the configuration.
pub fn current_toml(name: &str) -> String {
    let mut out = format!("[[display.profiles]]\nname = \"{name}\"\n");
    for (output, settings) in crate::compositor::get().output_states() {
        let table = toml::to_string(&settings).unwrap_or_default();
        out.push_str(&format!("\n[display.profiles.outputs.{output}]\n{table}"));
    }
    out
}

/// Applies the matching profile whenever the connected outputs change.
pub fn watch(bus: &Bus) {
    let mut last: Option<BTreeSet<String>> = None;
    let mut version = u64::MAX;
    while !bus.stopping() {
        std::thread::sleep(Duration::from_secs(1));
        let now_version = bus.outputs().version();
        if now_version == version {
            continue;
        }
        version = now_version;
        let config = bus.config().get();
        if !config.display.auto || config.display.profiles.is_empty() {
            continue;
        }
        let connected: BTreeSet<String> = crate::compositor::get().output_states().into_iter().map(|(n, _)| n).collect();
        if last.as_ref() == Some(&connected) {
            continue;
        }
        last = Some(connected.clone());
        if let Some(profile) = matching(&config, &connected) {
            let name = profile.name.clone();
            if let Err(e) = apply(bus, &name, false) {
                crate::core::log::warn!("display profile {name}: {e}");
            }
        }
    }
}

const KEEP: u8 = 1;
const REVERT: u8 = 2;

/// Draws the keep-or-revert question.
pub fn draw_ask(theme: &Theme, rounded: bool, left: u32, buf: &mut Buffer, area: Rect, hits: &mut Hitboxes<u8>) {
    if area.is_empty() {
        return;
    }
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    theme.block().border_style(Style::new().fg(theme.accent)).render(area, buf);
    let inner = Rect::new(area.x + 1, area.y + 1, area.width.saturating_sub(2), area.height.saturating_sub(2));
    if inner.is_empty() {
        return;
    }
    let center = |text: &str| inner.x + inner.width.saturating_sub(text.chars().count() as u16) / 2;
    let title = "Keep these display settings?";
    buf.set_stringn(center(title), inner.y, title, inner.width as usize, Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
    if inner.height > 1 {
        let text = format!("reverting in {left} s");
        buf.set_stringn(center(&text), inner.y + 1, &text, inner.width as usize, Style::new().fg(theme.dim));
    }
    if inner.height > 3 {
        let y = inner.bottom() - 1;
        let (keep, revert) = (" keep ", " revert ");
        // two chips: keeping is the accent
        let x = center(&format!("[{keep}]  [{revert}]"));
        let rect = ui::chip(buf, x, y, keep, ui::ChipStyle { fg: theme.bg, bg: theme.accent, bold: true }, rounded);
        hits.push(rect.intersection(inner), KEEP);
        let rx = x + keep.len() as u16 + 4;
        let rect = ui::chip(buf, rx, y, revert, ui::ChipStyle { fg: theme.fg, bg: theme.surface, bold: false }, rounded);
        hits.push(rect.intersection(inner), REVERT);
    }
}

/// Asks to keep the new setup; `false` when it should revert.
fn ask(bus: &Bus, seconds: u32) -> Result<bool, String> {
    let config = bus.config().get();
    // the outputs may still be settling
    std::thread::sleep(Duration::from_millis(500));
    let builder = ui::builder(&config, "rashell-display", config.font_size).set_layer(Layer::Overlay).set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    let (cw, ch) = ui::cell_metrics(&builder);
    let builder = builder.set_width(40 * cw).set_height(6 * ch);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(u64::from(seconds));
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<u8> = Hitboxes::new();
    while Instant::now() < deadline && !bus.stopping() {
        let left = deadline.saturating_duration_since(Instant::now()).as_secs() as u32 + 1;
        hits.clear();
        let theme = bus.config().get().theme;
        let rounded = bus.config().get().icons == crate::widgets::kit::icons::IconSet::Nerd;
        term.draw(|f| {
            let area = f.area();
            draw_ask(&theme, rounded, left, f.buffer_mut(), area, &mut hits);
        })
        .map_err(|e| e.to_string())?;
        for input in pointer.wait(&events, Duration::from_millis(200))? {
            match input {
                Input::Key(key) if key.is_press() => match key.code {
                    KeyCode::Enter | KeyCode::Char('k' | 'y') => return Ok(true),
                    KeyCode::Esc | KeyCode::Char('r' | 'n') => return Ok(false),
                    _ => {}
                },
                Input::Click(Click::Left, pos) => match hits.at(pos).map(|(_, h)| h) {
                    Some(KEEP) => return Ok(true),
                    Some(REVERT) => return Ok(false),
                    _ => {}
                },
                Input::Closed => return Ok(false),
                _ => {}
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_match_the_connected_outputs() {
        let text = r#"
[[display.profiles]]
name = "laptop"
[display.profiles.outputs.eDP-1]
scale = 1.5

[[display.profiles]]
name = "docked"
[display.profiles.outputs.eDP-1]
off = true
[display.profiles.outputs.DP-1]
mode = "2560x1440@143.912"
position = [0, 0]
transform = "flipped-90"
"#;
        let config = Config::parse(text).unwrap();
        let set = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<BTreeSet<_>>();
        assert_eq!(matching(&config, &set(&["eDP-1"])).map(|p| p.name.as_str()), Some("laptop"));
        assert_eq!(matching(&config, &set(&["DP-1", "eDP-1"])).map(|p| p.name.as_str()), Some("docked"));
        assert!(matching(&config, &set(&["HDMI-A-1"])).is_none());
        let docked = &config.display.profiles[1].outputs["DP-1"];
        assert_eq!(docked.mode.as_deref(), Some("2560x1440@143.912"));
        // what toml writes back reads again
        let written = toml::to_string(docked).unwrap();
        assert_eq!(toml::from_str::<OutputSettings>(&written).unwrap(), *docked);
    }

    #[test]
    fn the_question_draws_at_any_size() {
        for (w, h) in [(0, 0), (1, 1), (5, 3), (40, 6), (80, 20)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            draw_ask(&Theme::default(), true, 12, &mut buf, area, &mut Hitboxes::new());
        }
    }
}
