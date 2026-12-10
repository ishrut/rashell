//! Widgets: Rust scripts drawing into the shell, each in its own process.
//!
//! See `docs/design/widgets.md`. This module finds widgets by name
//! ([`resolve`]); [`script`] compiles them, [`host`] runs them and
//! [`state`] serves them the shell's state and actions.
//!
//! A name is looked up in order:
//!
//! 1. `script = "<path>"` under `[widgets.<name>]` in the configuration;
//! 2. `$XDG_CONFIG_HOME/rashell/widgets/<name>.rs` (user widgets, they
//!    override bundled ones);
//! 3. the bundled `widgets/<name>.rs`, with its prebuilt binary.
//!
//! `widget = "<other>"` under `[widgets.<name>]` makes `<name>` an instance
//! of another widget (e.g. several `command` widgets with their own params).

pub mod host;
pub mod preview;
pub mod script;
pub mod state;
pub use state::lock_led;

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::{self, Config};

pub use host::{Host, Provider, Results, Status, SurfaceHandle};

/// Keys of `[widgets.<name>]` that are not params.
pub const RESERVED_KEYS: [&str; 10] = ["script", "widget", "max_width", "on_click", "on_right_click", "on_middle_click", "on_scroll_up", "on_scroll_down", "prefix", "global"];

/// Where a widget comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// A `script = "..."` path in the configuration.
    Config,
    User,
    Bundled,
}

impl Origin {
    pub fn name(&self) -> &'static str {
        match self {
            Origin::Config => "config",
            Origin::User => "user",
            Origin::Bundled => "bundled",
        }
    }
}

/// A widget instance found by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The instance's name (the key in the bar's module lists).
    pub name: String,
    pub script: PathBuf,
    pub origin: Origin,
    /// A binary built with the shell, used while it is newer than the script.
    pub prebuilt: Option<PathBuf>,
}

/// Copies a cell a widget drew into a window of the shell. A background
/// the widget left unset shows the window's own (the bar's, a popup's)
/// rather than replacing it with the terminal default.
pub fn blit(dst: &mut ratatui::buffer::Cell, src: &ratatui::buffer::Cell) {
    let bg = dst.bg;
    *dst = src.clone();
    if src.bg == ratatui::style::Color::Reset {
        dst.bg = bg;
    }
}

/// Finds the widget `name`.
pub fn resolve(name: &str, config: &Config) -> Option<Source> {
    let entry = config.widgets.get(name);
    if let Some(path) = entry.and_then(|e| e.script.as_deref()) {
        return Some(Source { name: name.into(), script: expand(path), origin: Origin::Config, prebuilt: None });
    }
    let base = entry.and_then(|e| e.widget.as_deref()).unwrap_or(name);
    if base.is_empty() || base.contains('/') || base.starts_with('.') {
        return None;
    }
    let user = user_dir().join(format!("{base}.rs"));
    if user.is_file() {
        return Some(Source { name: name.into(), script: user, origin: Origin::User, prebuilt: None });
    }
    let bundled = bundled_dir()?.join(format!("{base}.rs"));
    if bundled.is_file() {
        let prebuilt = prebuilt(base, &bundled);
        return Some(Source { name: name.into(), script: bundled, origin: Origin::Bundled, prebuilt });
    }
    None
}

/// A widget given on the command line: a path to a script, or a name.
pub fn resolve_arg(arg: &str, config: &Config) -> Result<Source, String> {
    if arg.ends_with(".rs") || arg.contains('/') {
        let script = expand(arg);
        if !script.is_file() {
            return Err(format!("{}: no such file", script.display()));
        }
        let name = script::Script::load(&script)?.name();
        return Ok(Source { name, script, origin: Origin::Config, prebuilt: None });
    }
    resolve(arg, config).ok_or_else(|| format!("no widget named `{arg}`, see `rashell widget list`"))
}

/// Every widget name that resolves: configured instances, user widgets and
/// bundled widgets.
pub fn all(config: &Config) -> Vec<Source> {
    let mut names: Vec<String> = config.widgets.keys().cloned().collect();
    for dir in [Some(user_dir()), bundled_dir()].into_iter().flatten() {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "rs")
                && let Some(stem) = path.file_stem()
            {
                names.push(stem.to_string_lossy().into_owned());
            }
        }
    }
    names.sort();
    names.dedup();
    names.into_iter().filter(|n| n != "template").filter_map(|n| resolve(&n, config)).collect()
}

/// The params of a widget as JSON: its script's defaults, overridden by
/// `[widgets.<name>]` (without the reserved keys).
pub fn params(name: &str, script: &script::Script, config: &Config) -> String {
    let mut params = script.meta.params.clone();
    if let Some(entry) = config.widgets.get(name) {
        for (key, value) in &entry.params {
            if !RESERVED_KEYS.contains(&key.as_str()) {
                params.insert(key.clone(), value.clone());
            }
        }
    }
    serde_json::to_string(&serde_json::to_value(params).unwrap_or(Value::Null)).unwrap_or_else(|_| "{}".into())
}

/// `~/.config/rashell/widgets`.
pub fn user_dir() -> PathBuf {
    config::config_dir().join("widgets")
}

/// Installed next to the binary (`<prefix>/bin/rashell`), or this checkout
/// for development builds.
fn installed(relative: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let prefix = exe.parent()?.parent()?;
    let dir = prefix.join(relative);
    dir.is_dir().then_some(dir)
}

/// The bundled scripts.
pub fn bundled_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("RASHELL_WIDGETS_DIR") {
        return Some(PathBuf::from(dir));
    }
    installed("share/rashell/widgets").or_else(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("widgets");
        dir.is_dir().then_some(dir)
    })
}

/// The SDK sources widget scripts build against.
pub fn sdk_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("RASHELL_SDK") {
        return Some(PathBuf::from(dir));
    }
    installed("share/rashell/sdk").or_else(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/rashell-widget");
        dir.is_dir().then_some(dir)
    })
}

/// The prebuilt binary of bundled widget `name`, if it is at least as new
/// as its script: in `<prefix>/libexec/rashell/widgets`, or next to the
/// rashell binary (cargo builds them into the same target directory).
fn prebuilt(name: &str, script: &Path) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let file = script::binary_name(name);
    let candidates = [
        exe.parent()?.parent()?.join("libexec/rashell/widgets").join(&file),
        exe.parent()?.join(&file),
    ];
    let modified = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    let script_time = modified(script)?;
    candidates.into_iter().find(|p| p.is_file() && modified(p).is_some_and(|t| t >= script_time))
}

/// Expands a leading `~/`.
fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => config::home().join(rest),
        None => PathBuf::from(path),
    }
}

/// `rashell widget new <name>`: copies the template into the user's widgets.
pub fn new_widget(name: &str) -> Result<PathBuf, String> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("a widget name uses letters, digits, `-` and `_`".into());
    }
    let template = bundled_dir().map(|d| d.join("template.rs")).filter(|p| p.is_file()).ok_or("the widget template is not installed")?;
    let text = std::fs::read_to_string(&template).map_err(|e| e.to_string())?;
    let text = text.replace("name = \"template\"", &format!("name = \"{name}\""));
    let dir = user_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{name}.rs"));
    if path.exists() {
        return Err(format!("{} exists already", path.display()));
    }
    std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_backgrounds_show_the_window() {
        use ratatui::buffer::Cell;
        use ratatui::style::Color;
        let mut dst = Cell::new("x");
        dst.bg = Color::Rgb(1, 2, 3);
        let mut src = Cell::new("a");
        src.fg = Color::Red;
        blit(&mut dst, &src);
        assert_eq!((dst.symbol(), dst.fg, dst.bg), ("a", Color::Red, Color::Rgb(1, 2, 3)));
        // a background the widget chose wins
        src.bg = Color::Blue;
        blit(&mut dst, &src);
        assert_eq!(dst.bg, Color::Blue);
    }

    #[test]
    fn bundled_widgets_resolve() {
        let config = Config::default();
        for name in ["clock", "workspaces", "windows", "launcher", "command", "volume", "network", "bluetooth", "player", "clipboard", "notifications", "power"] {
            let source = resolve(name, &config).unwrap_or_else(|| panic!("{name}"));
            assert_eq!(source.origin, Origin::Bundled);
            assert!(source.script.ends_with(format!("widgets/{name}.rs")));
        }
        assert_eq!(resolve("no-such-widget", &config), None);
        assert_eq!(resolve("../etc", &config), None);
    }

    #[test]
    fn instances_and_params() {
        let config = Config::parse(
            r#"
            [widgets.uptime]
            widget = "command"
            command = "uptime"
            max_width = 20
            [widgets.mine]
            script = "/tmp/mine.rs"
            "#,
        )
        .unwrap();
        let uptime = resolve("uptime", &config).unwrap();
        assert_eq!(uptime.name, "uptime");
        assert!(uptime.script.ends_with("widgets/command.rs"));
        assert_eq!(resolve("mine", &config).unwrap().script, PathBuf::from("/tmp/mine.rs"));

        let script = script::Script::load(&uptime.script).unwrap();
        let params: Value = serde_json::from_str(&params("uptime", &script, &config)).unwrap();
        assert_eq!(params["command"], "uptime");
        assert_eq!(params["interval"], 5, "the script's default");
        assert!(params.get("max_width").is_none() && params.get("widget").is_none());
    }

    #[test]
    fn bundled_scripts_parse_and_their_dependencies_are_prebuilt() {
        let manifest: toml::Table = toml::from_str(include_str!("../../crates/rashell-bundled/Cargo.toml")).unwrap();
        let deps = manifest["dependencies"].as_table().unwrap();
        let bins: Vec<&str> = manifest["bin"].as_array().unwrap().iter().filter_map(|b| b["name"].as_str()).collect();
        let dir = bundled_dir().unwrap();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let script = script::Script::load(&entry.path()).unwrap();
            let name = script.name();
            assert_eq!(Some(name.as_str()), entry.path().file_stem().and_then(|s| s.to_str()), "name of {}", entry.path().display());
            assert!(bins.contains(&script::binary_name(&name).as_str()), "{name} is not a [[bin]] of rashell-bundled");
            for dep in script.dependencies.keys() {
                assert!(deps.contains_key(dep), "{name} needs `{dep}`, add it to rashell-bundled");
            }
        }
    }
}
