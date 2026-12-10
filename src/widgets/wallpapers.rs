//! Launcher provider: picks a wallpaper, after `wp `.

use crate::widgets::sdk::api::{Shell, ShellAction};
use crate::widgets::sdk::launcher::{Item, Query, fuzzy};
use crate::widgets::sdk::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "wallpapers",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some("wp "), global: None }),
    params: r#"

"#,
};

pub struct Wallpapers {
    query: Option<Query>,
}

fn search(shell: Option<&Shell>, text: &str) -> Vec<Item> {
    let Some(shell) = shell else { return Vec::new() };
    let count = shell.wallpapers.len() as i32;
    // the picker with previews, first while nothing is typed
    let picker = fuzzy(text, "pick with previews").map(|s| Item::new(PICKER, "Pick with previews…").subtitle("wallpapers").icon("▦").score(s * 2 + count + 1));
    picker.into_iter().chain(shell
        .wallpapers
        .iter()
        .enumerate()
        .filter_map(|(i, name)| {
            // in their order among equal matches
            let score = fuzzy(text, name)? * 2 + count - i as i32;
            let mut item = Item::new(name.clone(), name.clone()).subtitle("wallpaper").icon("▦").score(score);
            if *name == shell.wallpaper {
                item.badge = Some("current".into());
            }
            Some(item)
        }))
        .collect()
}

/// The item opening the picker.
const PICKER: &str = "\u{1}picker";

impl RashellWidget for Wallpapers {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Shell>();
        Wallpapers { query: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        // the list arrives after the first query
        if let (Event::State(_), Some(query)) = (event, &self.query) {
            let items = search(ctx.state::<Shell>(), &query.text);
            ctx.results(query.id, items);
        }
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        self.query = Some(query.clone());
        search(ctx.state::<Shell>(), &query.text)
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        if item == PICKER {
            ctx.act_or_log(ShellAction::WallpaperPicker);
        } else {
            ctx.act_or_log(ShellAction::Wallpaper(format!("set {item}")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_and_marks_the_current_one() {
        let shell = Shell { wallpaper: "rain".into(), wallpapers: vec!["matrix".into(), "rain".into(), "stars".into()], ..Default::default() };
        let items = search(Some(&shell), "");
        assert_eq!(items.len(), 4);
        assert_eq!(items.iter().max_by_key(|i| i.score).unwrap().id, PICKER);
        assert_eq!(items.iter().find(|i| i.id == "rain").and_then(|i| i.badge.as_deref()), Some("current"));
        assert!(search(Some(&shell), "sta").iter().any(|i| i.id == "stars"));
        assert!(search(None, "").is_empty());
    }
}
