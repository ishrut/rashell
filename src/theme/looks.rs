//! "Looks": presets of the bar's layout, the theme, fonts and motion,
//! applied beneath your own settings with `look = "<name>"` (or a file).
//! `rashell look export` writes the look of the current configuration, to
//! keep or share.

use std::path::PathBuf;

/// `(name, description, settings)`.
pub const LOOKS: &[(&str, &str, &str)] = &[
    (
        "pills",
        "a floating bar of capsules, catppuccin, rounded corners",
        r#"
screen_corners = 14
[bar]
style = "pills"
floating = true
margin = 8
[theme]
palette = "catppuccin"
borders = "rounded"
[wallpaper]
name = "plasma"
fps = 15
"#,
    ),
    (
        "retro",
        "a framed bar, gruvbox, ascii borders and glyphs, digital rain",
        r#"
icons = "ascii"
[bar]
style = "frame"
floating = false
[theme]
palette = "gruvbox"
borders = "ascii"
[wallpaper]
name = "matrix"
fps = 20
"#,
    ),
    (
        "zen",
        "a hidden bottom bar, rosé pine by the clock, quiet mountains",
        r#"
[bar]
position = "bottom"
style = "flat"
auto_hide = true
[theme]
palette = "rose-pine"
mode = "auto"
borders = "rounded"
[wallpaper]
name = "peaks"
fps = 10
"#,
    ),
    (
        "neon",
        "segments, tokyo night, thick borders, the city at night",
        r#"
screen_corners = 10
[bar]
style = "segmented"
floating = true
margin = 6
[theme]
palette = "tokyo-night"
borders = "thick"
[wallpaper]
name = "city"
fps = 15
"#,
    ),
    (
        "paper",
        "light everforest, plain borders, a still logo",
        r#"
[bar]
style = "flat"
floating = false
[theme]
palette = "everforest-light"
borders = "plain"
[wallpaper]
name = "logo"
"#,
    ),
];

/// The keys a look sets, by table.
const KEYS: &[(&str, &[&str])] = &[
    ("", &["font_size", "icons", "screen_corners"]),
    ("bar", &["position", "style", "floating", "margin", "size", "auto_hide", "bg_alpha", "font_size"]),
    ("theme", &["palette", "mode", "dark", "light", "schedule", "day", "night", "borders", "bg", "surface", "fg", "dim", "border", "accent", "red", "green", "yellow", "blue", "magenta", "cyan"]),
    ("wallpaper", &["name", "fps", "font_size"]),
];

/// The settings of a look: a built-in one, or a file (relative to the
/// configuration directory).
pub fn load(name: &str) -> Result<toml::Table, String> {
    let text = match LOOKS.iter().find(|(n, ..)| *n == name) {
        Some((_, _, text)) => text.to_string(),
        None => {
            let path = match name.strip_prefix("~/") {
                Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
                None => crate::core::config::config_dir().join(name),
            };
            std::fs::read_to_string(&path).map_err(|_| format!("no look `{name}`: not a built-in one (`rashell look list`) nor a file"))?
        }
    };
    text.parse::<toml::Table>().map_err(|e| format!("look `{name}`: {e}"))
}

/// `over` on top of `base`, tables merged key by key.
pub fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(b)), toml::Value::Table(o)) => merge(b, o),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// The look of a configuration: the keys of `KEYS` it sets.
pub fn export(config: &toml::Table) -> toml::Table {
    let mut out = toml::Table::new();
    for (table, keys) in KEYS {
        let source = if table.is_empty() { Some(config) } else { config.get(*table).and_then(toml::Value::as_table) };
        let Some(source) = source else { continue };
        let picked: toml::Table = keys.iter().filter_map(|k| Some((k.to_string(), source.get(*k)?.clone()))).collect();
        if picked.is_empty() {
            continue;
        }
        if table.is_empty() {
            out.extend(picked);
        } else {
            out.insert(table.to_string(), toml::Value::Table(picked));
        }
    }
    out
}

/// `rashell look list|export`.
pub fn command(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") | None => {
            for (name, description, _) in LOOKS {
                println!("{name:<8} {description}");
            }
            println!("\nUse one with `look = \"<name>\"` at the top of config.toml; your own settings win.");
            Ok(())
        }
        Some("export") => {
            let text = crate::core::config::Config::locate().and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
            let mut table: toml::Table = text.parse().map_err(|e| format!("config.toml: {e}"))?;
            // the look in use, with the file's own settings over it
            if let Some(name) = table.get("look").and_then(toml::Value::as_str).map(String::from) {
                let mut base = load(&name)?;
                table.remove("look");
                merge(&mut base, table);
                table = base;
            }
            print!("# a rashell look: save it, then `look = \"<file>\"`\n{}", toml::to_string(&export(&table)).map_err(|e| e.to_string())?);
            Ok(())
        }
        Some(other) => Err(format!("unknown look command `{other}`, see `rashell help`")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_parse_and_merge_under_the_user() {
        for (name, ..) in LOOKS {
            let look = load(name).unwrap();
            let mut config = look.clone();
            merge(&mut config, toml::Table::new());
            let text = toml::to_string(&config).unwrap();
            assert!(crate::core::config::Config::parse(&text).is_ok(), "{name}");
        }
        let mut base = load("pills").unwrap();
        let user: toml::Table = "[bar]\nstyle = \"flat\"\nleft = [\"clock\"]\n".parse().unwrap();
        merge(&mut base, user);
        let bar = base["bar"].as_table().unwrap();
        assert_eq!(bar["style"].as_str(), Some("flat"));
        assert_eq!(bar["floating"].as_bool(), Some(true));
        assert!(bar.contains_key("left"));
        // exporting keeps the look's keys only
        let out = export(&base);
        assert!(out["bar"].as_table().unwrap().get("left").is_none());
        assert_eq!(out["screen_corners"].as_integer(), Some(14));
        assert!(load("no-such-look").is_err());
    }
}
