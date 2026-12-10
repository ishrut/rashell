//! Launcher provider: searches the web, after `?`. A first word naming an
//! engine picks it (`?w rust` searches Wikipedia).

use std::collections::BTreeMap;

use crate::widgets::kit::launcher::{Item, Query, shell_quote};
use crate::widgets::kit::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "web",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some("?"), global: None }),
    params: r#"
engine = "https://duckduckgo.com/?q={}"
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    engine: String,
    engines: BTreeMap<String, String>,
}

impl Default for Params {
    fn default() -> Self {
        Self { engine: "https://duckduckgo.com/?q={}".into(), engines: BTreeMap::new() }
    }
}

/// Percent-encodes a query for a URL.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            b' ' => "+".into(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

pub struct Web {
    params: Params,
}

impl Web {
    /// (engine name, URL) for a query.
    fn url(&self, text: &str) -> Option<(String, String)> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let (engine, rest) = match text.split_once(' ') {
            Some((first, rest)) if self.params.engines.contains_key(first) && !rest.trim().is_empty() => (first, rest.trim()),
            _ => ("", text),
        };
        let template = self.params.engines.get(engine).unwrap_or(&self.params.engine);
        let host = template.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or(template).trim_start_matches("www.").to_string();
        Some((host, template.replace("{}", &encode(rest))))
    }
}

impl RashellWidget for Web {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        Web { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        if let Event::Params = event {
            self.params = ctx.params().unwrap_or_default();
        }
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo) -> (u16, u16) {
        (0, 0)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let Some((host, url)) = self.url(&query.text) else { return Vec::new() };
        vec![Item::new(url.clone(), format!("Search {host}")).subtitle(url).icon("🌐").score(100).action("copy", "Copy the link")]
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, action: &str) {
        match action {
            "copy" => ctx.act_or_log(crate::widgets::kit::api::clipboard::ClipboardAction::Copy(item.to_string())),
            _ => ctx.act_or_log(CompositorAction::SpawnShell(format!("xdg-open {}", shell_quote(item)))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_urls() {
        let mut web = Web { params: Params::default() };
        web.params.engines.insert("w".into(), "https://en.wikipedia.org/w/index.php?search={}".into());
        assert_eq!(web.url("rust lang & co").unwrap().1, "https://duckduckgo.com/?q=rust+lang+%26+co");
        assert_eq!(web.url("w Ferris").unwrap(), ("en.wikipedia.org".into(), "https://en.wikipedia.org/w/index.php?search=Ferris".into()));
        // an engine name alone is a search for it
        assert_eq!(web.url("w").unwrap().1, "https://duckduckgo.com/?q=w");
        assert!(web.url("  ").is_none());
        assert_eq!(encode("é"), "%C3%A9");
    }
}
