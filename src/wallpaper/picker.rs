//! The wallpaper picker: an overlay with a tile per wallpaper, each tile
//! running the scene itself at its size (live previews), pictures drawn as
//! themselves, widget scripts as a name. Arrows or the pointer select,
//! Enter or a click applies (with the configured transition), Esc closes.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use raclettui::event::KeyCode;
use raclettui::{KeyboardInteractivity, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::Widget;

use super::{Ctx, Scene, Signals};
use crate::core::bus::Bus;
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

/// Width and height of a tile, its name included.
const TILE: (u16, u16) = (30, 11);

static OPEN: AtomicBool = AtomicBool::new(false);
static CLOSE: AtomicBool = AtomicBool::new(false);

/// A wallpaper of the picker.
struct Tile {
    name: String,
    scene: Option<Box<dyn Scene>>,
}

/// Draws the tiles into `area`, the selected one highlighted.
fn draw(tiles: &mut [Tile], selected: usize, offset: usize, cx: &Ctx, buf: &mut Buffer, area: Rect, hits: &mut Hitboxes<usize>) {
    let theme = cx.theme;
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    theme.block().border_style(Style::new().fg(theme.accent)).title(" wallpapers ").title_bottom(" arrows · enter apply · esc ").render(area, buf);
    let inner = Rect::new(area.x + 1, area.y + 1, area.width.saturating_sub(2), area.height.saturating_sub(2));
    if inner.is_empty() {
        return;
    }
    let columns = (inner.width / TILE.0).max(1) as usize;
    let rows = (inner.height / TILE.1).max(1) as usize;
    let left = inner.x + inner.width.saturating_sub(columns as u16 * TILE.0) / 2;
    for (i, tile) in tiles.iter_mut().enumerate().skip(offset * columns).take(rows * columns) {
        let (col, row) = (((i - offset * columns) % columns) as u16, ((i - offset * columns) / columns) as u16);
        let rect = Rect::new(left + col * TILE.0, inner.y + row * TILE.1, TILE.0, TILE.1).intersection(inner);
        if rect.width < 3 || rect.height < 3 {
            continue;
        }
        let frame = Rect::new(rect.x + 1, rect.y, rect.width - 2, rect.height - 1);
        let preview = Rect::new(frame.x + 1, frame.y + 1, frame.width.saturating_sub(2), frame.height.saturating_sub(2));
        let style = if i == selected { Style::new().fg(theme.accent) } else { Style::new().fg(theme.border) };
        match &mut tile.scene {
            Some(scene) if !preview.is_empty() => {
                // the scene draws into its own buffer, then into the tile
                let mut small = Buffer::empty(Rect::new(0, 0, preview.width, preview.height));
                small.set_style(small.area, Style::new().bg(theme.bg).fg(theme.fg));
                let small_area = small.area;
                super::render(scene.as_mut(), &mut small, small_area, cx);
                for y in 0..preview.height {
                    for x in 0..preview.width {
                        if let (Some(src), Some(dst)) = (small.cell((x, y)), buf.cell_mut((preview.x + x, preview.y + y))) {
                            *dst = src.clone();
                        }
                    }
                }
            }
            _ => {
                let text = ui::ellipsize(&tile.name, preview.width as usize);
                let x = preview.x + preview.width.saturating_sub(text.chars().count() as u16) / 2;
                buf.set_stringn(x, preview.y + preview.height / 2, text, preview.width as usize, Style::new().fg(theme.dim));
            }
        }
        theme.block().border_style(style).render(frame, buf);
        let label = ui::ellipsize(tile.name.rsplit('/').next().unwrap_or(&tile.name), rect.width as usize - 2);
        let label_style = if i == selected { Style::new().fg(theme.accent).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.fg) };
        let lx = rect.x + rect.width.saturating_sub(label.chars().count() as u16) / 2;
        buf.set_stringn(lx, rect.bottom() - 1, label, rect.width as usize, label_style);
        hits.push(rect, i);
    }
}

/// Opens the picker, or closes it when it is open.
pub fn toggle(bus: &Bus) {
    if OPEN.swap(true, Ordering::SeqCst) {
        CLOSE.store(true, Ordering::SeqCst);
        return;
    }
    CLOSE.store(false, Ordering::SeqCst);
    let bus = bus.clone();
    crate::services::spawn("wallpaper-picker", move || {
        if let Err(e) = run(&bus) {
            crate::core::log::warn!("wallpaper picker: {e}");
        }
        OPEN.store(false, Ordering::SeqCst);
    });
}

fn run(bus: &Bus) -> Result<(), String> {
    let config = bus.config().get();
    let builder = ui::builder(&config, "rashell-wallpaper-picker", config.font_size).set_layer(Layer::Overlay).set_keyboard_interactivity(KeyboardInteractivity::Exclusive);
    let (cw, ch) = ui::cell_metrics(&builder);
    let builder = builder.set_width(TILE.0 as u32 * 4 * cw + 4 * cw).set_height(TILE.1 as u32 * 3 * ch + 2 * ch);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;
    let current = super::selected(&config);
    let mut names = super::all_names();
    if !names.contains(&current) {
        names.push(current.clone());
    }
    let mut tiles: Vec<Tile> = names.iter().map(|name| Tile { name: name.clone(), scene: if name.starts_with(super::script::PREFIX) { None } else { super::make(name) } }).collect();
    let mut selected = names.iter().position(|n| *n == current).unwrap_or(0);
    let mut offset = 0usize;
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<usize> = Hitboxes::new();
    let start = Instant::now();
    let signals = Signals { hour: super::signals::hour(), daylight: super::signals::daylight(crate::location::current().map(|p| (p.latitude, p.longitude))), ..Signals::default() };
    let params = toml::Table::new();
    let mut columns = 1usize;
    while !CLOSE.load(Ordering::SeqCst) && !bus.stopping() {
        hits.clear();
        let theme = config.theme;
        let mut cx = Ctx::simple(start.elapsed().as_secs_f32(), &theme, &signals, &params);
        cx.cell = term.backend().cell_size();
        term.draw(|f| {
            let area = f.area();
            columns = (area.width.saturating_sub(2) / TILE.0).max(1) as usize;
            let rows = (area.height.saturating_sub(2) / TILE.1).max(1) as usize;
            // keep the selection's row in view
            let row = selected / columns;
            offset = offset.min(row).max((row + 1).saturating_sub(rows));
            draw(&mut tiles, selected, offset, &cx, f.buffer_mut(), area, &mut hits);
        })
        .map_err(|e| e.to_string())?;
        let mut apply = None;
        for input in pointer.wait(&events, Duration::from_millis(66))? {
            let last = tiles.len().saturating_sub(1);
            match input {
                Input::Key(key) if key.is_press() => match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(()),
                    KeyCode::Enter => apply = Some(selected),
                    KeyCode::Left | KeyCode::Char('h') => selected = selected.saturating_sub(1),
                    KeyCode::Right | KeyCode::Char('l') => selected = (selected + 1).min(last),
                    KeyCode::Up | KeyCode::Char('k') => selected = selected.saturating_sub(columns),
                    KeyCode::Down | KeyCode::Char('j') => selected = (selected + columns).min(last),
                    _ => {}
                },
                Input::Hover(Some(pos)) => {
                    if let Some((_, i)) = hits.at(pos) {
                        selected = i;
                    }
                }
                Input::Click(Click::Left, pos) => apply = hits.at(pos).map(|(_, i)| i),
                Input::Scroll(steps, _) => selected = (selected as i32 + steps * columns as i32).clamp(0, last as i32) as usize,
                Input::Closed => return Ok(()),
                _ => {}
            }
        }
        if let Some(i) = apply
            && let Some(tile) = tiles.get(i)
        {
            match super::select(&config, "set", Some(&tile.name)) {
                Ok(_) => bus.wallpaper_changed(),
                Err(e) => crate::core::log::warn!("{e}"),
            }
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::Theme;

    #[test]
    fn draws_at_any_size() {
        let theme = Theme::default();
        let (signals, params) = (Signals::default(), toml::Table::new());
        let cx = Ctx::simple(1.0, &theme, &signals, &params);
        let mut tiles: Vec<Tile> = ["matrix", "fire", "widget:big-clock", "logo"].iter().map(|n| Tile { name: n.to_string(), scene: super::super::make(n) }).collect();
        for (w, h) in [(0, 0), (1, 1), (5, 4), (40, 12), (124, 35)] {
            let area = Rect::new(0, 0, w, h);
            draw(&mut tiles, 1, 0, &cx, &mut Buffer::empty(area), area, &mut Hitboxes::new());
        }
    }
}
