//! Application launcher listing the desktop entries of `$XDG_DATA_DIRS`.
//!
//! Type to fuzzy filter, Enter launches, Esc closes. A query starting with
//! `$` runs it as a shell command. Running `rashell launcher` while the
//! launcher is open closes it, so it can be bound to a single key: through
//! the daemon when it runs, otherwise with a pid file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use raclettui::event::KeyCode;
use raclettui::{KeyboardInteractivity, Layer};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};

use crate::config::{self, Config};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

#[derive(Debug, Clone)]
struct App {
    id: String,
    name: String,
    generic: String,
    comment: String,
    keywords: String,
    exec: String,
    terminal: bool,
}

/// Parses the `[Desktop Entry]` group of a desktop file.
fn parse_desktop(path: &Path) -> Option<App> {
    let text = std::fs::read_to_string(path).ok()?;
    let mut fields: HashMap<&str, &str> = HashMap::new();
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_entry || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            // localized keys like Name[fr] are skipped
            fields.entry(key.trim()).or_insert(value.trim());
        }
    }
    let is_true = |key: &str| fields.get(key).is_some_and(|v| *v == "true");
    if fields.get("Type") != Some(&"Application") || is_true("NoDisplay") || is_true("Hidden") {
        return None;
    }
    if let Some(desktops) = fields.get("OnlyShowIn")
        && !desktops.split(';').any(|d| d.eq_ignore_ascii_case("niri")) {
            return None;
        }
    Some(App {
        id: path.file_name()?.to_string_lossy().into_owned(),
        name: fields.get("Name")?.to_string(),
        generic: fields.get("GenericName").unwrap_or(&"").to_string(),
        comment: fields.get("Comment").unwrap_or(&"").to_string(),
        keywords: fields.get("Keywords").unwrap_or(&"").replace(';', " "),
        exec: fields.get("Exec")?.to_string(),
        terminal: is_true("Terminal"),
    })
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::home().join(".local/share"));
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    std::iter::once(home).chain(system.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

/// All applications, the first directory providing an id wins.
fn applications() -> Vec<App> {
    let mut apps: HashMap<String, Option<App>> = HashMap::new();
    for dir in data_dirs() {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        // nested directories, e.g. applications/kde4/
        let nested: Vec<PathBuf> = paths
            .iter()
            .filter(|p| p.is_dir())
            .flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()))
            .collect();
        paths.extend(nested);
        for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "desktop")) {
            let id = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if apps.contains_key(&id) {
                continue;
            }
            // a hidden entry in a higher priority directory masks the others
            apps.insert(id, parse_desktop(path));
        }
    }
    apps.into_values().flatten().collect()
}

/// Removes the field codes from an `Exec` value.
fn clean_exec(exec: &str) -> String {
    let mut out = String::new();
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            if let Some('%') = chars.next() { out.push('%') }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Scores how well `query` matches `text` as a subsequence, higher is better.
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut ti = 0;
    let mut last: Option<usize> = None;
    for q in query.to_lowercase().chars() {
        let found = (ti..text.len()).find(|&i| text[i] == q)?;
        score += 10;
        if found == 0 {
            score += 25;
        } else if !text[found - 1].is_alphanumeric() {
            score += 15;
        }
        match last {
            Some(l) if l + 1 == found => score += 20,
            Some(l) => score -= (found - l - 1).min(10) as i32,
            None => score -= found.min(15) as i32,
        }
        last = Some(found);
        ti = found + 1;
    }
    Some(score)
}

fn history_path() -> PathBuf {
    config::state_dir().join("launcher.json")
}

fn load_history() -> HashMap<String, u32> {
    std::fs::read_to_string(history_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn pid_path() -> PathBuf {
    config::runtime_dir().join("rashell-launcher.pid")
}

/// Closes an already running launcher, returns whether there was one.
fn toggle_existing() -> bool {
    let Ok(pid) = std::fs::read_to_string(pid_path()).map(|p| p.trim().parse::<i32>().unwrap_or(0)) else {
        return false;
    };
    let is_launcher = std::fs::read(format!("/proc/{pid}/cmdline"))
        .is_ok_and(|c| String::from_utf8_lossy(&c).contains("launcher"));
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

#[derive(Clone)]
enum Action {
    Select(usize),
}

/// `rashell launcher` without a daemon: toggles a launcher process.
pub fn standalone(config: &Config) -> Result<(), String> {
    if toggle_existing() {
        return Ok(());
    }
    let _ = std::fs::write(pid_path(), std::process::id().to_string());
    let _pid = PidFile;
    run(config, &AtomicBool::new(false))
}

/// Shows the launcher until an app is launched, it is dismissed or `close` is set.
pub fn run(config: &Config, close: &AtomicBool) -> Result<(), String> {
    let theme = config.theme;
    let builder = ui::builder(config, "rashell-launcher", config.font_size)
        .set_layer(Layer::Overlay)
        .set_keyboard_interactivity(KeyboardInteractivity::Exclusive)
        .set_width(config.launcher.width)
        .set_height(config.launcher.height)
        .set_bg_alpha(config.launcher.bg_alpha);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;

    let apps = applications();
    let mut history = load_history();
    let mut query = String::new();
    let mut selected = 0usize;
    let mut offset = 0usize;
    let mut pointer = Pointer::default();
    let mut hits: Hitboxes<Action> = Hitboxes::new();
    let mut matches: Vec<&App> = Vec::new();
    let mut dirty = true;

    while !close.load(Ordering::Relaxed) {
        if dirty {
            dirty = false;
            let mut scored: Vec<(i32, &App)> = apps
                .iter()
                .filter_map(|app| {
                    let name = fuzzy(&query, &app.name).map(|s| s * 2);
                    let other = [&app.generic, &app.keywords, &app.id]
                        .iter()
                        .filter_map(|t| fuzzy(&query, t))
                        .max();
                    let score = name.into_iter().chain(other).max()?;
                    let uses = history.get(&app.id).copied().unwrap_or(0) as i32;
                    Some((score + uses.min(50) * 3, app))
                })
                .collect();
            scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.to_lowercase().cmp(&b.1.name.to_lowercase())));
            matches = scored.into_iter().map(|(_, a)| a).collect();
            selected = selected.min(matches.len().saturating_sub(1));
        }

        hits.clear();
        let command = query.strip_prefix('$').map(str::trim).filter(|c| !c.is_empty()).map(str::to_string);
        term.draw(|f| {
            let area = f.area();
            let block = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(Style::new().fg(theme.accent))
                .title(Span::styled(" launch ", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
                .title_bottom(Line::from(Span::styled(" ↑↓ select · enter launch · $ run command · esc ", Style::new().fg(theme.dim))).centered())
                .style(Style::new().bg(theme.bg).fg(theme.fg));
            let inner = block.inner(area);
            f.render_widget(block, area);
            let [input, _, list] = Layout::vertical([Constraint::Length(1), Constraint::Length(1), Constraint::Fill(1)]).areas(inner);

            let count = Span::styled(format!("{}/{} ", matches.len(), apps.len()), Style::new().fg(theme.dim));
            let prompt = Line::from(vec![
                Span::styled(" › ", Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
                Span::styled(query.clone(), Style::new().fg(theme.fg)),
                Span::styled("▏", Style::new().fg(theme.accent)),
            ]);
            f.render_widget(Paragraph::new(prompt), input);
            f.render_widget(Paragraph::new(count).right_aligned(), input);

            if let Some(command) = &command {
                let line = Line::from(vec![
                    Span::styled("   run ", Style::new().fg(theme.dim)),
                    Span::styled(command.clone(), Style::new().fg(theme.yellow)),
                ]);
                f.render_widget(Paragraph::new(line), list);
                return;
            }

            let rows = list.height as usize;
            let first = crate::popup::scroll_offset(&mut offset, selected, rows);
            for (row, (i, app)) in matches.iter().enumerate().skip(first).take(rows).enumerate() {
                let rect = Rect::new(list.x, list.y + row as u16, list.width, 1);
                let is_selected = i == selected;
                let hovered = pointer.pos.is_some_and(|p| rect.contains(p));
                let detail = if app.generic.is_empty() { &app.comment } else { &app.generic };
                let name_w = app.name.chars().count();
                let detail_w = (list.width as usize).saturating_sub(name_w + 6);
                let line = Line::from(vec![
                    Span::styled(if is_selected { " ▌ " } else { "   " }, Style::new().fg(theme.accent)),
                    Span::styled(app.name.clone(), Style::new().fg(if is_selected { theme.accent } else { theme.fg }).add_modifier(if is_selected { Modifier::BOLD } else { Modifier::empty() })),
                    Span::styled(format!("  {}", ui::ellipsize(detail, detail_w)), Style::new().fg(theme.dim)),
                ]);
                let style = if is_selected || hovered { Style::new().bg(theme.surface) } else { Style::new() };
                f.render_widget(Paragraph::new(line).style(style), rect);
                hits.push(rect, Action::Select(i));
            }
            if matches.is_empty() {
                f.render_widget(Paragraph::new("   no match, prefix with $ to run a command").style(Style::new().fg(theme.dim)), list);
            }
        })
        .map_err(|e| e.to_string())?;

        let mut launch: Option<usize> = None;
        for input in pointer.wait(&events, Duration::from_millis(250))? {
            match input {
                Input::Key(key) if key.is_press() => match &key.code {
                    KeyCode::Esc => return Ok(()),
                    KeyCode::Enter => {
                        if let Some(command) = &command {
                            crate::compositor::spawn_sh(command);
                            return Ok(());
                        }
                        launch = Some(selected);
                    }
                    KeyCode::Up => selected = selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Tab => selected = (selected + 1).min(matches.len().saturating_sub(1)),
                    KeyCode::PageUp => selected = selected.saturating_sub(10),
                    KeyCode::PageDown => selected = (selected + 10).min(matches.len().saturating_sub(1)),
                    KeyCode::Char('p') if ui::ctrl(&key) => selected = selected.saturating_sub(1),
                    KeyCode::Char('n') if ui::ctrl(&key) => selected = (selected + 1).min(matches.len().saturating_sub(1)),
                    KeyCode::Char('u') if ui::ctrl(&key) => {
                        query.clear();
                        dirty = true;
                    }
                    KeyCode::Backspace => {
                        query.pop();
                        dirty = true;
                    }
                    KeyCode::Char(c) if !ui::ctrl(&key) => {
                        query.push(*c);
                        selected = 0;
                        dirty = true;
                    }
                    _ => {}
                },
                Input::Click(Click::Left, pos) => {
                    if let Some((_, Action::Select(i))) = hits.at(pos) {
                        launch = Some(i);
                    }
                }
                Input::Hover(Some(pos)) => {
                    if let Some((_, Action::Select(i))) = hits.at(pos) {
                        selected = i;
                    }
                }
                Input::Scroll(steps, _) => {
                    selected = (selected as i32 + steps).clamp(0, matches.len().saturating_sub(1) as i32) as usize;
                }
                Input::Closed => return Ok(()),
                _ => {}
            }
        }

        if let Some(app) = launch.and_then(|i| matches.get(i)) {
            let exec = clean_exec(&app.exec);
            if app.terminal {
                crate::compositor::spawn_sh(&format!("{} -e {exec}", config.launcher.terminal));
            } else {
                crate::compositor::spawn_sh(&exec);
            }
            *history.entry(app.id.clone()).or_default() += 1;
            if let Ok(text) = serde_json::to_string(&history) {
                let _ = std::fs::write(history_path(), text);
            }
            return Ok(());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_field_codes_are_removed() {
        assert_eq!(clean_exec("firefox %u"), "firefox");
        assert_eq!(clean_exec("app --title=%c %F --x"), "app --title= --x");
        assert_eq!(clean_exec("printf 100%%"), "printf 100%");
    }

    #[test]
    fn fuzzy_prefers_prefixes_and_runs() {
        assert!(fuzzy("fir", "Firefox") > fuzzy("fir", "Thunderbird Firmware"));
        assert!(fuzzy("ff", "Firefox").is_some());
        assert!(fuzzy("xyz", "Firefox").is_none());
        assert!(fuzzy("term", "Terminal") > fuzzy("term", "Alacritty Terminal"));
    }
}
