//! Wallpapers drawn from ASCII and pixel art.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::{Ctx, Rng, Scene, mix, put, put_bg};
use crate::core::config::Theme;

pub fn make(name: &str) -> Option<Box<dyn Scene>> {
    Some(match name {
        "raclette" => Box::new(Raclette::default()),
        "ferris" => Box::new(Pixels { art: &FERRIS, caption: "ferris says hi", palette: ferris_palette }),
        "logo" => Box::new(Logo),
        "nixos" => Box::new(NixOs),
        _ => return None,
    })
}

/// Scattered dim stars, the same on every frame.
fn stars(buf: &mut Buffer, area: Rect, theme: &Theme, density: u32) {
    let mut rng = Rng::new(42);
    for _ in 0..(area.width as u32 * area.height as u32 / density) {
        let (x, y) = (rng.below(area.width as u64) as i32, rng.below(area.height as u64) as i32);
        let ch = if rng.chance(0.15) { '+' } else { '.' };
        put(buf, area, area.x as i32 + x, area.y as i32 + y, ch, mix(theme.bg, theme.dim, 0.3 + rng.float() * 0.5));
    }
}

fn centered_text(buf: &mut Buffer, area: Rect, y: i32, text: &str, color: Color) {
    let x = area.x as i32 + (area.width as i32 - text.chars().count() as i32) / 2;
    for (i, ch) in text.chars().enumerate() {
        put(buf, area, x + i as i32, y, ch, color);
    }
}

// ---------------------------------------------------------------- user text files

/// A text file centered on the screen.
pub struct Art {
    lines: Vec<String>,
}

impl Art {
    pub fn custom(text: String) -> Self {
        Self { lines: text.lines().map(|l| l.trim_end().to_string()).collect() }
    }
}

impl Scene for Art {
    fn animated(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let theme = cx.theme;
        let width = self.lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as i32;
        let height = self.lines.len() as i32;
        let x0 = area.x as i32 + (area.width as i32 - width) / 2;
        let y0 = area.y as i32 + (area.height as i32 - height) / 2;
        for (row, line) in self.lines.iter().enumerate() {
            // a gentle vertical gradient over the art
            let color = mix(theme.accent, theme.magenta, row as f32 / height.max(1) as f32);
            for (col, ch) in line.chars().enumerate() {
                if ch != ' ' {
                    put(buf, area, x0 + col as i32, y0 + row as i32, ch, color);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- pixel art

/// Pixel art where each pixel is drawn as a block of cells.
struct Pixels {
    art: &'static [&'static str],
    caption: &'static str,
    palette: fn(char, &Theme) -> Option<Color>,
}

const FERRIS: [&str; 14] = [
    "..dd....................dd..",
    ".d..d..................d..d.",
    ".dddd..................dddd.",
    "..dd......oooooooo......dd..",
    "...d...oooooooooooooo...d...",
    "...d.oooooooooooooooooo.d...",
    "....oooooowwoooooowwoooooo..",
    "...ooooooowkoooooowkooooooo.",
    "..oooooooooooooooooooooooooo",
    ".ooooooooooommmmmmooooooooo.",
    ".oooooooooooooooooooooooooo.",
    "..oooooooooooooooooooooooo..",
    "...d...d...d......d...d...d.",
    "..d...d...d........d...d...d",
];

fn ferris_palette(ch: char, _theme: &Theme) -> Option<Color> {
    match ch {
        'o' => Some(Color::Rgb(0xf7, 0x4c, 0x00)),
        'd' => Some(Color::Rgb(0xb7, 0x41, 0x0e)),
        'w' => Some(Color::Rgb(0xff, 0xff, 0xff)),
        'k' => Some(Color::Rgb(0x10, 0x10, 0x10)),
        'm' => Some(Color::Rgb(0x6b, 0x1d, 0x00)),
        _ => None,
    }
}

impl Scene for Pixels {
    fn animated(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let theme = cx.theme;
        stars(buf, area, theme, 70);
        let (pw, ph) = (self.art[0].len() as i32, self.art.len() as i32);
        // a pixel is two cells wide so it looks square
        let scale = ((area.width as i32 * 6 / 10) / (pw * 2)).min((area.height as i32 * 6 / 10) / ph).max(1);
        let (w, h) = (pw * 2 * scale, ph * scale);
        let x0 = area.x as i32 + (area.width as i32 - w) / 2;
        let y0 = area.y as i32 + (area.height as i32 - h) / 2 - 2;
        for (py, row) in self.art.iter().enumerate() {
            for (px, ch) in row.chars().enumerate() {
                let Some(color) = (self.palette)(ch, theme) else { continue };
                for dy in 0..scale {
                    for dx in 0..scale * 2 {
                        let (x, y) = (x0 + px as i32 * 2 * scale + dx, y0 + py as i32 * scale + dy);
                        put(buf, area, x, y, '█', color);
                    }
                }
            }
        }
        centered_text(buf, area, y0 + h + 2, self.caption, theme.dim);
    }
}

// ---------------------------------------------------------------- logo

const FONT: [(char, [&str; 5]); 6] = [
    ('r', ["###.", "#..#", "###.", "#.#.", "#..#"]),
    ('a', [".##.", "#..#", "####", "#..#", "#..#"]),
    ('s', [".###", "#...", ".##.", "...#", "###."]),
    ('h', ["#..#", "#..#", "####", "#..#", "#..#"]),
    ('e', ["####", "#...", "###.", "#...", "####"]),
    ('l', ["#...", "#...", "#...", "#...", "####"]),
];

struct Logo;

impl Scene for Logo {
    fn animated(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let theme = cx.theme;
        stars(buf, area, theme, 50);
        let word = "rashell";
        let glyph = |c: char| FONT.iter().find(|(g, _)| *g == c).map(|(_, rows)| rows);
        let pixels_w = word.len() as i32 * 5 - 1;
        let scale = ((area.width as i32 * 7 / 10) / (pixels_w * 2)).min(area.height as i32 / 12).max(1);
        let (w, h) = (pixels_w * 2 * scale, 5 * scale);
        let x0 = area.x as i32 + (area.width as i32 - w) / 2;
        let y0 = area.y as i32 + (area.height as i32 - h) / 2 - 2;

        // drop shadow first, then the letters with a horizontal gradient
        for (shadow, (ox, oy)) in [(true, (2, 1)), (false, (0, 0))] {
            for (i, c) in word.chars().enumerate() {
                let Some(rows) = glyph(c) else { continue };
                for (py, row) in rows.iter().enumerate() {
                    for (px, pixel) in row.chars().enumerate() {
                        if pixel != '#' {
                            continue;
                        }
                        let gx = (i as i32 * 5 + px as i32) * 2 * scale;
                        let color = if shadow { mix(theme.bg, theme.surface, 0.9) } else { mix(theme.accent, theme.magenta, gx as f32 / w as f32) };
                        let ch = if shadow { '▒' } else { '█' };
                        for dy in 0..scale {
                            for dx in 0..scale * 2 {
                                put(buf, area, x0 + gx + dx + ox, y0 + py as i32 * scale + dy + oy, ch, color);
                            }
                        }
                    }
                }
            }
        }
        centered_text(buf, area, y0 + h + 2, "a terminal flavoured shell for niri", theme.fg);
        centered_text(buf, area, y0 + h + 3, "built with raclettui and ratatui", theme.dim);
    }
}

// ---------------------------------------------------------------- raclette

#[derive(Default)]
struct Raclette {
    steam: Vec<(f32, f32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for Raclette {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let dt = (t - self.last).clamp(0.0, 0.25);
        self.last = t;
        stars(buf, area, theme, 80);

        let cheese = Color::Rgb(0xf4, 0xc4, 0x30);
        let melted = Color::Rgb(0xff, 0xe0, 0x70);
        let hole = Color::Rgb(0xc8, 0x8a, 0x10);
        let rind = Color::Rgb(0x9a, 0x5b, 0x1c);
        let potato = Color::Rgb(0xd9, 0xa4, 0x41);
        let potato_dark = Color::Rgb(0x8f, 0x5e, 0x1e);

        let (ww, wh) = (48, 10);
        let total_h = wh + 2 + 4 + 3 + 3;
        let x0 = area.x as i32 + (area.width as i32 - ww) / 2;
        let y0 = area.y as i32 + (area.height as i32 - total_h) / 2;

        // the wedge: a triangle with its point at the top right
        for row in 0..wh {
            let left = x0 + ww - (row + 1) * ww / wh;
            let prev = x0 + ww - row * ww / wh;
            let y = y0 + row;
            for x in left..=x0 + ww {
                let (ch, fg, bg) = if x == x0 + ww {
                    ('▌', rind, theme.bg)
                } else if x < prev.min(left + 4) {
                    // the rind along the slope: _.-'
                    let edge = ['_', '.', '-', '\''];
                    (edge[((x - left) as usize).min(3)], rind, theme.bg)
                } else {
                    let seed = (x * 31 + row * 17) % 23;
                    let ch = match seed {
                        0 => 'O',
                        3 | 11 => 'o',
                        7 | 19 => '.',
                        _ => ' ',
                    };
                    (ch, hole, cheese)
                };
                put_bg(buf, area, x, y, ch, fg, bg);
            }
        }
        // the melting face
        let face_y = y0 + wh;
        for x in x0..=x0 + ww {
            let ch = if ((x as f32 * 0.5 + t * 2.0).sin()) > 0.0 { '~' } else { '≈' };
            put_bg(buf, area, x, face_y, ch, Color::Rgb(255, 250, 220), melted);
        }
        for x in x0..=x0 + ww {
            put(buf, area, x, face_y + 1, '▀', rind);
        }

        // drips grow from the face and fall onto the potatoes
        let drip_top = face_y + 2;
        let fall = 4;
        for (i, dx) in [5, 13, 22, 30, 39, 45].iter().enumerate() {
            let phase = (t * 0.5 + i as f32 * 0.37).fract();
            let x = x0 + dx;
            let length = (phase * 2.0 * fall as f32) as i32;
            if phase < 0.5 {
                for k in 0..length.min(fall) {
                    put(buf, area, x, drip_top + k, '│', melted);
                }
                put(buf, area, x, drip_top + length.min(fall - 1), '▾', melted);
            } else {
                let drop = drip_top + ((phase - 0.5) * 2.0 * fall as f32) as i32;
                put(buf, area, x, drip_top, '╿', melted);
                put(buf, area, x, drop.min(drip_top + fall - 1), '•', melted);
            }
        }

        // potatoes on a plate
        let py = drip_top + fall;
        let potatoes = 5;
        for p in 0..potatoes {
            let px = x0 + 1 + p * 10;
            for (dy, row) in [" ▄▆██▆▄ ", "▐██████▌", " ▀▀██▀▀ "].iter().enumerate() {
                for (dx, ch) in row.chars().enumerate() {
                    if ch != ' ' {
                        let color = if dy == 0 && (dx + p as usize).is_multiple_of(3) { melted } else if dy == 2 { potato_dark } else { potato };
                        put(buf, area, px + dx as i32, py + dy as i32, ch, color);
                    }
                }
            }
        }
        for x in (x0 - 3)..=(x0 + ww + 3) {
            put(buf, area, x, py + 3, '▀', mix(theme.fg, theme.bg, 0.3));
        }

        // steam rising from the potatoes
        if rng.chance(dt * 6.0) {
            self.steam.push((x0 as f32 + 4.0 + rng.float() * (ww - 8) as f32, py as f32, rng.float() * 6.0));
        }
        self.steam.retain_mut(|s| {
            s.1 -= dt * 2.5;
            (py as f32 - s.1) < (wh + 6) as f32
        });
        for (x, y, phase) in &self.steam {
            let rise = (py as f32 - y) / (wh + 6) as f32;
            let ch = if (t * 2.0 + phase).sin() > 0.0 { '(' } else { ')' };
            let wobble = ((t * 1.5 + phase).sin() * 1.5) as i32;
            let (cx, cy) = (*x as i32 + wobble, *y as i32);
            // steam does not draw over the cheese
            if cy < y0 || cy > face_y + 1 {
                put(buf, area, cx, cy, ch, mix(theme.fg, theme.bg, 0.3 + rise * 0.6));
            }
        }

        centered_text(buf, area, py + 5, "r a c l e t t e", theme.accent);
        centered_text(buf, area, py + 6, "melted, scraped, served", theme.dim);
    }
}

// ---------------------------------------------------------------- nixos

/// The NixOS snowflake in quadrant block characters.
const SNOWFLAKE: [&str; 20] = [
    "          ▗▄▄▄       ▗▄▄▄▄    ▄▄▄▖",
    "          ▜███▙       ▜███▙  ▟███▛",
    "           ▜███▙       ▜███▙▟███▛",
    "            ▜███▙       ▜██████▛",
    "     ▟█████████████████▙ ▜████▛     ▟▙",
    "    ▟███████████████████▙ ▜███▙    ▟██▙",
    "           ▄▄▄▄▖           ▜███▙  ▟███▛",
    "          ▟███▛             ▜██▛ ▟███▛",
    "         ▟███▛               ▜▛ ▟███▛",
    "▟███████████▛                  ▟██████████▙",
    "▜██████████▛                  ▟███████████▛",
    "      ▟███▛ ▟▙               ▟███▛",
    "     ▟███▛ ▟██▙             ▟███▛",
    "    ▟███▛  ▜███▙           ▝▀▀▀▀",
    "    ▜██▛    ▜███▙ ▜██████████████████▛",
    "     ▜▛     ▟████▙ ▜████████████████▛",
    "           ▟██████▙       ▜███▙",
    "          ▟███▛▜███▙       ▜███▙",
    "         ▟███▛  ▜███▙       ▜███▙",
    "         ▝▀▀▀    ▀▀▀▀▘       ▀▀▀▘",
];

/// Quadrant characters indexed by their filled quadrants:
/// bit 0 top left, bit 1 top right, bit 2 bottom left, bit 3 bottom right.
const QUADRANTS: [char; 16] = [' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█'];

fn quadrant_bits(c: char) -> u8 {
    QUADRANTS.iter().position(|q| *q == c).unwrap_or(0) as u8
}

/// Labels the connected shapes of the bitmap and alternates them between
/// two shades going around the center, so each lambda gets a single color.
fn lambda_shades(bitmap: &[bool], w: usize, h: usize) -> Vec<bool> {
    let mut label = vec![usize::MAX; w * h];
    let mut shapes: Vec<(f32, f32, usize)> = Vec::new();
    for start in 0..w * h {
        if !bitmap[start] || label[start] != usize::MAX {
            continue;
        }
        let id = shapes.len();
        let (mut sum_x, mut sum_y, mut count) = (0.0, 0.0, 0);
        let mut stack = vec![start];
        label[start] = id;
        while let Some(i) = stack.pop() {
            let (x, y) = (i % w, i / w);
            sum_x += x as f32;
            sum_y += y as f32;
            count += 1;
            let neighbours = [(x.wrapping_sub(1), y), (x + 1, y), (x, y.wrapping_sub(1)), (x, y + 1)];
            for (nx, ny) in neighbours {
                if nx < w && ny < h && bitmap[ny * w + nx] && label[ny * w + nx] == usize::MAX {
                    label[ny * w + nx] = id;
                    stack.push(ny * w + nx);
                }
            }
        }
        shapes.push((sum_x / count as f32, sum_y / count as f32, count));
    }
    // order the shapes by angle around the center and alternate
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let mut order: Vec<usize> = (0..shapes.len()).collect();
    let angle = |s: &(f32, f32, usize)| (s.1 - cy).atan2((s.0 - cx) / 2.0);
    order.sort_by(|a, b| angle(&shapes[*a]).total_cmp(&angle(&shapes[*b])));
    let mut light = vec![false; shapes.len()];
    for (rank, id) in order.iter().enumerate() {
        light[*id] = rank % 2 == 0;
    }
    label.iter().map(|l| *l != usize::MAX && light[*l]).collect()
}

struct NixOs;

impl Scene for NixOs {
    fn animated(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let theme = cx.theme;
        stars(buf, area, theme, 60);
        // the art as a bitmap of half cells, so it can be scaled without
        // the jagged edges of repeating characters
        let cols = SNOWFLAKE.iter().map(|l| l.chars().count()).max().unwrap_or(0);
        let (bw, bh) = (cols * 2, SNOWFLAKE.len() * 2);
        let mut bitmap = vec![false; bw * bh];
        for (y, line) in SNOWFLAKE.iter().enumerate() {
            for (x, c) in line.chars().enumerate() {
                let bits = quadrant_bits(c);
                for q in 0..4 {
                    if bits & (1 << q) != 0 {
                        bitmap[(y * 2 + q / 2) * bw + x * 2 + q % 2] = true;
                    }
                }
            }
        }
        let scale = ((area.width as usize * 7 / 10) / cols).min((area.height as usize * 7 / 10) / SNOWFLAKE.len()).max(1);
        let (w, h) = (cols * scale, SNOWFLAKE.len() * scale);
        let x0 = area.x as i32 + (area.width as i32 - w as i32) / 2;
        let y0 = area.y as i32 + (area.height as i32 - h as i32) / 2 - 1;

        let light = Color::Rgb(0x7e, 0xba, 0xe4);
        let dark = Color::Rgb(0x52, 0x77, 0xc3);
        let shade = lambda_shades(&bitmap, bw, bh);
        for y in 0..h {
            for x in 0..w {
                let mut bits = 0u8;
                for q in 0..4 {
                    // the half cell of the scaled image, mapped back to the bitmap
                    let (sx, sy) = ((x * 2 + q % 2) / scale, (y * 2 + q / 2) / scale);
                    if bitmap[sy * bw + sx] {
                        bits |= 1 << q;
                    }
                }
                if bits == 0 {
                    continue;
                }
                // the six lambdas alternate between the two blues
                let first = (0..4).find(|q| bits & (1 << q) != 0).unwrap_or(0);
                let (sx, sy) = ((x * 2 + first % 2) / scale, (y * 2 + first / 2) / scale);
                let color = if shade[sy * bw + sx] { light } else { dark };
                put(buf, area, x0 + x as i32, y0 + y as i32, QUADRANTS[bits as usize], color);
            }
        }
        centered_text(buf, area, y0 + h as i32 + 2, "N i x O S", light);
        centered_text(buf, area, y0 + h as i32 + 3, "declarative, reproducible, reliable", theme.dim);
    }
}
