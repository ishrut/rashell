//! Launcher provider from config: items are the lines a command prints
//! (or a fixed list), choosing one runs another command with it. Make one
//! per list in `[widgets.<name>]` with `widget = "list"`, give it a
//! `prefix`, and add `<name>` to `[launcher] providers`:
//!
//! ```toml
//! [widgets.projects]
//! widget = "list"
//! prefix = "p "
//! command = "ls ~/code"
//! exec = "foot -D ~/code/{}"
//! ```
//!
//! A line `title<TAB>subtitle` shows a subtitle; `{}` in `exec` is the
//! title, shell-quoted.

use std::time::{Duration, Instant};

use crate::widgets::sdk::api::clipboard::ClipboardAction;
use crate::widgets::sdk::launcher::{Item, Query, fuzzy, shell_quote};
use crate::widgets::sdk::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "list",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: None, global: Some(false) }),
    params: r#"
command = ""    # prints one item per line
items = []      # or a fixed list
exec = ""       # run with the chosen item as {}; copies it when empty
icon = "•"
refresh = 30    # seconds the command's output is kept
"#,
};

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    command: String,
    items: Vec<String>,
    exec: String,
    icon: String,
    refresh: u64,
}

impl Default for Params {
    fn default() -> Self {
        Self { command: String::new(), items: Vec::new(), exec: String::new(), icon: "•".into(), refresh: 30 }
    }
}

pub enum Message {
    Lines(Vec<String>),
}

pub struct List {
    params: Params,
    lines: Vec<String>,
    fetched: Option<Instant>,
    running: bool,
    query: Option<Query>,
}

/// (title, subtitle) of a line.
fn split(line: &str) -> (&str, &str) {
    line.split_once('\t').unwrap_or((line, ""))
}

fn search(lines: &[String], text: &str, icon: &str) -> Vec<Item> {
    let count = lines.len() as i32;
    lines
        .iter()
        .enumerate()
        .filter_map(|(i, line)| {
            let (title, subtitle) = split(line);
            // in their order among equal matches
            let score = fuzzy(text, title).max(fuzzy(text, subtitle))? * 2 + count - i as i32;
            Some(Item::new(title, title).subtitle(subtitle).icon(icon).score(score))
        })
        .collect()
}

impl List {
    fn lines(&self) -> &[String] {
        if self.params.command.is_empty() { &self.params.items } else { &self.lines }
    }

    fn fetch(&mut self, ctx: &mut Ctx<Self>) {
        let stale = self.fetched.is_none_or(|t| t.elapsed() > Duration::from_secs(self.params.refresh));
        if self.params.command.is_empty() || self.running || !stale {
            return;
        }
        self.running = true;
        let (command, sender) = (self.params.command.clone(), ctx.sender());
        std::thread::spawn(move || {
            let output = std::process::Command::new("sh").args(["-c", &command]).stdin(std::process::Stdio::null()).output();
            let lines = output.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.trim().is_empty()).map(String::from).collect()).unwrap_or_default();
            sender.send(Message::Lines(lines));
        });
    }
}

impl RashellWidget for List {
    type Message = Message;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        List { params: ctx.params().unwrap_or_default(), lines: Vec::new(), fetched: None, running: false, query: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        match event {
            Event::Message(Message::Lines(lines)) => {
                self.lines = lines;
                self.running = false;
                self.fetched = Some(Instant::now());
                if let Some(query) = &self.query {
                    let items = search(self.lines(), &query.text, &self.params.icon);
                    ctx.results(query.id, items);
                }
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.fetched = None;
            }
            _ => {}
        }
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        self.fetch(ctx);
        self.query = Some(query.clone());
        search(self.lines(), &query.text, &self.params.icon)
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        if self.params.exec.is_empty() {
            ctx.act_or_log(ClipboardAction::Copy(item.to_string()));
        } else {
            ctx.act_or_log(CompositorAction::SpawnShell(self.params.exec.replace("{}", &shell_quote(item))));
        }
        self.query = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_become_items() {
        let lines = vec!["alpha\tfirst".to_string(), "beta".into(), "alphabet".into()];
        let items = search(&lines, "", "•");
        assert_eq!(items.iter().map(|i| (i.title.as_str(), i.subtitle.as_str())).collect::<Vec<_>>(), [("alpha", "first"), ("beta", ""), ("alphabet", "")]);
        let mut found = search(&lines, "bet", "•");
        found.sort_by_key(|i| std::cmp::Reverse(i.score));
        assert_eq!(found[0].title, "beta");
        assert_eq!(search(&lines, "first", "•")[0].title, "alpha");
    }
}
