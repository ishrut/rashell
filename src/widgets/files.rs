//! Launcher provider: files and folders under your home, after `/`, by
//! fuzzy name. Choosing one opens it; Tab offers its folder and copying
//! its path. The index is built in the background and refreshed now and
//! then; hidden and build directories are skipped.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::widgets::sdk::api::clipboard::ClipboardAction;
use crate::widgets::sdk::launcher::{Item, Query, fuzzy, shell_quote};
use crate::widgets::sdk::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "files",
    surfaces: &[],
    launcher: Some(LauncherMeta { prefix: Some("/"), global: None }),
    params: r#"
roots = []        # directories to index, your home when empty
depth = 8
limit = 100000    # files indexed at most
skip = ["node_modules", "target", "__pycache__", "venv", ".venv"]
"#,
};

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    roots: Vec<String>,
    depth: usize,
    limit: usize,
    skip: Vec<String>,
}

impl Default for Params {
    fn default() -> Self {
        Self { roots: Vec::new(), depth: 8, limit: 100_000, skip: ["node_modules", "target", "__pycache__", "venv", ".venv"].map(String::from).to_vec() }
    }
}

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// Files and directories under `roots`, breadth first.
fn index(params: &Params) -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = if params.roots.is_empty() {
        vec![home()]
    } else {
        params.roots.iter().map(|r| r.strip_prefix("~/").map_or_else(|| PathBuf::from(r), |rest| home().join(rest))).collect()
    };
    let mut found = Vec::new();
    let mut queue: std::collections::VecDeque<(PathBuf, usize)> = roots.into_iter().map(|r| (r, 0)).collect();
    while let Some((dir, depth)) = queue.pop_front() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            if found.len() >= params.limit {
                return found;
            }
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || params.skip.iter().any(|s| *s == name) {
                continue;
            }
            let path = entry.path();
            // no symlinks into loops
            let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
            if is_dir && depth + 1 < params.depth {
                queue.push_back((path.clone(), depth + 1));
            }
            found.push(path);
        }
    }
    found
}

/// The best matches of `text` among `paths`, on the file name first.
fn search(paths: &[PathBuf], text: &str) -> Vec<Item> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let home = home();
    let mut items: Vec<Item> = paths
        .iter()
        .filter_map(|path| {
            let name = path.file_name()?.to_string_lossy();
            let on_name = fuzzy(text, &name).map(|s| s * 3);
            // `docs/rep` matches along the path too
            let on_path = text.contains('/').then(|| fuzzy(text, &path.to_string_lossy())).flatten();
            // shallower paths first among equals
            let score = on_name.max(on_path)? - path.components().count() as i32;
            let shown = path.strip_prefix(&home).map_or_else(|_| path.display().to_string(), |p| format!("~/{}", p.display()));
            let icon = if path.is_dir() { "📁" } else { "📄" };
            Some(Item::new(path.to_string_lossy(), name.into_owned()).subtitle(shown).icon(icon).score(score).action("folder", "Open the folder").action("copy", "Copy the path"))
        })
        .collect();
    items.sort_by_key(|i| std::cmp::Reverse(i.score));
    items.truncate(60);
    items
}

pub enum Message {
    Indexed(Vec<PathBuf>),
}

pub struct Files {
    params: Params,
    paths: Vec<PathBuf>,
    indexing: bool,
    indexed_at: Option<Instant>,
    /// The query to answer again once the index is there.
    query: Option<Query>,
}

impl Files {
    fn reindex(&mut self, ctx: &mut Ctx<Self>) {
        if self.indexing {
            return;
        }
        self.indexing = true;
        let (params, sender) = (self.params.clone(), ctx.sender());
        std::thread::spawn(move || sender.send(Message::Indexed(index(&params))));
    }
}

impl RashellWidget for Files {
    type Message = Message;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let mut files = Files { params: ctx.params().unwrap_or_default(), paths: Vec::new(), indexing: false, indexed_at: None, query: None };
        files.reindex(ctx);
        files
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        match event {
            Event::Message(Message::Indexed(paths)) => {
                self.paths = paths;
                self.indexing = false;
                self.indexed_at = Some(Instant::now());
                if let Some(query) = &self.query {
                    let items = search(&self.paths, &query.text);
                    ctx.results(query.id, items);
                }
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.reindex(ctx);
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
        if self.indexed_at.is_some_and(|t| t.elapsed() > Duration::from_secs(600)) {
            self.reindex(ctx);
        }
        self.query = Some(query.clone());
        search(&self.paths, &query.text)
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, action: &str) {
        let path = Path::new(item);
        match action {
            "copy" => ctx.act_or_log(ClipboardAction::Copy(item.to_string())),
            "folder" => {
                let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
                ctx.act_or_log(CompositorAction::SpawnShell(format!("xdg-open {}", shell_quote(&dir.to_string_lossy()))));
            }
            _ => ctx.act_or_log(CompositorAction::SpawnShell(format!("xdg-open {}", shell_quote(item)))),
        }
        self.query = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexes_and_finds() {
        let dir = std::env::temp_dir().join(format!("rashell-files-test-{}", std::process::id()));
        for sub in ["docs/reports", "target/debug", ".hidden"] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        for file in ["docs/reports/q3-report.pdf", "docs/notes.md", "target/debug/report.bin", ".hidden/report.txt"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        let params = Params { roots: vec![dir.to_string_lossy().into()], ..Params::default() };
        let paths = index(&params);
        assert_eq!(paths.len(), 4, "{paths:?}"); // docs, reports, notes.md, q3-report.pdf
        let found = search(&paths, "report");
        assert_eq!(found[0].title, "reports");
        assert!(found.iter().any(|i| i.title == "q3-report.pdf"));
        assert!(search(&paths, "docs/q3").iter().any(|i| i.title == "q3-report.pdf"));
        assert!(search(&paths, "").is_empty());
        let limited = index(&Params { limit: 2, ..params });
        assert_eq!(limited.len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}
