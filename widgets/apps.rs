#!/usr/bin/env -S rashell widget run
//! Launcher provider: the applications of `$XDG_DATA_DIRS`, fuzzy matched
//! on their name, generic name, keywords and file name, ranked by how often
//! they were launched. Pinned applications come first. Tab on one shows
//! its desktop actions (new window, private window, …) and pins it. A
//! badge tells where an app comes from (flatpak, snap, AppImage, nix)
//! when that differs from most of the others.
//!
//! ```rashell
//! name = "apps"
//! api = 1
//! surfaces = []
//! [launcher]
//! global = true
//! [params]
//! terminal = ""   # for Terminal=true applications; $TERMINAL, then alacritty
//! pinned = []     # desktop file ids, e.g. ["firefox", "foot"], besides those pinned with Tab
//! badges = true   # show where apps come from
//! ```

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rashell_widget::launcher::{Item, Query, fuzzy};
use rashell_widget::prelude::*;

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    terminal: String,
    pinned: Vec<String>,
    badges: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { terminal: String::new(), pinned: Vec::new(), badges: true }
    }
}

/// A `[Desktop Action]`: (id, name, exec).
type DesktopAction = (String, String, String);

#[derive(Debug, Clone, PartialEq)]
struct App {
    /// The desktop file name, e.g. `firefox.desktop`.
    id: String,
    name: String,
    generic: String,
    comment: String,
    keywords: String,
    exec: String,
    terminal: bool,
    icon: Option<String>,
    actions: Vec<DesktopAction>,
    /// Where it comes from: flatpak, snap, appimage, nix or system.
    origin: &'static str,
}

/// Where an application comes from, by its desktop file and command.
fn origin(path: &Path, exec: &str) -> &'static str {
    let path = path.to_string_lossy();
    if path.contains("/flatpak/") || exec.contains("flatpak run") {
        "flatpak"
    } else if path.contains("/snapd/") || path.starts_with("/snap/") || exec.contains("/snap/bin/") {
        "snap"
    } else if exec.to_lowercase().contains(".appimage") {
        "appimage"
    } else if path.starts_with("/nix/") || path.contains("/.nix-profile/") || path.starts_with("/run/current-system/") || path.starts_with("/etc/profiles/") {
        "nix"
    } else {
        "system"
    }
}

/// Parses a desktop file: its `[Desktop Entry]` and `[Desktop Action]` groups.
fn parse_desktop(id: &str, path: &Path, text: &str) -> Option<App> {
    let mut groups: HashMap<&str, HashMap<&str, &str>> = HashMap::new();
    let mut group = "";
    for line in text.lines() {
        let line = line.trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            group = name;
            continue;
        }
        if group.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            // localized keys like Name[fr] are skipped
            groups.entry(group).or_default().entry(key.trim()).or_insert(value.trim());
        }
    }
    let fields = groups.get("Desktop Entry")?;
    let is_true = |key: &str| fields.get(key).is_some_and(|v| *v == "true");
    if fields.get("Type") != Some(&"Application") || is_true("NoDisplay") || is_true("Hidden") {
        return None;
    }
    if let Some(desktops) = fields.get("OnlyShowIn")
        && !desktops.split(';').any(|d| d.eq_ignore_ascii_case("niri"))
    {
        return None;
    }
    let actions = fields
        .get("Actions")
        .map(|list| {
            list.split(';')
                .filter(|a| !a.is_empty())
                .filter_map(|a| {
                    let group = groups.get(format!("Desktop Action {a}").as_str())?;
                    Some((a.to_string(), group.get("Name")?.to_string(), group.get("Exec")?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    let exec = fields.get("Exec")?.to_string();
    Some(App {
        origin: origin(path, &exec),
        actions,
        id: id.to_string(),
        name: fields.get("Name")?.to_string(),
        generic: fields.get("GenericName").unwrap_or(&"").to_string(),
        comment: fields.get("Comment").unwrap_or(&"").to_string(),
        keywords: fields.get("Keywords").unwrap_or(&"").replace(';', " "),
        exec,
        terminal: is_true("Terminal"),
        icon: fields.get("Icon").map(|s| s.to_string()),
    })
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    std::iter::once(home).chain(system.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

/// All applications, the first directory providing an id wins.
fn applications(dirs: &[PathBuf]) -> Vec<App> {
    let mut apps: HashMap<String, Option<App>> = HashMap::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir.join("applications")) else { continue };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        // nested directories, e.g. applications/kde4/
        let nested: Vec<PathBuf> =
            paths.iter().filter(|p| p.is_dir()).flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path())).collect();
        paths.extend(nested);
        for path in paths.iter().filter(|p| p.extension().is_some_and(|e| e == "desktop")) {
            let id = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if apps.contains_key(&id) {
                continue;
            }
            // a hidden entry in a higher priority directory masks the others
            let app = std::fs::read_to_string(path).ok().and_then(|t| parse_desktop(&id, path, &t));
            apps.insert(id, app);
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
            if let Some('%') = chars.next() {
                out.push('%')
            }
        } else {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

struct Apps {
    params: Params,
    apps: Vec<App>,
    /// Launches per app id.
    history: HashMap<String, u32>,
    history_path: PathBuf,
    /// Apps pinned from the launcher, by id.
    pins: Vec<String>,
    pins_path: PathBuf,
}

/// The origin most apps share, which gets no badge.
fn usual_origin(apps: &[App]) -> &'static str {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for app in apps {
        *counts.entry(app.origin).or_default() += 1;
    }
    counts.into_iter().max_by_key(|(origin, n)| (*n, *origin)).map_or("system", |(o, _)| o)
}

impl Apps {
    fn load_history(path: &Path) -> HashMap<String, u32> {
        let read = |p: &Path| std::fs::read_to_string(p).ok().and_then(|t| rashell_widget::serde_json::from_str(&t).ok());
        // the launcher kept it before it became a provider
        read(path).or_else(|| read(&path.parent()?.parent()?.parent()?.join("launcher.json"))).unwrap_or_default()
    }

    fn terminal(&self) -> String {
        if !self.params.terminal.is_empty() {
            return self.params.terminal.clone();
        }
        std::env::var("TERMINAL").unwrap_or_else(|_| "alacritty".into())
    }

    fn pinned(&self, app: &App) -> bool {
        let short = app.id.trim_end_matches(".desktop");
        self.pins.contains(&app.id) || self.params.pinned.iter().any(|p| p == &app.id || p == short)
    }

    fn save_pins(&self) {
        if let Ok(text) = rashell_widget::serde_json::to_string(&self.pins) {
            let _ = std::fs::write(&self.pins_path, text);
        }
    }

    fn run(&self, ctx: &mut Ctx<Self>, app: &App, exec: &str) {
        let exec = clean_exec(exec);
        let line = if app.terminal { format!("{} -e {exec}", self.terminal()) } else { exec };
        ctx.act_or_log(CompositorAction::SpawnShell(line));
    }

    fn matches(&self, text: &str) -> Vec<Item> {
        let usual = usual_origin(&self.apps);
        self.apps
            .iter()
            .filter_map(|app| {
                let name = fuzzy(text, &app.name).map(|s| s * 2);
                let other = [&app.generic, &app.keywords, &app.id].iter().filter_map(|t| fuzzy(text, t)).max();
                let score = name.into_iter().chain(other).max()?;
                let uses = self.history.get(&app.id).copied().unwrap_or(0) as i32;
                let detail = if app.generic.is_empty() { &app.comment } else { &app.generic };
                let pinned = self.pinned(app);
                let mut item = Item::new(app.id.clone(), app.name.clone()).subtitle(detail.clone()).score(score + uses.min(50) * 3 + if pinned { 40 } else { 0 });
                item.icon = app.icon.clone();
                // pinned apps lead the list until one types
                item.pinned = pinned && text.is_empty();
                // "system" only says it isn't packaged: no badge
                if self.params.badges && app.origin != usual && app.origin != "system" {
                    item.badge = Some(app.origin.to_string());
                }
                for (id, name, _) in &app.actions {
                    item = item.action(format!("action:{id}"), name.clone());
                }
                item = if pinned { item.action("unpin", "Unpin") } else { item.action("pin", "Pin to the top") };
                Some(item)
            })
            .collect()
    }
}

impl RashellWidget for Apps {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let history_path = ctx.data_dir().join("history.json");
        let pins_path = ctx.data_dir().join("pinned.json");
        let pins = std::fs::read_to_string(&pins_path).ok().and_then(|t| rashell_widget::serde_json::from_str(&t).ok()).unwrap_or_default();
        Apps { params: ctx.params().unwrap_or_default(), apps: applications(&data_dirs()), history: Self::load_history(&history_path), history_path, pins, pins_path }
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
        // apps installed since the last query show up when the list is opened
        if query.text.is_empty() {
            self.apps = applications(&data_dirs());
        }
        let mut items = self.matches(&query.text);
        items.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase())));
        items.truncate(200);
        items
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, action: &str) {
        let Some(app) = self.apps.iter().find(|a| a.id == item).cloned() else { return };
        match action {
            "pin" => {
                self.pins.push(app.id.clone());
                self.save_pins();
                return;
            }
            "unpin" => {
                self.pins.retain(|p| *p != app.id);
                self.params.pinned.retain(|p| p != &app.id && p != app.id.trim_end_matches(".desktop"));
                self.save_pins();
                return;
            }
            _ => {}
        }
        match action.strip_prefix("action:").and_then(|id| app.actions.iter().find(|(a, ..)| a == id)) {
            Some((_, _, exec)) => self.run(ctx, &app, exec),
            None => self.run(ctx, &app, &app.exec),
        }
        *self.history.entry(app.id.clone()).or_default() += 1;
        if let Ok(text) = rashell_widget::serde_json::to_string(&self.history) {
            let _ = std::fs::write(&self.history_path, text);
        }
    }
}

fn main() {
    rashell_widget::run::<Apps>();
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
    fn desktop_entries() {
        let path = Path::new("/usr/share/applications/foot.desktop");
        let text = "[Desktop Entry]\nType=Application\nName=Foot\nName[fr]=Pied\nExec=foot %U\nIcon=foot\nActions=new;gone;\n[Desktop Action new]\nName=New\nExec=foot --new";
        let app = parse_desktop("foot.desktop", path, text).unwrap();
        assert_eq!((app.name.as_str(), app.exec.as_str(), app.icon.as_deref()), ("Foot", "foot %U", Some("foot")));
        assert_eq!(app.actions, [("new".to_string(), "New".to_string(), "foot --new".to_string())]);
        assert_eq!(app.origin, "system");
        assert!(parse_desktop("x", path, "[Desktop Entry]\nType=Application\nName=X\nExec=x\nNoDisplay=true").is_none());
        assert!(parse_desktop("x", path, "[Desktop Entry]\nType=Link\nName=X\nExec=x").is_none());
        assert_eq!(origin(Path::new("/var/lib/flatpak/exports/share/applications/a.desktop"), "a"), "flatpak");
        assert_eq!(origin(Path::new("/run/current-system/sw/share/applications/a.desktop"), "a"), "nix");
        assert_eq!(origin(Path::new("/home/u/.local/share/applications/a.desktop"), "/home/u/Apps/X.AppImage"), "appimage");
    }

    #[test]
    fn ranks_by_match_and_use() {
        let dir = std::env::temp_dir().join(format!("rashell-apps-test-{}", std::process::id()));
        let apps = dir.join("applications");
        std::fs::create_dir_all(&apps).unwrap();
        for (file, name) in [("firefox.desktop", "Firefox"), ("files.desktop", "Files"), ("thunderbird.desktop", "Thunderbird")] {
            std::fs::write(apps.join(file), format!("[Desktop Entry]\nType=Application\nName={name}\nExec={file}\n")).unwrap();
        }
        let mut widget = Apps {
            params: Params::default(),
            apps: applications(std::slice::from_ref(&dir)),
            history: HashMap::new(),
            history_path: dir.join("h.json"),
            pins: vec!["thunderbird.desktop".into()],
            pins_path: dir.join("p.json"),
        };
        let empty = widget.matches("");
        assert!(empty.iter().find(|i| i.title == "Thunderbird").is_some_and(|i| i.pinned && i.actions.iter().any(|a| a.id == "unpin")));
        widget.pins.clear();
        let titles = |w: &mut Apps, text: &str| {
            let mut items = w.matches(text);
            items.sort_by_key(|i| std::cmp::Reverse(i.score));
            items.into_iter().map(|i| i.title).collect::<Vec<_>>()
        };
        assert_eq!(titles(&mut widget, "fil")[0], "Files");
        assert_eq!(titles(&mut widget, "fir")[0], "Firefox");
        widget.history.insert("firefox.desktop".into(), 10);
        assert_eq!(titles(&mut widget, "fi")[0], "Firefox");
        let _ = std::fs::remove_dir_all(dir);
    }
}
