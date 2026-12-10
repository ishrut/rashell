//! Theming: turns `[theme]` (a palette, a mode, colors replacing the
//! palette's) into the [`Theme`] every component draws with.
//!
//! - Palettes are built in ([`palettes`]), or generated from the wallpaper.
//! - Dark or light is the mode set, else the palette's own. The dark-mode
//!   toggle overrides it until the next start.
//! - A daemon thread ([`run`]) re-resolves the theme as it changes and
//!   publishes it as a configuration change, syncs GNOME's `color-scheme`,
//!   and writes the app templates ([`templates`]).
//! - A palette or mode chosen in the shell (the control center's theme tab)
//!   is a [`Choice`], kept in the state directory: it goes over `[theme]`
//!   until reset, like a wallpaper picked with `rashell wallpaper set`.

pub mod generate;
pub mod palettes;

use std::sync::Mutex;
use std::time::Duration;

use ratatui::style::Color;

use crate::core::bus::Bus;
use crate::core::config::{Theme, ThemeMode, ThemeSettings};

/// The dark-mode toggle's choice.
static OVERRIDE: Mutex<Option<bool>> = Mutex::new(None);

/// Palettes generated from the wallpaper: (dark, light).
static GENERATED: Mutex<Option<(palettes::Colors, palettes::Colors)>> = Mutex::new(None);

/// A palette and a mode chosen in the shell, over `[theme]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Choice {
    pub palette: Option<String>,
    pub mode: Option<ThemeMode>,
}

/// The choice, read from its file on first use.
static CHOICE: Mutex<Option<Choice>> = Mutex::new(None);

fn choice_file() -> std::path::PathBuf {
    crate::core::config::state_dir().join("theme")
}

fn mode_name(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    }
}

fn parse_mode(name: &str) -> Option<ThemeMode> {
    match name.trim() {
        "dark" => Some(ThemeMode::Dark),
        "light" => Some(ThemeMode::Light),
        _ => None,
    }
}

impl Choice {
    /// `palette = …` and `mode = …` lines.
    fn parse(text: &str) -> Self {
        let mut choice = Choice::default();
        for line in text.lines() {
            match line.split_once('=').map(|(k, v)| (k.trim(), v.trim().trim_matches('"'))) {
                Some(("palette", v)) if !v.is_empty() => choice.palette = Some(v.to_string()),
                Some(("mode", v)) => choice.mode = parse_mode(v),
                _ => {}
            }
        }
        choice
    }

    fn to_text(&self) -> String {
        let mut text = String::new();
        if let Some(palette) = &self.palette {
            text.push_str(&format!("palette = \"{palette}\"\n"));
        }
        if let Some(mode) = self.mode {
            text.push_str(&format!("mode = \"{}\"\n", mode_name(mode)));
        }
        text
    }

    /// `settings` with this choice over them. A chosen palette replaces the
    /// per-mode ones too, which would otherwise win.
    pub fn apply(&self, settings: &ThemeSettings) -> ThemeSettings {
        let mut settings = settings.clone();
        if let Some(palette) = &self.palette {
            settings.palette = Some(palette.clone());
            settings.dark = None;
            settings.light = None;
        }
        if let Some(mode) = self.mode {
            settings.mode = Some(mode);
        }
        settings
    }
}

/// The palette and mode chosen in the shell.
pub fn choice() -> Choice {
    let mut cached = CHOICE.lock().unwrap_or_else(|e| e.into_inner());
    cached.get_or_insert_with(|| Choice::parse(&std::fs::read_to_string(choice_file()).unwrap_or_default())).clone()
}

/// Makes a choice in the shell, saved for the next start. Picking a palette
/// while the mode is fixed to the other side switches the mode, so the
/// palette clicked is the one shown.
pub fn choose(change: &crate::widgets::kit::api::ThemeChoice, settings: &ThemeSettings) -> Result<(), String> {
    use crate::widgets::kit::api::ThemeChoice;
    let mut next = choice();
    match change {
        ThemeChoice::Reset => next = Choice::default(),
        ThemeChoice::Mode(mode) => next.mode = Some(parse_mode(mode).ok_or_else(|| format!("unknown mode `{mode}`: dark or light"))?),
        ThemeChoice::Palette(name) => {
            if name != "wallpaper" && palettes::is_dark(name).is_none() {
                return Err(format!("no palette named `{name}`, see `rashell theme list`"));
            }
            let mode = next.mode.or(settings.mode);
            let exact = palettes::PALETTES.iter().find(|p| p.name == name);
            if let (Some(palette), Some(ThemeMode::Dark | ThemeMode::Light)) = (exact, mode) {
                next.mode = Some(if palette.dark { ThemeMode::Dark } else { ThemeMode::Light });
            }
            next.palette = Some(name.clone());
        }
    }
    // an explicit mode ends the dark-mode toggle's
    if matches!(change, ThemeChoice::Mode(_) | ThemeChoice::Reset) {
        *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    let file = choice_file();
    let written = if next == Choice::default() { std::fs::remove_file(&file).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }) } else { std::fs::write(&file, next.to_text()) };
    written.map_err(|e| format!("{}: {e}", file.display()))?;
    *CHOICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(next);
    Ok(())
}

/// The palettes for the shell's `Shell` topic, the wallpaper's last.
pub fn palette_list() -> Vec<crate::widgets::kit::api::PaletteInfo> {
    // bg, fg, accent, red, green, yellow, blue, magenta, cyan
    let pick = |c: &palettes::Colors| vec![c[0], c[2], c[5], c[6], c[7], c[8], c[9], c[10], c[11]];
    let mut list: Vec<_> = palettes::PALETTES
        .iter()
        .map(|p| crate::widgets::kit::api::PaletteInfo { name: p.name.into(), family: p.family.into(), dark: p.dark, colors: pick(&p.colors) })
        .collect();
    let generated = *GENERATED.lock().unwrap_or_else(|e| e.into_inner());
    list.push(crate::widgets::kit::api::PaletteInfo { name: "wallpaper".into(), family: "generated".into(), dark: true, colors: generated.map(|(d, _)| pick(&d)).unwrap_or_default() });
    list
}

/// The palette and mode in effect, for the `Shell` topic.
pub fn current(settings: &ThemeSettings) -> (String, String) {
    let settings = choice().apply(settings);
    (settings.palette.unwrap_or_else(|| "gruvbox".into()), settings.mode.map(mode_name).unwrap_or_default().to_string())
}

/// Dark or light from now on, until the next start.
pub fn set_dark(dark: bool) {
    *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(dark);
}

/// Sets the palettes generated from the wallpaper.
pub fn set_generated(palettes: Option<(palettes::Colors, palettes::Colors)>) {
    *GENERATED.lock().unwrap_or_else(|e| e.into_inner()) = palettes;
}

/// Whether the palette named in the settings is a dark one.
fn named_dark(settings: &ThemeSettings) -> bool {
    match settings.palette.as_deref() {
        Some("wallpaper") | None => true,
        Some(name) => palettes::is_dark(name).unwrap_or(true),
    }
}

/// What the mode set (or the palette) says: dark or not.
pub fn mode_dark(settings: &ThemeSettings) -> bool {
    match settings.mode {
        Some(ThemeMode::Dark) => true,
        Some(ThemeMode::Light) => false,
        None => named_dark(settings),
    }
}
fn rgb(value: u32) -> Color {
    Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

/// The theme of a palette's colors.
pub fn from_colors(colors: &palettes::Colors, dark: bool) -> Theme {
    let c = colors.map(rgb);
    Theme {
        bg: c[0],
        surface: c[1],
        fg: c[2],
        dim: c[3],
        border: c[4],
        accent: c[5],
        red: c[6],
        green: c[7],
        yellow: c[8],
        blue: c[9],
        magenta: c[10],
        cyan: c[11],
        dark,
        ..Theme::default()
    }
}

/// The theme for dark or light mode, before overrides.
fn palette_theme(settings: &ThemeSettings, dark: bool) -> Theme {
    let wanted = if dark { settings.dark.as_deref() } else { settings.light.as_deref() };
    let name = wanted.or(settings.palette.as_deref()).unwrap_or("gruvbox");
    if name == "wallpaper" {
        if let Some((d, l)) = *GENERATED.lock().unwrap_or_else(|e| e.into_inner()) {
            return from_colors(if dark { &d } else { &l }, dark);
        }
        // not generated yet: the default until it is
        return palette_theme(&ThemeSettings { palette: None, dark: None, light: None, ..settings.clone() }, dark);
    }
    match palettes::find(name, dark) {
        Some(p) => from_colors(&p.colors, p.dark),
        None => {
            crate::core::log::warn!("no palette named `{name}`, see `rashell theme list`");
            from_colors(&palettes::find("gruvbox", dark).map(|p| p.colors).unwrap_or_default(), dark)
        }
    }
}

/// The theme for dark or light mode, with the colors set in `[theme]`.
pub fn resolve_for(settings: &ThemeSettings, dark: bool) -> Theme {
    let mut theme = palette_theme(settings, dark);
    let s = settings;
    for (slot, value) in [
        (&mut theme.bg, s.bg),
        (&mut theme.surface, s.surface),
        (&mut theme.fg, s.fg),
        (&mut theme.dim, s.dim),
        (&mut theme.border, s.border),
        (&mut theme.accent, s.accent),
        (&mut theme.red, s.red),
        (&mut theme.green, s.green),
        (&mut theme.yellow, s.yellow),
        (&mut theme.blue, s.blue),
        (&mut theme.magenta, s.magenta),
        (&mut theme.cyan, s.cyan),
    ] {
        if let Some(color) = value {
            *slot = color;
        }
    }
    theme.borders = settings.borders;
    theme
}

/// The theme now: the mode, or the dark-mode toggle's choice.
pub fn resolve(settings: &ThemeSettings) -> Theme {
    let settings = &choice().apply(settings);
    let chosen = *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
    resolve_for(settings, chosen.unwrap_or_else(|| mode_dark(settings)))
}

/// Whether a palette comes from the wallpaper.
fn uses_wallpaper(settings: &ThemeSettings) -> bool {
    [&settings.palette, &settings.dark, &settings.light].iter().any(|p| p.as_deref() == Some("wallpaper"))
}

/// Palettes from a wallpaper: its picture, or a frame of its scene.
pub fn wallpaper_palettes(name: &str) -> Option<(palettes::Colors, palettes::Colors)> {
    match crate::wallpaper::picture(name) {
        Some(path) => generate::from_image(&path).map_err(|e| crate::core::log::warn!("no palette from {}: {e}", path.display())).ok(),
        None => crate::wallpaper::sample(name).map(|frame| generate::from_buffer(&frame)),
    }
}

/// Keeps the theme current: re-resolves it every few seconds (the toggle,
/// a new wallpaper palette) and publishes changes as a new
/// configuration; follows with GNOME's `color-scheme` and the templates.
pub fn run(bus: &Bus) {
    let mut last: Option<Theme> = None;
    // the wallpaper the generated palettes come from, and its file's age
    let mut generated_for: Option<(String, Option<std::time::SystemTime>)> = None;
    while !bus.stopping() {
        let config = bus.config().get();
        if uses_wallpaper(&choice().apply(&config.theme_settings)) {
            let name = crate::wallpaper::selected(&config);
            let picture = crate::wallpaper::picture(&name);
            let key = (name.clone(), picture.as_ref().and_then(|p| std::fs::metadata(p).ok()?.modified().ok()));
            if generated_for.as_ref() != Some(&key) {
                generated_for = Some(key);
                set_generated(wallpaper_palettes(&name));
            }
        }
        let theme = resolve(&config.theme_settings);
        if theme != config.theme {
            crate::core::log::info!("switching to the {} theme", if theme.dark { "dark" } else { "light" });
            let mut next = (*config).clone();
            next.theme = theme;
            bus.config().set(next);
        }
        if last != Some(theme) {
            let settings = choice().apply(&config.theme_settings);
            if settings.gnome.unwrap_or(false)
                && last.is_none_or(|l| l.dark != theme.dark)
                && let Err(e) = crate::services::set_color_scheme(theme.dark)
            {
                crate::core::log::debug!("color-scheme: {e}");
            }
            last = Some(theme);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_mode_or_the_palettes_own() {
        let mut s = ThemeSettings { palette: Some("catppuccin".into()), ..Default::default() };
        assert!(mode_dark(&s));
        s.palette = Some("catppuccin-latte".into());
        // the palette's own mode when none is set
        assert!(!mode_dark(&s));
        s.mode = Some(ThemeMode::Dark);
        assert!(mode_dark(&s));
    }

    #[test]
    fn a_choice_goes_over_the_configuration() {
        let configured = ThemeSettings { palette: Some("nord".into()), dark: Some("dracula".into()), mode: Some(ThemeMode::Dark), ..Default::default() };
        let choice = Choice { palette: Some("catppuccin-latte".into()), mode: Some(ThemeMode::Light) };
        let applied = choice.apply(&configured);
        assert_eq!((applied.palette.as_deref(), applied.dark.as_deref(), applied.mode), (Some("catppuccin-latte"), None, Some(ThemeMode::Light)));
        assert_eq!(resolve_for(&applied, false).bg, Color::Rgb(0xef, 0xf1, 0xf5));
        // saved and read back
        assert_eq!(Choice::parse(&choice.to_text()), choice);
        assert_eq!(Choice::parse("mode = \"sideways\"\n"), Choice::default());
        assert_eq!(Choice::default().apply(&configured).palette.as_deref(), Some("nord"));
        let list = palette_list();
        assert!(list.iter().any(|p| p.name == "nord" && p.colors.len() == 9) && list.last().is_some_and(|p| p.name == "wallpaper"));
    }

    #[test]
    fn palettes_follow_the_mode_and_overrides_win() {
        let s = ThemeSettings { palette: Some("catppuccin-mocha".into()), red: Some(Color::Rgb(1, 2, 3)), ..Default::default() };
        let dark = resolve_for(&s, true);
        let light = resolve_for(&s, false);
        assert_eq!(dark.bg, Color::Rgb(0x1e, 0x1e, 0x2e));
        assert_eq!(light.bg, Color::Rgb(0xef, 0xf1, 0xf5));
        assert!(dark.dark && !light.dark);
        assert_eq!((dark.red, light.red), (Color::Rgb(1, 2, 3), Color::Rgb(1, 2, 3)));
        // separate palettes per mode
        let pair = ThemeSettings { dark: Some("nord".into()), light: Some("solarized-light".into()), ..Default::default() };
        assert_eq!(resolve_for(&pair, true).bg, Color::Rgb(0x2e, 0x34, 0x40));
        assert_eq!(resolve_for(&pair, false).bg, Color::Rgb(0xfd, 0xf6, 0xe3));
        // the default stays gruvbox dark
        assert_eq!(resolve_for(&ThemeSettings::default(), true), Theme::default());
    }
}
