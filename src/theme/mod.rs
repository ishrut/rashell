//! Theming: turns `[theme]` (a palette, a mode, colors replacing the
//! palette's) into the [`Theme`] every component draws with.
//!
//! - Palettes are built in ([`palettes`]), or generated from the wallpaper.
//! - Dark or light is fixed, or `auto`: by the time of day or by the sun
//!   ([`sun`]). The dark-mode toggle overrides it until the next change.
//! - A daemon thread ([`run`]) re-resolves the theme as time passes and
//!   publishes it as a configuration change, syncs GNOME's `color-scheme`,
//!   and writes the app templates ([`templates`]).

pub mod generate;
pub mod looks;
pub mod palettes;
pub mod templates;

use std::sync::Mutex;
use std::time::Duration;

use chrono::{Datelike, Local, Timelike};
use ratatui::style::Color;

use rashell_widget::sun;

use crate::bus::Bus;
use crate::config::{Schedule, Theme, ThemeMode, ThemeSettings};

/// The dark-mode toggle's choice, and the scheduled mode it was made in:
/// it holds until the schedule changes its mind.
static OVERRIDE: Mutex<Option<(bool, Option<bool>)>> = Mutex::new(None);

/// Palettes generated from the wallpaper: (dark, light).
static GENERATED: Mutex<Option<(palettes::Colors, palettes::Colors)>> = Mutex::new(None);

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
            crate::log::warn!("no palette named `{name}`, see `rashell theme list`");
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
    let scheduled = scheduled_dark(settings, Local::now());
    let mut chosen = *OVERRIDE.lock().unwrap_or_else(|e| e.into_inner());
    resolve_for(settings, choose_dark(&mut chosen, scheduled, false))
}

/// [`resolve`], keeping the toggle's state: for the theme thread only.
fn resolve_tracking(settings: &ThemeSettings) -> Theme {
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
        Some(path) => generate::from_image(&path).map_err(|e| crate::log::warn!("no palette from {}: {e}", path.display())).ok(),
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
    let config = crate::config::Config::load();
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
        if uses_wallpaper(&config.theme_settings) {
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
            crate::log::info!("switching to the {} theme", if theme.dark { "dark" } else { "light" });
            let mut next = (*config).clone();
            next.theme = theme;
            bus.config().set(next);
        }
        if last != Some(theme) {
            if config.theme_settings.gnome.unwrap_or(config.theme_settings.mode == Some(ThemeMode::Auto))
                && last.is_none_or(|l| l.dark != theme.dark)
                && let Err(e) = crate::services::set_color_scheme(theme.dark)
            {
                crate::log::debug!("color-scheme: {e}");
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
