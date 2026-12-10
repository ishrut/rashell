//! Desktop widgets: panels below the windows, from `[[desktop]]` entries.
//!
//! One instance per output (`desktop@<output>`) shows the entries of that
//! output, each a layer surface hosting a widget's `Desktop` surface. They
//! get pointer input but never the keyboard.

use std::time::Duration;

use raclettui::event::EventReader;
use raclettui::{Anchor, KeyboardInteractivity, Layer};
use crate::widgets::kit::SurfaceKind;
use crate::widgets::kit::messages::Input as WidgetInput;
use ratatui::layout::Position;
use ratatui::style::Style;

use crate::core::config::{Config, DesktopConfig};
use crate::core::daemon::Instance;
use crate::popup::widget_button;
use crate::ui::{self, Input, Pointer, Term};
use crate::widgets::{Host, Status, SurfaceHandle};

/// The entries shown on `output`.
pub fn entries<'a>(config: &'a Config, output: Option<&str>) -> Vec<(usize, &'a DesktopConfig)> {
    config
        .desktop
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.widget.is_empty() && (e.output.is_none() || e.output.as_deref() == output))
        .collect()
}

/// The layer surface anchors of an `anchor` name.
fn anchors(name: &str) -> Vec<Anchor> {
    let (vertical, horizontal) = match name.split_once('-') {
        Some((v, h)) => (v, h),
        None => match name {
            "left" | "right" => ("", name),
            "top" | "bottom" => (name, ""),
            _ => ("", ""),
        },
    };
    let mut list = Vec::new();
    match vertical {
        "top" => list.push(Anchor::Top),
        "bottom" => list.push(Anchor::Bottom),
        _ => {}
    }
    match horizontal {
        "left" => list.push(Anchor::Left),
        "right" => list.push(Anchor::Right),
        _ => {}
    }
    list
}

struct Panel {
    term: Term,
    events: EventReader,
    pointer: Pointer,
    handle: SurfaceHandle,
}

/// Shows the desktop widgets of the instance's output until its lifetime is over.
pub fn run(instance: &Instance, host: Host) -> Result<(), String> {
    let config = &*instance.config;
    let mut panels = Vec::new();
    for (index, entry) in entries(config, instance.output.as_deref()) {
        if !host.exists(&entry.widget, config) {
            crate::core::log::warn!("desktop: no widget named `{}`", entry.widget);
            continue;
        }
        let builder = instance
            .builder("rashell-desktop", entry.font_size.unwrap_or(config.font_size))
            .set_layer(if entry.layer == "background" { Layer::Background } else { Layer::Bottom })
            .set_keyboard_interactivity(KeyboardInteractivity::None)
            .set_bg_alpha(entry.bg_alpha);
        let (cell_w, cell_h) = ui::cell_metrics(&builder);
        let [cols, rows] = entry.size;
        let mut builder = builder.set_width(u32::from(cols.max(1)) * cell_w).set_height(u32::from(rows.max(1)) * cell_h);
        for anchor in anchors(&entry.anchor) {
            builder = builder.set_anchor(anchor);
        }
        let [x, y] = entry.margin;
        builder = builder.set_margin(y, x, y, x);
        let (term, events) = ui::open(builder).map_err(|e| e.to_string())?;
        let kind = SurfaceKind::Desktop { output: instance.output.clone(), name: format!("{}#{index}", entry.widget) };
        let handle = host.open(&entry.widget, kind, (cols, rows));
        panels.push(Panel { term, events, pointer: Pointer::default(), handle });
    }
    if panels.is_empty() {
        // nothing for this output: wait for a configuration change
        while !instance.life.over() {
            std::thread::sleep(Duration::from_millis(250));
        }
        return Ok(());
    }

    let theme = config.theme;
    // the panels share the frame time
    let wait = Duration::from_millis(33 / panels.len().max(1) as u64);
    while !instance.life.over() {
        for panel in &mut panels {
            let handle = &panel.handle;
            handle.set_cell_size(panel.term.backend().cell_size());
            panel
                .term
                .draw(|f| {
                    let area = f.area();
                    let buf = f.buffer_mut();
                    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                    if handle.status() != Status::Running {
                        return;
                    }
                    handle.frame(|frame| {
                        for y in 0..frame.area.height.min(area.height) {
                            for x in 0..frame.area.width.min(area.width) {
                                if let (Some(src), Some(dst)) = (frame.cell((x, y)), buf.cell_mut((x, y))) {
                                    crate::widgets::blit(dst, src);
                                }
                            }
                        }
                    });
                })
                .map_err(|e| e.to_string())?;
            for input in panel.pointer.wait(&panel.events, wait)? {
                let local = |p: Position| (p.x, p.y);
                match input {
                    Input::Click(click, pos) => {
                        let (x, y) = local(pos);
                        handle.input(WidgetInput::Click { x, y, button: widget_button(click) });
                    }
                    Input::Scroll(steps, pos) => {
                        let (x, y) = local(pos);
                        handle.input(WidgetInput::Scroll { x, y, steps });
                    }
                    Input::Hover(pos) => handle.input(WidgetInput::Hover(pos.map(local))),
                    Input::Closed => return Err("the compositor closed a desktop widget".into()),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_names() {
        assert_eq!(anchors("top-right"), [Anchor::Top, Anchor::Right]);
        assert_eq!(anchors("bottom"), [Anchor::Bottom]);
        assert_eq!(anchors("left"), [Anchor::Left]);
        assert!(anchors("center").is_empty());
    }

    #[test]
    fn entries_by_output() {
        let config = Config::parse(
            r#"
            [[desktop]]
            widget = "sysmon"
            [[desktop]]
            widget = "clock"
            output = "DP-1"
            size = [20, 3]
            "#,
        )
        .unwrap();
        assert_eq!(entries(&config, Some("DP-1")).len(), 2);
        assert_eq!(entries(&config, Some("HDMI-A-1")).len(), 1);
        assert_eq!(config.desktop[1].size, [20, 3]);
        assert_eq!(config.desktop[0].anchor, "top-right");
        assert!(Config::parse("[[desktop]]\nwidget = \"x\"\nsizes = [1, 2]\n").is_err());
    }
}
