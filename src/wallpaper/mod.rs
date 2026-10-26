//! ASCII art wallpapers on the background layer.
//!
//! The wallpaper shown is stored in `$XDG_STATE_HOME/rashell/wallpaper`, so
//! `rashell wallpaper set <name>` switches a running wallpaper. Text files in
//! `~/.config/rashell/wallpapers/` are available as static wallpapers too.

mod art;
mod scenes;

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use raclettui::{Anchor, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};

use crate::config::{self, Config, Theme};
use crate::ui;

pub trait Scene {
    /// Static scenes are drawn once and then only when the screen changes.
    fn animated(&self) -> bool {
        true
    }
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
    let text = std::fs::read_to_string(custom_dir().join(format!("{name}.txt"))).ok()?;
    Some(Box::new(art::Art::custom(text)))
}

fn state_file() -> PathBuf {
    config::state_dir().join("wallpaper")
}

fn selected(config: &Config) -> String {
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
    let names = all_names();
    match args.first().map(String::as_str) {
        Some("list") => {
            let current = selected(config);
            for (name, description) in BUILTIN {
                let mark = if name == current { "*" } else { " " };
                println!("{mark} {name:<10} {description}");
            }
            for name in custom() {
                let mark = if name == current { "*" } else { " " };
                println!("{mark} {name:<10} custom, {}", custom_dir().join(format!("{name}.txt")).display());
            }
            Ok(())
        }
        Some("set") => {
            let name = args.get(1).ok_or("usage: rashell wallpaper set <name>")?;
            if !names.contains(name) {
                return Err(format!("unknown wallpaper `{name}`, see `rashell wallpaper list`"));
            }
            std::fs::write(state_file(), name).map_err(|e| e.to_string())
        }
        Some(dir @ ("next" | "prev")) => {
            let current = names.iter().position(|n| *n == selected(config)).unwrap_or(0);
            let len = names.len();
            let next = if dir == "next" { (current + 1) % len } else { (current + len - 1) % len };
            println!("{}", names[next]);
            std::fs::write(state_file(), &names[next]).map_err(|e| e.to_string())
        }
        Some(name) if names.iter().any(|n| n == name) => run(config, Some(name)),
        None => run(config, None),
        Some(other) => Err(format!("unknown wallpaper command `{other}`")),
    }
}

/// Shows the wallpaper, following changes of the selection.
pub fn run(config: &Config, name: Option<&str>) -> Result<(), String> {
    if let Some(name) = name {
        let _ = std::fs::write(state_file(), name);
    }
    let font_size = config.wallpaper.font_size.unwrap_or(config.font_size);
    let builder = ui::builder(config, "rashell-wallpaper", font_size)
        .set_layer(Layer::Background)
        .set_anchors(vec![Anchor::Top, Anchor::Bottom, Anchor::Left, Anchor::Right])
        .set_exclusive_zone(-1)
        .set_bg_alpha(1.0);
    let (mut term, events) = ui::open(builder, config.renderer).map_err(|e| e.to_string())?;

    let theme = config.theme;
    let period = Duration::from_secs_f32(1.0 / config.wallpaper.fps.clamp(1, 60) as f32);
    let mut current = selected(config);
    let mut scene = make(&current).unwrap_or_else(|| make("matrix").expect("builtin wallpaper"));
    let mut stamp = modified();
    let mut start = Instant::now();
    let mut last_draw: Option<Instant> = None;
    let mut last_check = Instant::now();

    loop {
        let frame_start = Instant::now();
        if last_check.elapsed() >= Duration::from_millis(500) {
            last_check = Instant::now();
            let new_stamp = modified();
            if new_stamp != stamp {
                stamp = new_stamp;
                let name = selected(config);
                if name != current
                    && let Some(new) = make(&name) {
                        scene = new;
                        current = name;
                        start = Instant::now();
                        last_draw = None;
                        let _ = term.clear();
                    }
            }
        }

        // static scenes are redrawn rarely, to pick up output size changes
        let due = scene.animated() || last_draw.is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        if due {
            let t = start.elapsed().as_secs_f32();
            term.draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
                buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                render(scene.as_mut(), buf, area, t, &theme);
            })
            .map_err(|e| e.to_string())?;
            last_draw = Some(Instant::now());
            for event in events.drain() {
                if event == raclettui::events::WindowEvent::Closed {
                    return Err("the compositor closed the wallpaper".into());
                }
                if let raclettui::events::WindowEvent::Resize { .. } = event {
                    last_draw = None;
                }
            }
        }
        ui::pace(frame_start, if scene.animated() { period } else { Duration::from_millis(250) });
    }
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

    /// Rasterizes a buffer with raclettui's software renderer into a PPM
    /// image, for looking at scenes without a compositor.
    pub fn write_ppm(buf: &Buffer, path: &std::path::Path) {
        use raclettui::colors::RaclettuiColor;
        let builder = raclettui::WindowBuilder::new().set_font_size(14.0);
        let Ok(font) = builder.get_font() else { return };
        let probe = raclettui::TerminalBuffer::new(1, 1, font.clone(), 14.0);
        let (cw, ch) = (probe.cell_width, probe.cell_height);
        let (w, h) = (buf.area.width as u32 * cw, buf.area.height as u32 * ch);
        let mut pixels = raclettui::TerminalBuffer::new(w, h, font, 14.0);
        let color = |c: Color, fallback: (u8, u8, u8)| match c {
            Color::Rgb(r, g, b) => RaclettuiColor::from_rgb(r, g, b),
            Color::Reset => RaclettuiColor::from_rgb(fallback.0, fallback.1, fallback.2),
            c => RaclettuiColor::from(c),
        };
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let cell = &buf[(x, y)];
                pixels.set_bg_at_cell(x as u32, y as u32, &color(cell.bg, (0, 0, 0)));
                let c = cell.symbol().chars().next().unwrap_or(' ');
                pixels.set_char_at_cell(c, x as u32, y as u32, &color(cell.fg, (255, 255, 255)));
            }
        }
        let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
        for px in pixels.inner.chunks_exact(4) {
            out.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        let _ = std::fs::write(path, out);
    }

    /// Runs every scene for a few simulated seconds at several sizes,
    /// including degenerate ones. Set `RASHELL_PREVIEW_DIR` to also get
    /// an image of the last frame of each scene.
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
                    write_ppm(&buf, &dir.join(format!("{name}.ppm")));
                }
            }
        }
    }
}
