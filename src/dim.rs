//! Software dimming: a black, translucent, click-through overlay on every
//! output. The idle manager dims before locking, and dimming below the
//! hardware minimum (`rashell msg dim 0.3`, the brightness widget) uses the
//! same overlay. The darker of the two wins.

use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use raclettui::{Anchor, KeyboardInteractivity, Layer};
use ratatui::style::{Color, Style};

use crate::core::bus::Bus;
use crate::ui;

/// Who asks for dimming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Idle,
    User,
}

static SENDER: Mutex<Option<Sender<(Source, f32)>>> = Mutex::new(None);
/// The user's level, for `rashell msg dim` without a value.
static USER: Mutex<f32> = Mutex::new(0.0);

/// Sets how dark `source` wants the screens: 0 is off, 1 is black.
pub fn set(source: Source, level: f32) -> bool {
    let level = level.clamp(0.0, 0.95);
    if source == Source::User {
        *USER.lock().unwrap_or_else(|e| e.into_inner()) = level;
        // the brightness widget shows it
        if let Some(shared) = crate::services::global() {
            shared.touch();
        }
    }
    SENDER.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|tx| tx.send((source, level)).is_ok())
}

/// The user's dimming level.
pub fn user_level() -> f32 {
    *USER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts the dimmer thread.
pub fn start(bus: &Bus) {
    let (tx, rx) = mpsc::channel();
    *SENDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(tx);
    let bus = bus.clone();
    crate::services::spawn("dim", move || {
        let (mut idle, mut user) = (0.0f32, 0.0f32);
        // one overlay per output, at the level they were drawn with
        let mut overlays: Vec<(ui::Term, raclettui::event::EventReader)> = Vec::new();
        let mut shown = 0.0f32;
        let mut outputs_version = 0;
        while !bus.stopping() {
            match rx.recv_timeout(Duration::from_millis(500)) {
                Ok((Source::Idle, level)) => idle = level,
                Ok((Source::User, level)) => user = level,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            let level = idle.max(user);
            let outputs_changed = bus.outputs().version() != outputs_version;
            if level == shown && !outputs_changed {
                continue;
            }
            outputs_version = bus.outputs().version();
            overlays.clear();
            shown = level;
            if level <= 0.0 {
                continue;
            }
            let config = bus.config().get();
            let names: Vec<Option<String>> = {
                let outputs = bus.outputs().get();
                if outputs.is_empty() { vec![None] } else { outputs.iter().map(|o| o.name.clone()).collect() }
            };
            for name in names {
                let builder = ui::builder(&config, "rashell-dim", config.font_size)
                    .set_layer(Layer::Overlay)
                    .set_anchor(Anchor::Top)
                    .set_anchor(Anchor::Bottom)
                    .set_anchor(Anchor::Left)
                    .set_anchor(Anchor::Right)
                    .set_exclusive_zone(-1)
                    .set_keyboard_interactivity(KeyboardInteractivity::None)
                    .set_click_through(true)
                    .set_bg_alpha(level);
                let builder = match name {
                    Some(name) => builder.set_output(name),
                    None => builder,
                };
                match ui::open(builder) {
                    Ok((mut term, events)) => {
                        // black on purpose: dimming has no theme
                        let _ = term.draw(|f| {
                            let area = f.area();
                            f.buffer_mut().set_style(area, Style::new().bg(Color::Rgb(0, 0, 0)));
                        });
                        overlays.push((term, events));
                    }
                    Err(e) => crate::core::log::warn!("cannot dim: {e}"),
                }
            }
        }
    });
}
