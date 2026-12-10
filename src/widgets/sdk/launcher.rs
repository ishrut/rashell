//! Launcher providers: widgets that add results to the launcher.
//!
//! A widget becomes a provider with a `[launcher]` table in its `rashell`
//! block and by implementing [`RashellWidget::query`](crate::widgets::sdk::RashellWidget::query)
//! and [`RashellWidget::activate`](crate::widgets::sdk::RashellWidget::activate):
//!
//! ```toml
//! [launcher]
//! prefix = "="      # only asked for queries starting with it (stripped)
//! global = true     # also asked for queries without a prefix
//! ```

use serde::{Deserialize, Serialize};

/// What the user typed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    pub id: u64,
    /// The text, without the provider's prefix.
    pub text: String,
}

/// Something an item can do besides its default action, for its menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemAction {
    pub id: String,
    pub label: String,
}

/// A result.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    /// Identifies the item in [`RashellWidget::activate`](crate::widgets::sdk::RashellWidget::activate).
    pub id: String,
    pub title: String,
    pub subtitle: String,
    /// A glyph, or an icon name of the icon theme.
    pub icon: Option<String>,
    /// A short tag after the title, e.g. `flatpak`.
    pub badge: Option<String>,
    /// Higher first; [`fuzzy`] scores are around 10 per matched character.
    pub score: i32,
    /// Shown in the item's menu; the default action is `"default"`.
    pub actions: Vec<ItemAction>,
    /// Kept first, e.g. pinned apps.
    pub pinned: bool,
}

impl Item {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self { id: id.into(), title: title.into(), ..Default::default() }
    }

    pub fn subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = subtitle.into();
        self
    }

    pub fn score(mut self, score: i32) -> Self {
        self.score = score;
        self
    }

    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    pub fn action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.actions.push(ItemAction { id: id.into(), label: label.into() });
        self
    }
}

/// Scores how well `query` matches `text` as a subsequence, higher is
/// better: prefixes, word starts and runs of characters score more.
/// `None` when it doesn't match. An empty query matches everything with 0.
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

/// Quotes `text` for a POSIX shell, e.g. a path for
/// [`CompositorAction::SpawnShell`](crate::widgets::sdk::api::CompositorAction::SpawnShell).
pub fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// The terminal to run commands in: `configured`, else `$TERMINAL`, else alacritty.
pub fn terminal(configured: &str) -> String {
    if !configured.is_empty() {
        return configured.to_string();
    }
    std::env::var("TERMINAL").ok().filter(|t| !t.is_empty()).unwrap_or_else(|| "alacritty".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn fuzzy_prefers_prefixes_and_runs() {
        assert!(fuzzy("fir", "Firefox") > fuzzy("fir", "Thunderbird Firmware"));
        assert!(fuzzy("ff", "Firefox").is_some());
        assert!(fuzzy("xyz", "Firefox").is_none());
        assert!(fuzzy("term", "Terminal") > fuzzy("term", "Alacritty Terminal"));
        assert_eq!(fuzzy("", "x"), Some(0));
    }
}
