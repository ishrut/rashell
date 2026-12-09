//! The launcher: a search field over the results of launcher providers.
//!
//! Providers are widgets (see `rashell_widget::launcher`) listed in
//! `[launcher] providers`: `apps` for applications, `calc` for arithmetic,
//! and so on. Every keystroke is a query. A query starting with a
//! provider's prefix (`=` for calc) goes to that provider only, others go
//! to the providers that are `global`. Results arrive as providers answer
//! and are merged by score.
//!
//! Enter or a click runs the selected item, Esc closes. Running `rashell
//! launcher` while it is open closes it, so it can be bound to one key:
//! through the daemon when it runs, otherwise with a pid file.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use raclettui::event::KeyCode;
use raclettui::{KeyboardInteractivity, Layer};
use rashell_widget::launcher::Item;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::config::{self, Config};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};
use crate::widgets::{Host, Provider};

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
fn merge<'a>(providers: &[&str], results: &'a HashMap<String, Vec<Item>>) -> Vec<(&'a str, &'a Item)> {
    let mut list: Vec<(usize, &str, &Item)> = providers
        .iter()
        .enumerate()
        .filter_map(|(order, name)| Some((order, results.get_key_value(*name)?)))
        .flat_map(|(order, (name, items))| items.iter().map(move |item| (order, name.as_str(), item)))
        .collect();
    list.sort_by(|a, b| b.2.pinned.cmp(&a.2.pinned).then(b.2.score.cmp(&a.2.score)).then(a.0.cmp(&b.0)));
    list.into_iter().map(|(_, name, item)| (name, item)).collect()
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
    let theme = config.theme;
    let builder = ui::builder(config, "rashell-launcher", config.font_size)
        .set_layer(Layer::Overlay)
        .set_keyboard_interactivity(KeyboardInteractivity::Exclusive)
        .set_width(config.launcher.width)
        .set_height(config.launcher.height)
        .set_bg_alpha(config.launcher.bg_alpha);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

    let providers = host.providers(config);
    if providers.is_empty() {
        crate::log::warn!("no launcher providers, see `[launcher] providers`");
    }
    let (tx, rx) = mpsc::channel();
    host.set_results(Some(tx));
    let _guard = ResultsGuard(host);

    let mut query = String::new();
    let mut query_id = 0u64;
    // the providers of the current query
    let mut asked: Vec<String> = Vec::new();
    // the latest results of each provider, kept until new ones arrive
    let mut results: HashMap<String, Vec<Item>> = HashMap::new();
    let mut selected = 0usize;
    let mut offset = 0usize;
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<usize> = Hitboxes::new();
    let mut changed = true;

    while !close.load(Ordering::Relaxed) {
        if changed {
            changed = false;
            query_id += 1;
            let routes = route(&providers, &query);
            asked = routes.iter().map(|(p, _)| p.name.clone()).collect();
            for (provider, text) in routes {
                host.query(&provider.name, query_id, &text);
            }
        }
        while let Ok((provider, id, items)) = rx.try_recv() {
            // answers to older queries are kept until the new ones arrive
            if id == query_id || !results.contains_key(&provider) {
                results.insert(provider, items);
            }
        }
        let asked_refs: Vec<&str> = asked.iter().map(String::as_str).collect();
        let matches = merge(&asked_refs, &results);
        selected = selected.min(matches.len().saturating_sub(1));

        hits.clear();
        term.draw(|f| {
            let area = f.area();
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme.accent))
                .title(Span::styled(" launch ", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
                .title_bottom(Line::from(Span::styled(" ↑↓ select · enter run · esc ", Style::new().fg(theme.dim))).centered())
                .style(Style::new().bg(theme.bg).fg(theme.fg));
            let inner = block.inner(area);
            f.render_widget(block, area);
            let [input, _, list] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1)]).areas(inner);

            let prompt = Line::from(vec![
                Span::styled(" › ", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
                Span::styled(query.clone(), Style::new().fg(theme.fg)),
                Span::styled("▏", Style::new().fg(theme.accent)),
            ]);
            f.render_widget(Paragraph::new(prompt), input);
            let count = Span::styled(format!("{} ", matches.len()), Style::new().fg(theme.dim));
            f.render_widget(Paragraph::new(count).right_aligned(), input);

            let rows = list.height as usize;
            let first = ui::scroll_offset(&mut offset, selected, rows);
            for (row, (i, (_, item))) in matches.iter().enumerate().skip(first).take(rows).enumerate() {
                let rect = Rect::new(list.x, list.y + row as u16, list.width, 1);
                let is_selected = i == selected;
                let hovered = pointer.pos.is_some_and(|p| rect.contains(p));
                let icon = item.icon.as_deref().filter(|i| i.chars().count() <= 2).unwrap_or(" ");
                let title_w = item.title.chars().count();
                let badge = item.badge.as_ref().map(|b| format!(" [{b}]")).unwrap_or_default();
                let detail_w = (list.width as usize).saturating_sub(title_w + badge.len() + 8);
                let title_style = Style::new()
                    .fg(if is_selected { theme.accent } else { theme.fg })
                    .add_modifier(if is_selected { Modifier::BOLD } else { Modifier::empty() });
                let line = Line::from(vec![
                    Span::styled(if is_selected { " ▌" } else { "  " }, Style::new().fg(theme.accent)),
                    Span::styled(format!("{icon} "), Style::new().fg(theme.accent)),
                    Span::styled(item.title.clone(), title_style),
                    Span::styled(badge, Style::new().fg(theme.blue)),
                    Span::styled(format!("  {}", ui::ellipsize(&item.subtitle, detail_w)), Style::new().fg(theme.dim)),
                ]);
                let style = if is_selected || hovered { Style::new().bg(theme.surface) } else { Style::new() };
                f.render_widget(Paragraph::new(line).style(style), rect);
                hits.push(rect, i);
            }
            if matches.is_empty() {
                f.render_widget(Paragraph::new("   no match").style(Style::new().fg(theme.dim)), list);
            }
        })
        .map_err(|e| e.to_string())?;

        let mut chosen: Option<usize> = None;
        // results arrive between key presses: keep the loop short
        for input in pointer.wait(&events, Duration::from_millis(33))? {
            let last = matches.len().saturating_sub(1);
            match input {
                Input::Key(key) if key.is_press() => match &key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Enter => chosen = Some(selected),
                    KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Tab => selected = (selected + 1).min(last),
                    KeyCode::PageUp => selected = selected.saturating_sub(10),
                    KeyCode::PageDown => selected = (selected + 10).min(last),
                    KeyCode::Char('p') if ui::ctrl(&key) => selected = selected.saturating_sub(1),
                    KeyCode::Char('n') if ui::ctrl(&key) => selected = (selected + 1).min(last),
                    KeyCode::Char('u') if ui::ctrl(&key) => {
                        query.clear();
                        changed = true;
                    }
                    KeyCode::Backspace => {
                        query.pop();
                        changed = true;
                    }
                    KeyCode::Char(c) if !ui::ctrl(&key) => {
                        query.push(*c);
                        selected = 0;
                        changed = true;
                    }
                    _ => {}
                },
                Input::Click(Click::Left, pos) => chosen = hits.at(pos).map(|(_, i)| i),
                Input::Hover(Some(pos)) => {
                    if let Some((_, i)) = hits.at(pos) {
                        selected = i;
                    }
                }
                Input::Scroll(steps, _) => selected = (selected as i32 + steps).clamp(0, last as i32) as usize,
                Input::Closed => return Ok(()),
                _ => {}
            }
        }
        if let Some((provider, item)) = chosen.and_then(|i| matches.get(i)) {
            host.choose(provider, &item.id, "default");
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let merged: Vec<_> = merge(&["apps", "calc"], &results).into_iter().map(|(_, i)| i.title.as_str()).collect();
        assert_eq!(merged, ["Pinned", "Beta", "4", "Alpha"]);
    }
}
