//! Theming: turns `[theme]` (a palette, a mode, colors replacing the
//! palette's) into the [`Theme`] every component draws with.
//!
//! - Palettes are built in ([`palettes`]), or generated from the wallpaper.
//! - Dark or light is fixed, or `auto`: by the time of day or by the sun
//!   ([`sun`]). The dark-mode toggle overrides it until the next change.
//! - A daemon thread ([`run`]) re-resolves the theme as time passes and
//!   publishes it as a configuration change, syncs GNOME's `color-scheme`,
//!   and writes the app templates ([`templates`]).
//! - A palette or mode chosen in the shell (the control center's theme tab)
//!   is a [`Choice`], kept in the state directory: it goes over `[theme]`
//!   until reset, like a wallpaper picked with `rashell wallpaper set`.

pub mod generate;
pub mod looks;
pub mod palettes;
pub mod templates;

use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, Local, Timelike};
use ratatui::style::Color;

use crate::widgets::kit::sun;

use crate::core::bus::Bus;
use crate::core::config::{Schedule, Theme, ThemeMode, ThemeSettings};

/// The dark-mode toggle's choice, and the scheduled mode it was made in:
/// it holds until the schedule changes its mind.
static OVERRIDE: Mutex<Option<(bool, Option<bool>)>> = Mutex::new(None);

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
        ThemeMode::Auto => "auto",
    }
}

fn parse_mode(name: &str) -> Option<ThemeMode> {
    match name.trim() {
        "dark" => Some(ThemeMode::Dark),
        "light" => Some(ThemeMode::Light),
        "auto" => Some(ThemeMode::Auto),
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
        ThemeChoice::Mode(mode) => next.mode = Some(parse_mode(mode).ok_or_else(|| format!("unknown mode `{mode}`: dark, light or auto"))?),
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

/// Dark or light from now on, until the schedule switches.
pub fn set_dark(dark: bool) {
    *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some((dark, None));
}

/// Sets the palettes generated from the wallpaper.
pub fn set_generated(palettes: Option<(palettes::Colors, palettes::Colors)>) {
    *GENERATED.lock().unwrap_or_else(|e| e.into_inner()) = palettes;
}

/// Minutes since midnight of `HH:MM`.
fn minutes(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether the palette named in the settings is a dark one.
fn named_dark(settings: &ThemeSettings) -> bool {
    match settings.palette.as_deref() {
        Some("wallpaper") | None => true,
        Some(name) => palettes::is_dark(name).unwrap_or(true),
    }
}

/// What the schedule (or the fixed mode) says: dark or not.
pub fn scheduled_dark(settings: &ThemeSettings, now: chrono::DateTime<Local>) -> bool {
    match settings.mode {
        Some(ThemeMode::Dark) => true,
        Some(ThemeMode::Light) => false,
        None => named_dark(settings),
        Some(ThemeMode::Auto) => match settings.schedule {
            Schedule::Time => {
                let day = settings.day.as_deref().and_then(minutes).unwrap_or(7 * 60);
                let night = settings.night.as_deref().and_then(minutes).unwrap_or(19 * 60);
                let m = now.hour() * 60 + now.minute();
                let light = if day <= night { m >= day && m < night } else { m >= day || m < night };
                !light
            }
            Schedule::Sun => {
                let utc = now.with_timezone(&chrono::Utc);
                let minute = f64::from(utc.hour() * 60 + utc.minute());
                // the theme's own coordinates, else `[location]`
                let (lat, lon) = match (settings.latitude, settings.longitude) {
                    (0.0, 0.0) => crate::location::current().map_or((0.0, 0.0), |p| (p.latitude, p.longitude)),
                    own => own,
                };
                !sun::is_day(utc.ordinal(), minute, lat, lon)
            }
        },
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

/// Dark or not: the dark-mode toggle's choice while it holds (`chosen`),
/// else the schedule. With `track`, a new choice remembers the schedule it
/// was made in and an outdated one is forgotten.
fn choose_dark(chosen: &mut Option<(bool, Option<bool>)>, scheduled: bool, track: bool) -> bool {
    match *chosen {
        Some((dark, None)) => {
            if track {
                *chosen = Some((dark, Some(scheduled)));
            }
            dark
        }
        Some((dark, Some(seen))) if seen == scheduled => dark,
        // the schedule moved on: the toggle's choice ends
        Some(_) => {
            if track {
                *chosen = None;
            }
            scheduled
        }
        None => scheduled,
    }
}

/// The theme now: the schedule, or the dark-mode toggle while it holds.
/// Changes nothing, so parsing a configuration has no side effect.
pub fn resolve(settings: &ThemeSettings) -> Theme {
    let settings = &choice().apply(settings);
    let scheduled = scheduled_dark(settings, Local::now());
    let mut chosen = *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
    resolve_for(settings, choose_dark(&mut chosen, scheduled, false))
}

/// [`resolve`], keeping the toggle's state: for the theme thread only.
fn resolve_tracking(settings: &ThemeSettings) -> Theme {
    let settings = &choice().apply(settings);
    let scheduled = scheduled_dark(settings, Local::now());
    let dark = choose_dark(&mut OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()), scheduled, true);
    resolve_for(settings, dark)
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

/// `[theme]` lines for colors, to paste into the configuration.
pub fn to_toml(theme: &Theme) -> String {
    let hex = |c: Color| match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        _ => "#000000".into(),
    };
    [
        ("bg", theme.bg),
        ("surface", theme.surface),
        ("fg", theme.fg),
        ("dim", theme.dim),
        ("border", theme.border),
        ("accent", theme.accent),
        ("red", theme.red),
        ("green", theme.green),
        ("yellow", theme.yellow),
        ("blue", theme.blue),
        ("magenta", theme.magenta),
        ("cyan", theme.cyan),
    ]
    .iter()
    .map(|(name, color)| format!("{name} = \"{}\"\n", hex(*color)))
    .collect()
}

/// `rashell theme list|show|templates|generate <wallpaper>`.
pub fn command(args: &[String]) -> Result<(), String> {
    let config = crate::core::config::Config::load();
    match args.first().map(String::as_str) {
        Some("list") | None => {
            let current = config.theme_settings.palette.clone().unwrap_or_else(|| "gruvbox".into());
            for p in palettes::PALETTES {
                let mark = if p.name == current || p.family == current { "*" } else { " " };
                println!("{mark} {:<22} {:<12} {}", p.name, p.family, if p.dark { "dark" } else { "light" });
            }
            println!("  wallpaper              generated from the wallpaper");
            Ok(())
        }
        Some("show") => {
            println!("# {} theme in use", if config.theme.dark { "dark" } else { "light" });
            print!("{}", to_toml(&config.theme));
            Ok(())
        }
        Some("templates") => {
            for (name, output, reload, _) in templates::BUNDLED {
                println!("{name:<10} {output}{}", reload.map(|r| format!("  (then `{r}`)")).unwrap_or_default());
            }
            Ok(())
        }
        Some("generate") => {
            let name = args.get(1).cloned().unwrap_or_else(|| crate::wallpaper::selected(&config));
            let (dark, light) = wallpaper_palettes(&name).ok_or_else(|| format!("no wallpaper or picture `{name}`"))?;
            println!("# dark, from {name}\n{}", to_toml(&from_colors(&dark, true)));
            println!("# light, from {name}\n{}", to_toml(&from_colors(&light, false)));
            Ok(())
        }
        Some(other) => Err(format!("unknown theme command `{other}`, see `rashell help`")),
    }
}

/// Keeps the theme current: re-resolves it every few seconds (auto mode,
/// the toggle, a new wallpaper palette) and publishes changes as a new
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
        let theme = resolve_tracking(&config.theme_settings);
        if theme != config.theme {
            crate::core::log::info!("switching to the {} theme", if theme.dark { "dark" } else { "light" });
            let mut next = (*config).clone();
            next.theme = theme;
            bus.config().set(next);
        }
        if last != Some(theme) {
            let settings = choice().apply(&config.theme_settings);
            if settings.gnome.unwrap_or(settings.mode == Some(ThemeMode::Auto))
                && last.is_none_or(|l| l.dark != theme.dark)
                && let Err(e) = crate::services::set_color_scheme(theme.dark)
            {
                crate::core::log::debug!("color-scheme: {e}");
            }
            templates::write_all(&config.theme_settings.templates, &theme);
            last = Some(theme);
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32) -> chrono::DateTime<Local> {
        Local.with_ymd_and_hms(2026, 6, 21, hour, 0, 0).single().expect("a valid local time")
    }

    #[test]
    fn modes_and_schedules() {
        let mut s = ThemeSettings { palette: Some("catppuccin".into()), ..Default::default() };
        assert!(scheduled_dark(&s, at(12)));
        s.palette = Some("catppuccin-latte".into());
        // the palette's own mode when none is set
        assert!(!scheduled_dark(&s, at(12)));
        s.mode = Some(ThemeMode::Auto);
        assert!(!scheduled_dark(&s, at(12)) && scheduled_dark(&s, at(22)) && scheduled_dark(&s, at(5)));
        s.day = Some("09:00".into());
        assert!(scheduled_dark(&s, at(8)));
        // by the sun: whatever the hour, it answers (the maths are tested in `sun`)
        s.schedule = Schedule::Sun;
        (s.latitude, s.longitude) = (48.85, 2.35);
        let _ = scheduled_dark(&s, at(12));
    }

    #[test]
    fn the_toggle_holds_until_the_schedule_moves() {
        // made in daytime: tracking remembers that
        let mut chosen = Some((true, None));
        assert!(choose_dark(&mut chosen.clone(), false, false));
        assert_eq!(chosen, Some((true, None)), "a plain resolve changes nothing");
        assert!(choose_dark(&mut chosen, false, true));
        assert_eq!(chosen, Some((true, Some(false))));
        // still day: it holds; night came: it ends
        assert!(choose_dark(&mut chosen, false, true));
        assert!(choose_dark(&mut chosen, true, true));
        assert_eq!(chosen, None);
        let mut chosen = Some((false, Some(false)));
        assert!(choose_dark(&mut chosen, true, false));
        assert_eq!(chosen, Some((false, Some(false))));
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
