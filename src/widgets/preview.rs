//! `rashell widget run <name>`: a window showing one widget, to work on it
//! (its popup opens from a click, as on the bar). Shell actions go to the
//! running daemon if there is one.

use std::time::Duration;

use raclettui::{KeyboardInteractivity, Layer};
use raclettui::event::KeyCode;
use crate::widgets::kit::SurfaceKind;
use crate::widgets::kit::messages::{Button, Input as WidgetInput};
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget};

use super::{Host, Status};
use crate::core::bus::{Bus, Command};
use crate::core::config::Config;
use crate::services::Services;
use crate::ui::{self, Click, Input, Pointer};

/// Width of the preview in cells.
const COLUMNS: u16 = 80;

/// A widget host outside the daemon. Its shell commands go to the daemon
/// when one runs.
pub fn standalone_host(config: &Config) -> (Bus, Host) {
    let (bus, commands) = Bus::new(config.clone());
    if let Ok(list) = crate::core::outputs::current() {
        bus.outputs().set(list);
    }
    std::thread::spawn(move || {
        for command in commands {
            let args: Vec<String> = match command {
                Command::Launcher(_) => vec!["launcher".into(), "toggle".into()],
                Command::Lock | Command::IdleLock => vec!["lock".into()],
                Command::Quit => return,
            };
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            if crate::core::ipc::forward(&args).is_none() {
                crate::core::log::info!("{} (no daemon running, ignored)", args.join(" "));
            }
        }
    });
    let host = Host::new(bus.clone(), Services::start(&bus));
    (bus, host)
}

/// `rashell popup <widget>` without a daemon: shows the widget's popup and
/// returns when it closes.
pub fn popup(name: &str) -> Result<(), String> {
    let config = Config::load();
    let (bus, host) = standalone_host(&config);
    // the services fill in their state
    std::thread::sleep(Duration::from_millis(300));
    host.activate(name, None)?;
    let started = std::time::Instant::now();
    while !host.popup_open() {
        if started.elapsed() > Duration::from_secs(120) {
            bus.stop();
            return Err(format!("`{name}` didn't open a popup"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    while host.popup_open() {
        std::thread::sleep(Duration::from_millis(50));
    }
    bus.stop();
    Ok(())
}

/// Shows widget `arg` (a name or an instance) until Esc.
pub fn run(arg: &str) -> Result<(), String> {
    let config = Config::load();
    let name = super::resolve(arg, &config).ok_or_else(|| format!("no widget named `{arg}`, see `rashell widget list`"))?.name;
    let (bus, host) = standalone_host(&config);
    let handle = host.open(&name, SurfaceKind::bar(None), (COLUMNS - 2, 1));

    let builder = ui::builder(&config, "rashell-widget-preview", config.bar.font_size.unwrap_or(config.font_size))
        .set_layer(Layer::Top)
        .set_keyboard_interactivity(KeyboardInteractivity::OnDemand)
        .set_bg_alpha(0.95);
    let (cell_w, cell_h) = ui::cell_metrics(&builder);
    let builder = builder.set_width(cell_w * u32::from(COLUMNS)).set_height(cell_h * 5);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;
    let mut pointer = Pointer::default();
    let theme = &config.theme;
    let slot = Rect::new(1, 2, COLUMNS - 2, 1);

    loop {
        handle.set_cell_size(term.backend().cell_size());
        let status = handle.status();
        let last_log = host.log(&name).ok().and_then(|lines| lines.last().cloned()).unwrap_or_default();
        term.draw(|f| {
            let area = f.area();
            let buf = f.buffer_mut();
            buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
            let state = match &status {
                Status::Running => "running".to_string(),
                Status::Starting => "starting".to_string(),
                Status::NotResponding => "not responding".to_string(),
                Status::Failed(e) => format!("failed: {}", e.lines().next().unwrap_or_default()),
            };
            theme
                .block()
                .border_style(Style::new().fg(theme.border))
                .title(format!(" {name}: {state} "))
                .title_bottom(Line::from(" Esc to close ").right_aligned())
                .render(area, buf);
            let slot = slot.intersection(area);
            if matches!(status, Status::Running | Status::NotResponding) {
                handle.frame(|frame| {
                    for x in 0..frame.area.width.min(slot.width) {
                        if let (Some(src), Some(dst)) = (frame.cell((x, 0)), buf.cell_mut((slot.x + x, slot.y))) {
                            crate::widgets::blit(dst, src);
                        }
                    }
                });
            }
            let log = Rect::new(1, 3, area.width.saturating_sub(2), 1).intersection(area);
            Paragraph::new(last_log.as_str()).style(Style::new().fg(theme.dim)).render(log, buf);
        })
        .map_err(|e| e.to_string())?;

        let local = |p: Position| slot.contains(p).then(|| (p.x - slot.x, p.y - slot.y));
        for input in pointer.wait(&events, Duration::from_millis(33))? {
            match input {
                Input::Key(key) if matches!(key.code, KeyCode::Esc | KeyCode::Char('q')) => {
                    bus.stop();
                    return Ok(());
                }
                Input::Click(click, pos) => {
                    if let Some((x, y)) = local(pos) {
                        let button = match click {
                            Click::Left => Button::Left,
                            Click::Right => Button::Right,
                            Click::Middle => Button::Middle,
                        };
                        handle.input(WidgetInput::Click { x, y, button });
                    }
                }
                Input::Scroll(steps, pos) => {
                    if let Some((x, y)) = local(pos) {
                        handle.input(WidgetInput::Scroll { x, y, steps });
                    }
                }
                Input::Hover(pos) => handle.input(WidgetInput::Hover(pos.and_then(local))),
                Input::Closed => {
                    bus.stop();
                    return Ok(());
                }
                _ => {}
            }
        }
    }
}
