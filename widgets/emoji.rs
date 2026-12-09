#!/usr/bin/env -S rashell widget run
//! Launcher provider: emoji by name or `:shortcode:`, after `:`. Choosing
//! one copies it; recently used ones come first.
//!
//! ```cargo
//! [dependencies]
//! emojis = "0.6"
//! ```
//!
//! ```rashell
//! name = "emoji"
//! api = 1
//! surfaces = []
//! [launcher]
//! prefix = ":"
//! ```

use std::collections::HashMap;
use std::path::PathBuf;

use rashell_widget::api::clipboard::ClipboardAction;
use rashell_widget::launcher::{Item, Query, fuzzy};
use rashell_widget::prelude::*;

struct Emoji {
    /// Uses per emoji.
    recent: HashMap<String, u32>,
    path: PathBuf,
}

/// Emoji matching `text`, best first.
fn search(text: &str, recent: &HashMap<String, u32>) -> Vec<Item> {
    let text = text.trim().trim_matches(':');
    let mut items: Vec<Item> = emojis::iter()
        .filter_map(|e| {
            let name = fuzzy(text, e.name()).map(|s| s * 2);
            let code = e.shortcodes().filter_map(|c| fuzzy(text, c).map(|s| s * 2)).max();
            // an exact name or shortcode beats any partial match
            let exact = if e.name().eq_ignore_ascii_case(text) || e.shortcodes().any(|c| c == text) { 500 } else { 0 };
            let uses = recent.get(e.as_str()).copied().unwrap_or(0) as i32;
            if text.is_empty() && uses == 0 {
                return None;
            }
            let score = name.max(code)? + exact + uses.min(30) * 5;
            let codes: Vec<String> = e.shortcodes().map(|c| format!(":{c}:")).collect();
            Some(Item::new(e.as_str(), e.name()).subtitle(codes.join(" ")).icon(e.as_str()).score(score))
        })
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.score));
    items.truncate(100);
    items
}

impl RashellWidget for Emoji {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let path = ctx.data_dir().join("recent.json");
        let recent = std::fs::read_to_string(&path).ok().and_then(|t| rashell_widget::serde_json::from_str(&t).ok()).unwrap_or_default();
        Emoji { recent, path }
    }

    fn update(&mut self, _ctx: &mut Ctx<Self>, _event: Event<()>) -> Redraw {
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        search(&query.text, &self.recent)
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        ctx.act_or_log(ClipboardAction::Copy(item.to_string()));
        *self.recent.entry(item.to_string()).or_default() += 1;
        if let Ok(text) = rashell_widget::serde_json::to_string(&self.recent) {
            let _ = std::fs::write(&self.path, text);
        }
    }
}

fn main() {
    rashell_widget::run::<Emoji>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_name_and_shortcode() {
        let none = HashMap::new();
        assert_eq!(search("thumbs up", &none)[0].id, "👍");
        assert_eq!(search(":tada:", &none)[0].id, "🎉");
        assert!(search("", &none).is_empty());
        let recent = HashMap::from([("🎉".to_string(), 3)]);
        assert_eq!(search("", &recent)[0].id, "🎉");
    }
}
