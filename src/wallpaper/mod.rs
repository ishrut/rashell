//! ASCII art wallpapers on the background layer.
//!
//! The wallpaper shown is stored in `$XDG_STATE_HOME/rashell/wallpaper`.
//! `rashell wallpaper set <name>` changes it through the daemon, or writes
//! the file directly when no daemon runs; running wallpapers follow the file.
//! `[output.<name>] wallpaper = ...` overrides it per output. Text files in
//! `~/.config/rashell/wallpapers/` are available as static wallpapers too,
//! and so are pictures there (PNG, JPEG, SVG) or anywhere, by path.
//!
//! Animations run at `wallpaper.fps` and pause while the compositor reports
//! the surface hidden (covered by fullscreen windows, outputs off).

mod art;
pub mod image;
mod scenes;

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use raclettui::{Anchor, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::config::{self, Config, Theme};
use crate::daemon::Instance;
use crate::ui;

pub trait Scene {
    /// Static scenes are drawn once and then only when the screen changes.
    fn animated(&self) -> bool {
        true
    }
    /// The size of a cell in pixels, for scenes drawing pictures.
    fn set_cell_size(&mut self, _cell: (u32, u32)) {}
    /// Draws the scene at `t` seconds since it started.
    fn draw(&mut self, buf: &mut Buffer, area: Rect, t: f32, theme: &Theme);
}

/// `(name, description)` of the built in wallpapers.
pub const BUILTIN: [(&str, &str); 14] = [
    ("matrix", "digital rain (animated)"),
    ("starfield", "warp through the stars (animated)"),
    ("fire", "the doom fire (animated)"),
    ("plasma", "demoscene plasma (animated)"),
    ("life", "conway's game of life (animated)"),
    ("pipes", "the classic pipes screensaver (animated)"),
    ("aquarium", "fish, bubbles and seaweed (animated)"),
    ("city", "night skyline with blinking windows (animated)"),
    ("peaks", "mountain ridges under falling snow (animated)"),
    ("waves", "sunset over the ocean (animated)"),
    ("raclette", "melting raclette, of course (animated)"),
    ("ferris", "ferris the crab"),
    ("logo", "the rashell logo"),
    ("nixos", "the nixos snowflake"),
];

fn custom_dir() -> PathBuf {
    config::config_dir().join("wallpapers")
}

/// Names of the wallpapers in the custom directory.
fn custom() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(custom_dir()) else { return Vec::new() };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            // pictures by their file name, text art by its stem
            if image::is_image(&path) {
                return Some(path.file_name()?.to_string_lossy().into_owned());
            }
            if path.extension()? != "txt" {
                return None;
            }
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

pub fn all_names() -> Vec<String> {
    BUILTIN.iter().map(|(n, _)| n.to_string()).chain(custom()).collect()
}

fn make(name: &str) -> Option<Box<dyn Scene>> {
    if let Some(scene) = scenes::make(name).or_else(|| art::make(name)) {
        return Some(scene);
    }
    if let Some(path) = picture(name) {
        return match image::ImageScene::load(&path) {
            Ok(scene) => Some(Box::new(scene)),
            Err(e) => {
                crate::log::warn!("{e}");
                None
            }
        };
    }
    let text = std::fs::read_to_string(custom_dir().join(format!("{name}.txt"))).ok()?;
    Some(Box::new(art::Art::custom(text)))
}

/// The picture of an image wallpaper, `None` for scenes and art.
pub fn picture(name: &str) -> Option<PathBuf> {
    image::path_of(name, &custom_dir())
}

/// A frame of a scene, to take colors from: drawn with the default theme at
/// a few seconds, so animations have started.
pub fn sample(name: &str) -> Option<Buffer> {
    let mut scene = scenes::make(name).or_else(|| art::make(name))?;
    let area = Rect::new(0, 0, 160, 48);
    let mut buf = Buffer::empty(area);
    let theme = Theme::default();
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    for step in 0..30 {
        scene.draw(&mut buf, area, step as f32 * 0.1, &theme);
    }
    Some(buf)
}

fn state_file() -> PathBuf {
    config::state_dir().join("wallpaper")
}

/// The wallpaper picked with `rashell wallpaper set`, or the configured one.
pub fn selected(config: &Config) -> String {
    std::fs::read_to_string(state_file())
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| config.wallpaper.name.clone())
}

fn modified() -> Option<SystemTime> {
    std::fs::metadata(state_file()).and_then(|m| m.modified()).ok()
}

/// `rashell wallpaper list|set|next|prev`.
pub fn command(config: &Config, args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            let current = selected(config);
            for (name, description) in BUILTIN {
                let mark = if name == current { "*" } else { " " };
                println!("{mark} {name:<10} {description}");
            }
            for name in custom() {
                let mark = if name == current { "*" } else { " " };
                let file = if picture(&name).is_some() { custom_dir().join(&name) } else { custom_dir().join(format!("{name}.txt")) };
                println!("{mark} {name:<10} custom, {}", file.display());
            }
            if picture(&current).is_some() && !custom().contains(&current) {
                println!("* {current}");
            }
            Ok(())
        }
        Some(action @ ("set" | "next" | "prev")) => {
            let name = select(config, action, args.get(1).map(String::as_str))?;
            println!("{name}");
            Ok(())
        }
        Some(other) => Err(format!("unknown wallpaper command `{other}`, see `rashell help`")),
        None => Err("usage: rashell wallpaper list|set <name>|next|prev".into()),
    }
}

/// Changes the selected wallpaper: `set` to `name`, or the `next` / `prev`
/// one. Returns the new selection. Running wallpapers pick it up from the
/// state file.
pub fn select(config: &Config, action: &str, name: Option<&str>) -> Result<String, String> {
    let names = all_names();
    let new = match action {
        "set" => {
            let name = name.ok_or("usage: wallpaper set <name>")?;
            if !names.iter().any(|n| n == name) && picture(name).is_none() {
                return Err(format!("unknown wallpaper `{name}`, see `rashell wallpaper list` (or give a picture's path)"));
            }
            // pictures by absolute path, so they work from anywhere
            match picture(name) {
                Some(path) if name.starts_with('~') || name.starts_with('/') => path.to_string_lossy().into_owned(),
                _ => name.to_string(),
            }
        }
        "next" | "prev" => {
            let current = names.iter().position(|n| *n == selected(config)).unwrap_or(0);
            let len = names.len();
            let next = if action == "next" { (current + 1) % len } else { (current + len - 1) % len };
            names[next].clone()
        }
        other => return Err(format!("unknown wallpaper command `{other}`")),
    };
    std::fs::write(state_file(), &new).map_err(|e| e.to_string())?;
    Ok(new)
}

/// The wallpaper an output shows: its override, or the selection.
/// `None` when the output has no wallpaper (`wallpaper = "none"`).
pub fn for_output(config: &Config, output: Option<&str>) -> Option<String> {
    match config.output(output).wallpaper {
        Some(name) if name == "none" => None,
        Some(name) => Some(name),
        None => Some(selected(config)),
    }
}

/// Shows the wallpaper on the instance's output, following changes of the
/// selection, until the instance's lifetime is over.
pub fn run(instance: &Instance) -> Result<(), String> {
    let config = &*instance.config;
    let font_size = config.wallpaper.font_size.unwrap_or(config.font_size);
    let builder = instance
        .builder("rashell-wallpaper", font_size)
        .set_layer(Layer::Background)
        .set_anchor(Anchor::Top)
        .set_anchor(Anchor::Bottom)
        .set_anchor(Anchor::Left)
        .set_anchor(Anchor::Right)
        .set_exclusive_zone(-1)
        .set_bg_alpha(1.0)
        // most cells of a scene stay the same between frames
        .set_incremental_rendering(true);
    let (mut term, events) = ui::open(builder).map_err(|e| e.to_string())?;
    let mut pointer = ui::Pointer::default();

    let theme = config.theme;
    let output = instance.output.as_deref();
    let period = Duration::from_secs_f32(1.0 / config.wallpaper.fps.clamp(1, 60) as f32);
    let mut current = for_output(config, output).unwrap_or_default();
    let mut scene = make(&current).unwrap_or_else(|| make("matrix").expect("builtin wallpaper"));
    let mut stamp = modified();
    let mut bus_version = instance.life.bus.wallpaper_version();
    let mut start = Instant::now();
    let mut last_draw: Option<Instant> = None;
    let mut last_check = Instant::now();

    while !instance.life.over() {
        let frame_start = Instant::now();
        let bus_changed = instance.life.bus.wallpaper_version() != bus_version;
        if bus_changed || last_check.elapsed() >= Duration::from_millis(500) {
            last_check = Instant::now();
            bus_version = instance.life.bus.wallpaper_version();
            let new_stamp = modified();
            if bus_changed || new_stamp != stamp {
                stamp = new_stamp;
                let name = for_output(config, output).unwrap_or_default();
                if name != current
                    && let Some(new) = make(&name)
                {
                    crate::log::info!("showing {name}");
                    scene = new;
                    current = name;
                    start = Instant::now();
                    last_draw = None;
                    term.clear().map_err(|e| e.to_string())?;
                }
            }
        }

        // static scenes are redrawn rarely, to pick up output size changes
        let due = scene.animated() || last_draw.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        if due {
            let t = start.elapsed().as_secs_f32();
            scene.set_cell_size(term.backend().cell_size());
            term.draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
                buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                render(scene.as_mut(), buf, area, t, &theme);
            })
            .map_err(|e| e.to_string())?;
            last_draw = Some(Instant::now());
        }

        // the next frame, later when nothing is animated or nobody sees it
        let hidden = term.backend().is_hidden();
        let period = if !scene.animated() || hidden { Duration::from_millis(500) } else { period };
        let wait = period.saturating_sub(frame_start.elapsed());
        for input in pointer.wait(&events, wait)? {
            match input {
                ui::Input::Closed => return Err("the compositor closed the wallpaper".into()),
                ui::Input::Resize => last_draw = None,
                _ => {}
            }
        }
    }
    Ok(())
}

/// Draws a scene, skipping empty areas that no scene has to handle.
fn render(scene: &mut dyn Scene, buf: &mut Buffer, area: Rect, t: f32, theme: &Theme) {
    if area.is_empty() {
        return;
    }
    scene.draw(buf, area, t, theme);
}

/// A small xorshift generator, plenty for visual noise.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1) ^ 0x9e37_79b9_7f4a_7c15)
    }

    pub fn seeded() -> Self {
        let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1);
        Self::new(nanos)
    }

    pub fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Uniform in `0..n`.
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 { 0 } else { self.next() % n }
    }

    /// Uniform in `0.0..1.0`.
    pub fn float(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    pub fn chance(&mut self, p: f32) -> bool {
        self.float() < p
    }
}

/// Linear interpolation between two rgb colors.
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let rgb = |c: Color| match c {
        Color::Rgb(r, g, b) => (r as f32, g as f32, b as f32),
        _ => (128.0, 128.0, 128.0),
    };
    let (a, b, t) = (rgb(a), rgb(b), t.clamp(0.0, 1.0));
    Color::Rgb(
        (a.0 + (b.0 - a.0) * t) as u8,
        (a.1 + (b.1 - a.1) * t) as u8,
        (a.2 + (b.2 - a.2) * t) as u8,
    )
}

/// Sets a cell if it is inside `area`.
pub fn put(buf: &mut Buffer, area: Rect, x: i32, y: i32, ch: char, fg: Color) {
    if x < area.x as i32 || y < area.y as i32 || x >= area.right() as i32 || y >= area.bottom() as i32 {
        return;
    }
    let cell = &mut buf[(x as u16, y as u16)];
    cell.set_char(ch);
    cell.set_fg(fg);
}

/// Sets a cell's character, foreground and background if it is inside `area`.
pub fn put_bg(buf: &mut Buffer, area: Rect, x: i32, y: i32, ch: char, fg: Color, bg: Color) {
    put(buf, area, x, y, ch, fg);
    if x >= area.x as i32 && y >= area.y as i32 && x < area.right() as i32 && y < area.bottom() as i32 {
        buf[(x as u16, y as u16)].set_bg(bg);
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Renders a buffer with raclettui's offscreen renderer into a PNG,
    /// for looking at scenes without a compositor. Does nothing without a GPU.
    pub fn write_png(buf: &Buffer, path: &std::path::Path) {
        let builder = raclettui::WindowBuilder::new().set_font_size(14.0);
        match raclettui::offscreen::Offscreen::new(&builder).and_then(|mut o| o.render(buf)) {
            Ok(image) => {
                let _ = image.save_png(path);
            }
            Err(e) => eprintln!("no preview of {}: {e}", path.display()),
        }
    }

    /// Runs every scene for a few simulated seconds at several sizes,
    /// including degenerate ones. Set `RASHELL_PREVIEW_DIR` to also get
    /// an image of the last frame of each scene (needs a GPU).
    #[test]
    fn scenes_render_at_any_size() {
        let theme = Theme::default();
        let preview = std::env::var_os("RASHELL_PREVIEW_DIR").map(PathBuf::from);
        for (name, _) in BUILTIN {
            for (w, h) in [(160, 48), (40, 12), (3, 2), (1, 1), (0, 0)] {
                let mut scene = make(name).expect("builtin wallpaper");
                let area = Rect::new(0, 0, w, h);
                let mut buf = Buffer::empty(area);
                for frame in 0..90 {
                    // ratatui hands out a cleared buffer for every frame
                    buf.reset();
                    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                    render(scene.as_mut(), &mut buf, area, frame as f32 / 15.0, &theme);
                }
                if let (Some(dir), (160, 48)) = (&preview, (w, h)) {
                    write_png(&buf, &dir.join(format!("{name}.png")));
                }
            }
        }
    }
}
