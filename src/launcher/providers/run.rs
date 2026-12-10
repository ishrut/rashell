//! Launcher provider: runs a shell command, `>` followed by the command
//! line. Commands run before are suggested.

use std::path::PathBuf;

use crate::widgets::kit::launcher::{Item, Query, fuzzy};
use crate::widgets::kit::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "run",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some(">"), global: None }),
    params: r#"
terminal = ""   # Alt+Enter would run it in a terminal: $TERMINAL, then alacritty
"#,
};

/// Commands kept in the history.
const HISTORY: usize = 100;

pub struct Run {
    history: Vec<String>,
    path: PathBuf,
}

impl RashellWidget for Run {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let path = ctx.data_dir().join("history.json");
        let history = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Run { history, path }
    }

    fn update(&mut self, _ctx: &mut Ctx<Self>, _event: Event<()>) -> Redraw {
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let text = query.text.trim();
        let mut items = Vec::new();
        if !text.is_empty() {
            items.push(Item::new(text, text).subtitle("run in a shell").icon(">").score(1000));
        }
        for (age, command) in self.history.iter().enumerate() {
            if command != text
                && let Some(score) = fuzzy(text, command)
            {
                items.push(Item::new(command.clone(), command.clone()).subtitle("run before").icon(">").score(score - age as i32));
            }
        }
        items
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        ctx.act_or_log(CompositorAction::SpawnShell(item.to_string()));
        self.history.retain(|c| c != item);
        self.history.insert(0, item.to_string());
        self.history.truncate(HISTORY);
        if let Ok(text) = serde_json::to_string(&self.history) {
            let _ = std::fs::write(&self.path, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_history() {
        let mut run = Run { history: vec!["htop".into(), "cargo build".into()], path: std::env::temp_dir().join("rashell-run-test.json") };
        let mut h = crate::widgets::kit::testing::Harness::<Run>::new("{}");
        let items = run.query(h.ctx(), &Query { id: 1, text: "ca".into() });
        let titles: Vec<_> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["ca", "cargo build"]);
        assert!(run.query(h.ctx(), &Query { id: 2, text: String::new() }).len() == 2);
    }
}
