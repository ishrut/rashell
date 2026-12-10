//! The launcher: a search field over the results of launcher providers.
//!
//! Providers are widgets (see `crate::widgets::kit::launcher`) listed in
//! `[launcher] providers`: `apps` for applications, `calc` for arithmetic,
//! and so on. Every keystroke is a query. A query starting with a
//! provider's prefix (`=` for calc) goes to that provider only, others go
//! to the providers that are `global`. Results arrive as providers answer
//! and are merged by score.
//!
//! The input line takes readline keys ([`edit`]). Enter or a click runs
//! the selected item, Tab (or a right click) opens its actions, Esc
//! closes. `layout` draws results as a `list`, a `grid` of icons, or a
//! small `spotlight`. Running `rashell launcher` while it is open closes it,
//! so it can be bound to one key: through the daemon when it runs,
//! otherwise with a pid file.
//!
//! The same window serves `rashell dmenu` with another [`Backend`].

pub mod edit;


pub mod providers;
use std::collections::{HashMap, HashSet};
use std::io::BufRead;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use image::DynamicImage;
use raclettui::event::KeyCode;
use raclettui::widgets::image::{FontSize, Image, Picker, Protocol, Resize};
use raclettui::{KeyboardInteractivity, Layer};
use crate::widgets::kit::image::ImageSource;
use crate::widgets::kit::launcher::{Item, fuzzy};
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Paragraph, Widget};

use crate::core::config::{self, Config, LauncherLayout, Theme};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};
use crate::widgets::{Host, Provider, Results};

fn pid_path() -> std::path::PathBuf {
    config::runtime_dir().join("rashell-launcher.pid")
}

/// Closes an already running launcher, returns whether there was one.
fn toggle_existing() -> bool {
    let Ok(pid) = std::fs::read_to_string(pid_path()).map(|p| p.trim().parse::<i32>().unwrap_or(0)) else {
        return false;
    };
    let is_launcher = std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|c| String::from_utf8_lossy(&c).contains("launcher"));
    if pid > 0 && pid != std::process::id() as i32 && is_launcher {
        unsafe { libc::kill(pid, libc::SIGTERM) };
        let _ = std::fs::remove_file(pid_path());
        return true;
    }
    false
}

struct PidFile;

impl Drop for PidFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(pid_path());
    }
}

/// `rashell launcher` without a daemon: toggles a launcher process.
pub fn standalone(config: &Config) -> Result<(), String> {
    if toggle_existing() {
        return Ok(());
    }
    let _ = std::fs::write(pid_path(), std::process::id().to_string());
    let _pid = PidFile;
    let (bus, host) = crate::widgets::preview::standalone_host(config);
    let result = run(config, &AtomicBool::new(false), &host);
    bus.stop();
    result
}

/// A result, with the provider it came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub provider: String,
    pub item: Item,
}

/// Where the launcher's items come from and where choices go.
pub trait Backend {
    /// The text changed.
    fn query(&mut self, text: &str);
    /// The items to show now, best first, and whether they changed since
    /// the last call.
    fn items(&mut self) -> (bool, &[Entry]);
    /// Runs an action of an item: `"default"` or one of its `actions`.
    fn choose(&mut self, entry: &Entry, action: &str);
    /// Enter with nothing to choose; returns whether that closes the launcher.
    fn accept_text(&mut self, _text: &str) -> bool {
        false
    }
}

/// The providers a query goes to, and the text each gets.
fn route<'a>(providers: &'a [Provider], text: &str) -> Vec<(&'a Provider, String)> {
    let prefixed = providers
        .iter()
        .filter_map(|p| Some((p, text.strip_prefix(p.prefix.as_deref().filter(|pre| !pre.is_empty())?)?)))
        // the longest prefix wins
        .max_by_key(|(p, _)| p.prefix.as_ref().map_or(0, String::len));
    match prefixed {
        Some((provider, rest)) => vec![(provider, rest.to_string())],
        None => providers.iter().filter(|p| p.global).map(|p| (p, text.to_string())).collect(),
    }
}

/// Results of the providers asked, best first.
fn merge(providers: &[String], results: &HashMap<String, Vec<Item>>) -> Vec<Entry> {
    let mut list: Vec<(usize, &str, &Item)> = providers
        .iter()
        .enumerate()
        .filter_map(|(order, name)| Some((order, results.get_key_value(name)?)))
        .flat_map(|(order, (name, items))| items.iter().map(move |item| (order, name.as_str(), item)))
        .collect();
    list.sort_by(|a, b| b.2.pinned.cmp(&a.2.pinned).then(b.2.score.cmp(&a.2.score)).then(a.0.cmp(&b.0)));
    list.into_iter().map(|(_, name, item)| Entry { provider: name.to_string(), item: item.clone() }).collect()
}

/// Items from the launcher providers of the widget host.
struct Providers<'a> {
    host: &'a Host,
    providers: Vec<Provider>,
    rx: Receiver<Results>,
    query_id: u64,
    /// The providers of the current query.
    asked: Vec<String>,
    /// The latest results of each provider, kept until new ones arrive.
    results: HashMap<String, Vec<Item>>,
    merged: Vec<Entry>,
    dirty: bool,
}

impl Backend for Providers<'_> {
    fn query(&mut self, text: &str) {
        self.query_id += 1;
        let routes = route(&self.providers, text);
        self.asked = routes.iter().map(|(p, _)| p.name.clone()).collect();
        for (provider, text) in routes {
            self.host.query(&provider.name, self.query_id, &text);
        }
        self.dirty = true;
    }

    fn items(&mut self) -> (bool, &[Entry]) {
        while let Ok((provider, id, items)) = self.rx.try_recv() {
            // answers to older queries are kept until the new ones arrive
            if id == self.query_id || !self.results.contains_key(&provider) {
                self.results.insert(provider, items);
                self.dirty = true;
            }
        }
        let changed = std::mem::take(&mut self.dirty);
        if changed {
            self.merged = merge(&self.asked, &self.results);
        }
        (changed, &self.merged)
    }

    fn choose(&mut self, entry: &Entry, action: &str) {
        self.host.choose(&entry.provider, &entry.item.id, action);
    }
}

/// Stops sending results to a closed launcher.
struct ResultsGuard<'a>(&'a Host);

impl Drop for ResultsGuard<'_> {
    fn drop(&mut self) {
        self.0.set_results(None);
    }
}

/// Shows the launcher until an item runs, it is dismissed or `close` is set.
pub fn run(config: &Config, close: &AtomicBool, host: &Host) -> Result<(), String> {
    let providers = host.providers(config);
    if providers.is_empty() {
        crate::core::log::warn!("no launcher providers, see `[launcher] providers`");
    }
    let (tx, rx) = mpsc::channel();
    host.set_results(Some(tx));
    let _guard = ResultsGuard(host);
    let mut backend = Providers { host, providers, rx, query_id: 0, asked: Vec::new(), results: HashMap::new(), merged: Vec::new(), dirty: true };
    show(config, close, &Options { title: "launch".into(), layout: config.launcher.layout, icons: config.launcher.icons }, &mut backend)
}

/// How the window looks.
pub struct Options {
    pub title: String,
    pub layout: LauncherLayout,
    pub icons: bool,
}

/// Application icons, decoded on a thread and scaled for their cells.
struct Icons {
    cell: (u32, u32),
    requests: Option<Sender<String>>,
    loaded: Receiver<(String, Option<DynamicImage>)>,
    requested: HashSet<String>,
    images: HashMap<String, DynamicImage>,
    protocols: HashMap<(String, u16, u16), Protocol>,
}

impl Icons {
    fn new(theme: String, cell: (u32, u32), enabled: bool) -> Self {
        let (requests, wanted) = mpsc::channel::<String>();
        let (done, loaded) = mpsc::channel();
        if enabled {
            let _ = std::thread::Builder::new().name("launcher-icons".into()).spawn(move || {
                for name in wanted {
                    let image = crate::images::load(&ImageSource::Icon(name.clone()), &theme).ok();
                    if done.send((name, image)).is_err() {
                        break;
                    }
                }
            });
        }
        Self { cell, requests: enabled.then_some(requests), loaded, requested: HashSet::new(), images: HashMap::new(), protocols: HashMap::new() }
    }

    /// Takes in decoded icons, returns whether there were any.
    fn poll(&mut self) -> bool {
        let mut any = false;
        while let Ok((name, image)) = self.loaded.try_recv() {
            if let Some(image) = image {
                self.images.insert(name, image);
                any = true;
            }
        }
        any
    }

    /// Draws icon `name` into `rect`, returns false while it isn't there.
    fn draw(&mut self, name: &str, rect: Rect, buf: &mut Buffer) -> bool {
        if rect.is_empty() {
            return false;
        }
        let Some(image) = self.images.get(name) else {
            if let Some(requests) = &self.requests
                && self.requested.insert(name.to_string())
            {
                let _ = requests.send(name.to_string());
            }
            return false;
        };
        let key = (name.to_string(), rect.width, rect.height);
        if !self.protocols.contains_key(&key) {
            let picker = Picker::from_fontsize(FontSize::from(self.cell));
            let Ok(protocol) = picker.new_protocol(image.clone(), Size::new(rect.width, rect.height), Resize::Scale(None)) else { return false };
            self.protocols.insert(key.clone(), protocol);
        }
        if let Some(protocol) = self.protocols.get(&key) {
            Image::new(protocol).allow_clipping(true).render(rect, buf);
        }
        true
    }
}

/// An item's icon: a glyph, or the name of an icon in the theme.
fn glyph(icon: &str) -> Option<&str> {
    (icon.chars().count() <= 2).then_some(icon)
}

/// What a click hits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Item(usize),
    Action(usize),
}

/// Width and height of a grid tile, in cells.
const TILE: (u16, u16) = (14, 4);

/// Columns of the grid in `width` cells.
fn grid_columns(width: u16) -> usize {
    (width / TILE.0).max(1) as usize
}

/// The actions of an item's menu: its default action first.
fn actions(item: &Item) -> Vec<(String, String)> {
    std::iter::once(("default".to_string(), "Open".to_string())).chain(item.actions.iter().map(|a| (a.id.clone(), a.label.clone()))).collect()
}

struct View<'a> {
    theme: &'a Theme,
    selected: usize,
    pointer: Option<(u16, u16)>,
    /// Scroll to keep the selection in view (keyboard), rather than keep the
    /// offset the wheel chose.
    follow: bool,
    /// The item under the pointer becomes the selection: the list scrolled
    /// under it.
    pick: bool,
}

/// What a list or grid showed: the selection (maybe picked by the pointer)
/// and the grid's columns.
struct Shown {
    selected: usize,
    columns: usize,
}

/// A scrollbar in a one-column `track`: the thumb shows which of `total`
/// rows (`visible` of them from `first`) are in view.
fn scrollbar(buf: &mut Buffer, track: Rect, first: usize, visible: usize, total: usize, theme: &Theme) {
    let height = track.height as usize;
    if height == 0 || track.width == 0 || total <= visible {
        return;
    }
    let thumb = (height * visible).div_ceil(total).clamp(1, height);
    let max_first = total - visible;
    let at = (first.min(max_first) * (height - thumb) + max_first / 2) / max_first;
    for row in 0..height {
        let (symbol, color) = if (at..at + thumb).contains(&row) { ("┃", theme.accent) } else { ("│", theme.border) };
        buf.set_string(track.x, track.y + row as u16, symbol, Style::new().fg(color));
    }
}

impl View<'_> {
    fn icon(&self, icons: &mut Icons, item: &Item, rect: Rect, buf: &mut Buffer) {
        let drawn = match item.icon.as_deref() {
            Some(icon) if glyph(icon).is_none() => icons.draw(icon, rect, buf),
            _ => false,
        };
        if !drawn {
            let text = item.icon.as_deref().and_then(glyph).map(String::from).unwrap_or_else(|| item.title.chars().next().unwrap_or(' ').to_uppercase().to_string());
            let x = rect.x + rect.width.saturating_sub(2) / 2;
            let y = rect.y + rect.height.saturating_sub(1) / 2;
            if rect.width > 0 && rect.height > 0 {
                buf.set_stringn(x, y, text, rect.width as usize, Style::new().fg(self.theme.accent));
            }
        }
    }

    fn list(&self, entries: &[Entry], offset: &mut usize, area: Rect, buf: &mut Buffer, icons: &mut Icons, hits: &mut Hitboxes<Hit>) -> Shown {
        let theme = self.theme;
        let rows = area.height as usize;
        let total = entries.len();
        // a column for the scrollbar when not everything fits
        let scrollable = total > rows && area.width > 2;
        let content = Rect { width: area.width - u16::from(scrollable), ..area };
        let first = if self.follow { ui::scroll_offset(offset, self.selected, rows) } else { *offset };
        *offset = first.min(total.saturating_sub(rows));
        let first = *offset;
        let mut selected = self.selected;
        if self.pick
            && let Some((x, y)) = self.pointer
            && content.contains((x, y).into())
            && first + usize::from(y - area.y) < total
        {
            selected = first + usize::from(y - area.y);
        }
        for (row, (i, entry)) in entries.iter().enumerate().skip(first).take(rows).enumerate() {
            let item = &entry.item;
            let rect = Rect::new(content.x, content.y + row as u16, content.width, 1);
            let is_selected = i == selected;
            if is_selected {
                buf.set_style(rect, Style::new().bg(theme.surface));
            }
            let marker = if is_selected { " ▌" } else { "  " };
            buf.set_stringn(rect.x, rect.y, marker, rect.width as usize, Style::new().fg(theme.accent));
            self.icon(icons, item, Rect::new(rect.x + 2, rect.y, 2, 1).intersection(content), buf);
            let title_style = Style::new().fg(if is_selected { theme.accent } else { theme.fg }).add_modifier(if is_selected { Modifier::BOLD } else { Modifier::empty() });
            let badge = item.badge.as_ref().map(|b| format!(" {b}")).unwrap_or_default();
            let pin = if item.pinned { " ★" } else { "" };
            let more = if item.actions.is_empty() { "" } else { " ›" };
            let title_w = item.title.chars().count() + badge.chars().count() + pin.chars().count();
            let detail_w = (rect.width as usize).saturating_sub(title_w + 10);
            let line = Line::from(vec![
                Span::styled(item.title.clone(), title_style),
                Span::styled(pin, Style::new().fg(theme.yellow)),
                Span::styled(badge, Style::new().fg(theme.blue)),
                Span::styled(format!("  {}", ui::ellipsize(&item.subtitle, detail_w)), Style::new().fg(theme.dim)),
            ]);
            let text_rect = Rect::new(rect.x + 5, rect.y, rect.width.saturating_sub(7), 1).intersection(content);
            line.render(text_rect, buf);
            if is_selected && rect.width > 2 {
                buf.set_string(rect.right() - 2, rect.y, more, Style::new().fg(theme.dim));
            }
            hits.push(rect, Hit::Item(i));
        }
        if scrollable {
            scrollbar(buf, Rect::new(area.right() - 1, area.y, 1, area.height), first, rows, total, theme);
        }
        Shown { selected, columns: 1 }
    }

    fn grid(&self, entries: &[Entry], offset: &mut usize, area: Rect, buf: &mut Buffer, icons: &mut Icons, hits: &mut Hitboxes<Hit>) -> Shown {
        let theme = self.theme;
        let total = entries.len();
        let rows = (area.height / TILE.1).max(1) as usize;
        // a column for the scrollbar when not every row of tiles fits
        let scrollable = total.div_ceil(grid_columns(area.width)) > rows && area.width > 2;
        let content = Rect { width: area.width - u16::from(scrollable), ..area };
        let columns = grid_columns(content.width);
        let total_rows = total.div_ceil(columns);
        let first_row = if self.follow { ui::scroll_offset(offset, self.selected / columns, rows) } else { *offset };
        *offset = first_row.min(total_rows.saturating_sub(rows));
        let first_row = *offset;
        let left = content.x + (content.width.saturating_sub(columns as u16 * TILE.0)) / 2;
        let mut selected = self.selected;
        if self.pick
            && let Some((x, y)) = self.pointer
            && content.contains((x, y).into())
            && x >= left
        {
            let (col, row) = (usize::from((x - left) / TILE.0), usize::from((y - content.y) / TILE.1));
            let i = (first_row + row) * columns + col;
            if col < columns && i < total {
                selected = i;
            }
        }
        for (i, entry) in entries.iter().enumerate().skip(first_row * columns).take(rows * columns) {
            let (col, row) = ((i % columns) as u16, (i / columns - first_row) as u16);
            let tile = Rect::new(left + col * TILE.0, content.y + row * TILE.1, TILE.0, TILE.1).intersection(content);
            if tile.is_empty() {
                continue;
            }
            let is_selected = i == selected;
            if is_selected {
                buf.set_style(Rect::new(tile.x + 1, tile.y, tile.width.saturating_sub(2), tile.height.saturating_sub(1)), Style::new().bg(theme.surface));
            }
            self.icon(icons, &entry.item, Rect::new(tile.x + (TILE.0 - 4) / 2, tile.y, 4, 2).intersection(tile), buf);
            let title = ui::ellipsize(&entry.item.title, TILE.0 as usize - 2);
            let x = tile.x + (TILE.0.saturating_sub(title.chars().count() as u16)) / 2;
            if tile.height > 2 {
                let style = if is_selected { Style::new().fg(theme.accent).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.fg) };
                buf.set_stringn(x, tile.y + 2, title, tile.right().saturating_sub(x) as usize, style);
            }
            hits.push(tile, Hit::Item(i));
        }
        if scrollable {
            scrollbar(buf, Rect::new(area.right() - 1, area.y, 1, area.height), first_row, rows, total_rows, theme);
        }
        Shown { selected, columns }
    }

    fn menu(&self, entry: &Entry, selected: usize, area: Rect, buf: &mut Buffer, hits: &mut Hitboxes<Hit>) {
        let theme = self.theme;
        if area.is_empty() {
            return;
        }
        let header = Line::from(vec![Span::styled(" ‹ ", Style::new().fg(theme.dim)), Span::styled(entry.item.title.clone(), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD))]);
        header.render(Rect::new(area.x, area.y, area.width, 1), buf);
        for (i, (_, label)) in actions(&entry.item).iter().enumerate() {
            let y = area.y + 2 + i as u16;
            if y >= area.bottom() {
                break;
            }
            let rect = Rect::new(area.x, y, area.width, 1);
            let hovered = self.pointer.is_some_and(|p| rect.contains(p.into()));
            let style = if i == selected { Style::new().fg(theme.accent).bg(theme.surface).add_modifier(Modifier::BOLD) } else { Style::new().fg(theme.fg) };
            if hovered || i == selected {
                buf.set_style(rect, Style::new().bg(theme.surface));
            }
            Line::from(vec![Span::styled(if i == selected { " ▌ " } else { "   " }, Style::new().fg(theme.accent)), Span::styled(label.clone(), style)]).render(rect, buf);
            hits.push(rect, Hit::Action(i));
        }
    }
}

/// Moves the selection with a key, `None` when it isn't a moving key.
fn navigate(layout: LauncherLayout, columns: usize, key: &raclettui::event::KeyEvent, selected: usize, len: usize) -> Option<usize> {
    let last = len.saturating_sub(1);
    let plain = !ui::ctrl(key) && !key.modifiers.contains(raclettui::event::KeyModifiers::ALT);
    let step = if layout == LauncherLayout::Grid { columns } else { 1 };
    Some(match key.code {
        KeyCode::Up => selected.saturating_sub(step),
        KeyCode::Down => (selected + step).min(last),
        KeyCode::Char('p') if ui::ctrl(key) => selected.saturating_sub(1),
        KeyCode::Char('n') if ui::ctrl(key) => (selected + 1).min(last),
        KeyCode::Left if layout == LauncherLayout::Grid && plain => selected.saturating_sub(1),
        KeyCode::Right if layout == LauncherLayout::Grid && plain => (selected + 1).min(last),
        KeyCode::PageUp => selected.saturating_sub(10 * step),
        KeyCode::PageDown => (selected + 10 * step).min(last),
        _ => return None,
    })
}

/// Shows the launcher window over `backend` until something is chosen,
/// it is dismissed, or `close` is set.
pub fn show(config: &Config, close: &AtomicBool, options: &Options, backend: &mut dyn Backend) -> Result<(), String> {
    let theme = config.theme;
    let layout = options.layout;
    let builder = ui::builder(config, "rashell-launcher", config.font_size)
        .set_layer(Layer::Overlay)
        .set_keyboard_interactivity(KeyboardInteractivity::Exclusive)
        .set_bg_alpha(config.launcher.bg_alpha);
    let cell = ui::cell_metrics(&builder);
    let (width, height) = match layout {
        // a search line and a few results
        LauncherLayout::Spotlight => (config.launcher.width, config.launcher.height.min(cell.1 * 12)),
        _ => (config.launcher.width, config.launcher.height),
    };
    let builder = builder.set_width(width).set_height(height);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;
    let mut icons = Icons::new(crate::images::theme_name(config), cell, options.icons);

    let mut line = edit::Line::default();
    let mut selected = 0usize;
    let mut offset = 0usize;
    // the view follows the selection (keys), or keeps the wheel's offset
    let mut follow = true;
    // the wheel scrolled: the item under the pointer becomes the selection
    let mut pick = false;
    // the item whose actions are shown, and the selected action
    let mut menu: Option<(Entry, usize)> = None;
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<Hit> = Hitboxes::new();
    let mut columns = 1usize;
    let mut redraw = true;
    backend.query("");

    while !close.load(Ordering::Relaxed) {
        let (changed, entries) = backend.items();
        let entries = entries.to_vec();
        redraw |= changed | icons.poll();
        selected = selected.min(entries.len().saturating_sub(1));

        if redraw {
            redraw = false;
            hits.clear();
            let text = line.text();
            term.draw(|f| {
                let area = f.area();
                let hint = match (&menu, layout) {
                    (Some(_), _) => " ↑↓ select · enter run · esc back ",
                    (None, LauncherLayout::Grid) => " arrows select · tab actions · enter run · esc ",
                    (None, _) => " ↑↓ select · tab actions · enter run · esc ",
                };
                let mut block = theme
                    .block()
                    .border_style(Style::new().fg(theme.accent))
                    .style(Style::new().bg(theme.bg).fg(theme.fg));
                if layout != LauncherLayout::Spotlight {
                    block = block
                        .title(Span::styled(format!(" {} ", options.title), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
                        .title_bottom(Line::from(Span::styled(hint, Style::new().fg(theme.dim))).centered());
                }
                let inner = block.inner(area);
                f.render_widget(block, area);
                let [input, _, list] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1)]).areas(inner);

                // the input line with its cursor
                let (before, after): (String, String) = (text.chars().take(line.cursor()).collect(), text.chars().skip(line.cursor()).collect());
                let prompt = Line::from(vec![
                    Span::styled(" › ", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
                    Span::styled(before, Style::new().fg(theme.fg)),
                    Span::styled("▏", Style::new().fg(theme.accent)),
                    Span::styled(after, Style::new().fg(theme.fg)),
                ]);
                f.render_widget(Paragraph::new(prompt), input);
                let count = Span::styled(format!("{} ", entries.len()), Style::new().fg(theme.dim));
                f.render_widget(Paragraph::new(count).right_aligned(), input);

                let view = View { theme: &theme, selected, pointer: pointer.pos.map(|p| (p.x, p.y)), follow, pick };
                columns = grid_columns(list.width);
                let buf = f.buffer_mut();
                let shown = match &menu {
                    Some((entry, action)) => {
                        view.menu(entry, *action, list, buf, &mut hits);
                        None
                    }
                    None if entries.is_empty() => {
                        let message = if text.is_empty() { "   type to search" } else { "   no match" };
                        Paragraph::new(message).style(Style::new().fg(theme.dim)).render(list, buf);
                        None
                    }
                    None if layout == LauncherLayout::Grid => Some(view.grid(&entries, &mut offset, list, buf, &mut icons, &mut hits)),
                    None => Some(view.list(&entries, &mut offset, list, buf, &mut icons, &mut hits)),
                };
                if let Some(shown) = shown {
                    (selected, columns) = (shown.selected, shown.columns);
                }
            })
            .map_err(|e| e.to_string())?;
            pick = false;
        }

        // (entry, action) to run
        let mut chosen: Option<(usize, String)> = None;
        // results arrive between key presses: keep the loop short
        for input in pointer.wait(&events, Duration::from_millis(33))? {
            redraw = true;
            match input {
                Input::Key(key) if key.is_press() => {
                    if let Some((entry, action)) = &mut menu {
                        let list = actions(&entry.item);
                        match key.code {
                            KeyCode::Esc | KeyCode::Tab | KeyCode::Left | KeyCode::BackTab => menu = None,
                            KeyCode::Enter => {
                                let id = list.get(*action).map(|(id, _)| id.clone()).unwrap_or_else(|| "default".into());
                                backend.choose(entry, &id);
                                return Ok(());
                            }
                            _ => {
                                if let Some(next) = navigate(LauncherLayout::List, 1, &key, *action, list.len()) {
                                    *action = next;
                                }
                            }
                        }
                        continue;
                    }
                    match key.code {
                        KeyCode::Esc => return Ok(()),
                        KeyCode::Enter if entries.is_empty() => {
                            if backend.accept_text(&line.text()) {
                                return Ok(());
                            }
                        }
                        KeyCode::Enter => chosen = Some((selected, "default".into())),
                        KeyCode::Tab => {
                            if let Some(entry) = entries.get(selected).filter(|e| !e.item.actions.is_empty()) {
                                menu = Some((entry.clone(), 0));
                            }
                        }
                        _ => {
                            if let Some(next) = navigate(layout, columns, &key, selected, entries.len()) {
                                selected = next;
                                follow = true;
                            } else if line.key(&key) == edit::Edited::Text {
                                backend.query(&line.text());
                                selected = 0;
                                offset = 0;
                                follow = true;
                            }
                        }
                    }
                }
                Input::Click(button, pos) => match (hits.at(pos).map(|(_, h)| h), &menu) {
                    (Some(Hit::Action(i)), Some((entry, _))) => {
                        let id = actions(&entry.item).get(i).map(|(id, _)| id.clone()).unwrap_or_else(|| "default".into());
                        backend.choose(entry, &id);
                        return Ok(());
                    }
                    (Some(Hit::Item(i)), _) if button == Click::Right => {
                        selected = i;
                        menu = entries.get(i).filter(|e| !e.item.actions.is_empty()).map(|e| (e.clone(), 0));
                    }
                    (Some(Hit::Item(i)), _) => chosen = Some((i, "default".into())),
                    _ => {}
                },
                Input::Hover(Some(pos)) => match (hits.at(pos).map(|(_, h)| h), &mut menu) {
                    (Some(Hit::Item(i)), None) => {
                        selected = i;
                        follow = false;
                    }
                    (Some(Hit::Action(i)), Some((_, action))) => *action = i,
                    _ => {}
                },
                // the wheel scrolls the view, the pointer keeps choosing
                Input::Scroll(steps, _) if menu.is_none() => {
                    let step = if layout == LauncherLayout::Grid { 1 } else { 3 };
                    offset = (offset as i64 + i64::from(steps) * step).max(0) as usize;
                    follow = false;
                    pick = true;
                }
                Input::Closed => return Ok(()),
                _ => {}
            }
        }
        if let Some((entry, action)) = chosen.and_then(|(i, action)| Some((entries.get(i)?, action))) {
            backend.choose(entry, &action);
            return Ok(());
        }
    }
    Ok(())
}

/// `rashell dmenu`: lines from stdin, the chosen one to stdout.
struct Dmenu {
    lines: Vec<String>,
    shown: Vec<Entry>,
    dirty: bool,
    chosen: Option<String>,
}

impl Dmenu {
    fn new(lines: Vec<String>) -> Self {
        Self { lines, shown: Vec::new(), dirty: true, chosen: None }
    }
}

impl Backend for Dmenu {
    fn query(&mut self, text: &str) {
        let mut matches: Vec<(i32, usize)> = self.lines.iter().enumerate().filter_map(|(i, line)| Some((fuzzy(text, line)?, i))).collect();
        // best first, input order among equals
        matches.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.shown = matches.into_iter().map(|(score, i)| Entry { provider: String::new(), item: Item::new(i.to_string(), self.lines[i].clone()).score(score) }).collect();
        self.dirty = true;
    }

    fn items(&mut self) -> (bool, &[Entry]) {
        (std::mem::take(&mut self.dirty), &self.shown)
    }

    fn choose(&mut self, entry: &Entry, _action: &str) {
        self.chosen = Some(entry.item.title.clone());
    }

    fn accept_text(&mut self, text: &str) -> bool {
        // like dmenu, Enter without a match returns what was typed
        if text.is_empty() {
            return false;
        }
        self.chosen = Some(text.to_string());
        true
    }
}

/// `rashell dmenu [-p prompt]`: returns the exit code.
pub fn dmenu(config: &Config, args: &[String]) -> Result<i32, String> {
    let mut title = "dmenu".to_string();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-p" | "--prompt" => title = args.next().cloned().ok_or("-p needs a prompt")?,
            // dmenu/fuzzel flags that make no difference here
            "-i" | "--dmenu" => {}
            other => return Err(format!("unknown dmenu option `{other}`")),
        }
    }
    let lines: Vec<String> = std::io::stdin().lock().lines().map_while(Result::ok).filter(|l| !l.is_empty()).collect();
    let mut backend = Dmenu::new(lines);
    // a list: no icons, the grid would make no sense for lines
    let layout = if config.launcher.layout == LauncherLayout::Spotlight { LauncherLayout::Spotlight } else { LauncherLayout::List };
    show(config, &AtomicBool::new(false), &Options { title, layout, icons: false }, &mut backend)?;
    match backend.chosen {
        Some(line) => {
            println!("{line}");
            Ok(0)
        }
        None => Ok(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use raclettui::event::{KeyEvent, KeyModifiers};

    fn provider(name: &str, prefix: Option<&str>, global: bool) -> Provider {
        Provider { name: name.into(), prefix: prefix.map(String::from), global }
    }

    #[test]
    fn queries_are_routed_by_prefix() {
        let providers = [provider("apps", None, true), provider("calc", Some("="), true), provider("emoji", Some(":"), false)];
        let names = |text: &str| route(&providers, text).into_iter().map(|(p, t)| format!("{}:{t}", p.name)).collect::<Vec<_>>();
        assert_eq!(names("fire"), ["apps:fire", "calc:fire"]);
        assert_eq!(names("=2+2"), ["calc:2+2"]);
        assert_eq!(names(":smile"), ["emoji:smile"]);
        assert_eq!(names(""), ["apps:", "calc:"]);
    }

    #[test]
    fn results_are_merged_by_score() {
        let mut results = HashMap::new();
        results.insert("apps".to_string(), vec![Item::new("a", "Alpha").score(10), Item::new("b", "Beta").score(50)]);
        let mut pinned = Item::new("p", "Pinned").score(0);
        pinned.pinned = true;
        results.insert("calc".to_string(), vec![Item::new("c", "4").score(30), pinned]);
        results.insert("stale".to_string(), vec![Item::new("s", "Old").score(99)]);
        let merged: Vec<_> = merge(&["apps".into(), "calc".into()], &results).into_iter().map(|e| e.item.title).collect();
        assert_eq!(merged, ["Pinned", "Beta", "4", "Alpha"]);
    }

    #[test]
    fn grid_navigation() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(navigate(LauncherLayout::Grid, 4, &key(KeyCode::Down), 1, 10), Some(5));
        assert_eq!(navigate(LauncherLayout::Grid, 4, &key(KeyCode::Down), 8, 10), Some(9));
        assert_eq!(navigate(LauncherLayout::Grid, 4, &key(KeyCode::Right), 1, 10), Some(2));
        // in a list, left and right edit the line
        assert_eq!(navigate(LauncherLayout::List, 1, &key(KeyCode::Right), 1, 10), None);
        assert_eq!(navigate(LauncherLayout::List, 1, &key(KeyCode::Down), 1, 10), Some(2));
        assert_eq!(grid_columns(30), 2);
        assert_eq!(grid_columns(0), 1);
    }

    #[test]
    fn dmenu_filters_and_keeps_order() {
        let mut dmenu = Dmenu::new(vec!["alpha".into(), "beta".into(), "alphabet".into()]);
        dmenu.query("");
        assert_eq!(dmenu.items().1.iter().map(|e| e.item.title.as_str()).collect::<Vec<_>>(), ["alpha", "beta", "alphabet"]);
        dmenu.query("bet");
        assert_eq!(dmenu.items().1[0].item.title, "beta");
        assert!(dmenu.accept_text("new"));
        assert_eq!(dmenu.chosen.as_deref(), Some("new"));
    }

    #[test]
    fn views_draw_at_any_size() {
        let theme = Theme::default();
        let mut item = Item::new("a", "Firefox Web Browser").subtitle("browse").icon("firefox");
        item.badge = Some("flatpak".into());
        item.actions.push(crate::widgets::kit::launcher::ItemAction { id: "new".into(), label: "New window".into() });
        let entries: Vec<Entry> = (0..30).map(|i| Entry { provider: "apps".into(), item: Item { id: i.to_string(), ..item.clone() } }).collect();
        let mut icons = Icons::new(String::new(), (8, 16), false);
        for (w, h) in [(0, 0), (1, 1), (3, 2), (20, 5), (80, 20)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            let mut hits = Hitboxes::new();
            for (follow, pick) in [(true, false), (false, true)] {
                let view = View { theme: &theme, selected: 7, pointer: Some((1, 1)), follow, pick };
                let mut offset = 25;
                view.list(&entries, &mut offset, area, &mut buf, &mut icons, &mut hits);
                view.grid(&entries, &mut offset, area, &mut buf, &mut icons, &mut hits);
                view.menu(&entries[0], 1, area, &mut buf, &mut hits);
            }
        }
    }

    #[test]
    fn the_wheel_scrolls_and_the_pointer_selects() {
        let theme = Theme::default();
        let entries: Vec<Entry> = (0..30).map(|i| Entry { provider: "apps".into(), item: Item::new(i.to_string(), format!("app {i}")) }).collect();
        let mut icons = Icons::new(String::new(), (8, 16), false);
        let area = Rect::new(0, 0, 40, 10);
        let draw = |view: &View, offset: &mut usize, icons: &mut Icons| {
            let mut buf = Buffer::empty(area);
            let shown = view.list(&entries, offset, area, &mut buf, icons, &mut Hitboxes::new());
            let highlighted: Vec<u16> = (0..area.height).filter(|y| buf[(1, *y)].symbol() == "▌").collect();
            let thumb: Vec<u16> = (0..area.height).filter(|y| buf[(39, *y)].symbol() == "┃").collect();
            (shown.selected, highlighted, thumb)
        };
        // scrolled by the wheel: the offset stays, the item under the
        // pointer (row 2) is the one selection
        let mut offset = 12;
        let view = View { theme: &theme, selected: 0, pointer: Some((5, 2)), follow: false, pick: true };
        let (selected, highlighted, thumb) = draw(&view, &mut offset, &mut icons);
        assert_eq!((offset, selected, highlighted), (12, 14, vec![2]));
        // the scrollbar's thumb: 10 of 30 rows, a third of the way down
        assert_eq!(thumb, vec![4, 5, 6, 7]);
        // past the end: clamped
        let mut offset = 99;
        draw(&View { pick: false, ..view }, &mut offset, &mut icons);
        assert_eq!(offset, 20);
        // keys: the view follows the selection
        let mut offset = 0;
        let (selected, highlighted, _) = draw(&View { theme: &theme, selected: 15, pointer: None, follow: true, pick: false }, &mut offset, &mut icons);
        assert_eq!((selected, offset, highlighted), (15, 6, vec![9]));
    }
}
