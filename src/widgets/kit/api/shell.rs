//! The shell itself: launcher, popups, wallpaper, session.

use serde::{Deserialize, Serialize};

/// State of the shell.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Shell {
    /// Version of rashell.
    pub version: String,
    /// The selected wallpaper.
    pub wallpaper: String,
    /// Every wallpaper name.
    pub wallpapers: Vec<String>,
    /// The folder of pictures chosen in the shell (`~/…`), empty when none,
    /// and its pictures (full paths, sorted).
    pub wallpaper_folder: String,
    pub pictures: Vec<String>,
    /// The user's name and host, for greetings.
    pub user: String,
    pub host: String,
    /// The session is kept awake.
    pub caffeine: bool,
    /// When caffeine ends (unix seconds), `None` while it holds until turned off.
    pub caffeine_until: Option<i64>,
    /// Night light's colour temperature while it is on.
    pub night_light: Option<u32>,
    /// Applications are asked to use dark themes.
    pub dark: bool,
    /// Where the user is (`[location]`), for weather and the sun.
    pub location: Option<Place>,
    /// The palettes to choose from, and the one in use (a palette or family
    /// name, `wallpaper` for colors from the wallpaper).
    pub palettes: Vec<PaletteInfo>,
    pub palette: String,
    /// `dark`, `light`, `auto`, or empty for the palette's own.
    pub theme_mode: String,
    /// The theme was chosen in the shell (`ShellAction::Theme`) rather than
    /// set in the configuration.
    pub theme_chosen: bool,
}

/// A palette: its name, family, whether it is dark, and its colors as
/// `0xrrggbb`: bg, fg, accent, red, green, yellow, blue, magenta, cyan.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PaletteInfo {
    pub name: String,
    pub family: String,
    pub dark: bool,
    pub colors: Vec<u32>,
}

/// A change of theme made in the shell, kept across restarts until reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeChoice {
    /// A palette or family by name, or `wallpaper`.
    Palette(String),
    /// `dark`, `light` or `auto` (by the configured schedule).
    Mode(String),
    /// Back to the configuration's `[theme]`.
    Reset,
}

/// A place: its name and coordinates.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

/// Ends or pauses the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Session {
    Lock,
    Logout,
    Suspend,
    Hibernate,
    Reboot,
    Poweroff,
}

/// Shell actions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ShellAction {
    /// Toggle (`None`), open or close the launcher.
    Launcher(Option<bool>),
    /// Asks another widget to open its popup (like `rashell popup <name>`).
    Activate(String),
    Session(Session),
    /// Reload the shell's configuration file.
    Reload,
    /// `set <name>`, `next` or `prev`.
    Wallpaper(String),
    /// Turns the monitors off until the next input.
    PowerOffMonitors,
    /// Opens (or closes) the wallpaper picker.
    WallpaperPicker,
    /// Keeps the session from idling (blanking, locking) while on.
    Caffeine(bool),
    /// Keeps the session awake for that many minutes.
    CaffeineFor(u32),
    /// Dims the screens below their lowest brightness, in percent (0 for off).
    Dim(u8),
    /// Tints the screens to a colour temperature in kelvin, `None` for off.
    NightLight(Option<u32>),
    /// Asks applications for dark (`true`) or light themes.
    ColorScheme { dark: bool },
    /// `area` (interactive), `screen` or `window`.
    Screenshot(String),
    /// Lets the user click a pixel; answers `Reply::Message("#rrggbb")`.
    PickColor,
    /// A short on-screen message (not a notification); a level when it
    /// ends in a percentage, e.g. `"volume 40%"`.
    Toast(String),
    /// Changes the shell's palette or dark/light mode.
    Theme(ThemeChoice),
    /// Chooses the folder of pictures offered as wallpapers (`~/…`); empty
    /// forgets it.
    WallpaperFolder(String),
}
