//! Procedurally animated wallpapers.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::{Ctx, Rng, Scene, mix, put, put_bg};

pub fn make(name: &str) -> Option<Box<dyn Scene>> {
    Some(match name {
        "matrix" => Box::new(Matrix::default()),
        "starfield" => Box::new(Starfield::default()),
        "fire" => Box::new(Fire::default()),
        "plasma" => Box::new(Plasma),
        "life" => Box::new(Life::default()),
        "pipes" => Box::new(Pipes::default()),
        "aquarium" => Box::new(Aquarium::default()),
        "city" => Box::new(City::default()),
        "peaks" => Box::new(Peaks::default()),
        "waves" => Box::new(Waves),
        "bars" => Box::new(Bars::default()),
        _ => return None,
    })
}

/// Seconds since the previous frame, from the scene time.
fn delta(last: &mut f32, t: f32) -> f32 {
    let dt = (t - *last).clamp(0.0, 0.25);
    *last = t;
    dt
}

const GLYPHS: &[u8] = b"0123456789ABCDEFZ@#$%&*+=<>?!;:|";

// ---------------------------------------------------------------- matrix

#[derive(Default)]
struct Matrix {
    size: (u16, u16),
    chars: Vec<char>,
    glow: Vec<f32>,
    /// `(head y, speed in rows per second)` per column.
    drops: Vec<(f32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for Matrix {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as usize, area.height as usize);
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.chars = (0..w * h).map(|_| GLYPHS[rng.below(GLYPHS.len() as u64) as usize] as char).collect();
            self.glow = vec![0.0; w * h];
            self.drops = (0..w).map(|_| (-(rng.below(h as u64 * 2) as f32), 8.0 + rng.float() * 18.0)).collect();
        }
        let dt = delta(&mut self.last, t);
        // `[wallpaper.params.matrix] speed = 1.5`
        let pace = cx.param("speed", 1.0) as f32;
        let fade = (-dt * 3.5).exp();
        for g in &mut self.glow {
            *g *= fade;
        }
        // flicker a few glyphs
        for _ in 0..(w * h / 60).max(1) {
            let i = rng.below((w * h) as u64) as usize;
            self.chars[i] = GLYPHS[rng.below(GLYPHS.len() as u64) as usize] as char;
        }
        let mut heads = Vec::new();
        for (x, (y, speed)) in self.drops.iter_mut().enumerate() {
            let before = *y;
            *y += *speed * dt * pace;
            for row in (before.max(0.0) as usize)..=(y.max(0.0) as usize) {
                if row < h {
                    self.glow[row * w + x] = 1.0;
                }
            }
            if *y >= 0.0 && (*y as usize) < h {
                heads.push((x, *y as usize));
            }
            if *y as usize > h + 10 {
                // leave gaps between drops of the same column
                *y = -(rng.below(h as u64 * 3) as f32);
                *speed = 8.0 + rng.float() * 18.0;
            }
        }
        let dark = mix(theme.bg, theme.green, 0.25);
        for y in 0..h {
            for x in 0..w {
                let g = self.glow[y * w + x];
                if g > 0.04 {
                    let color = if g > 0.7 { mix(theme.green, Color::Rgb(220, 255, 220), (g - 0.7) / 0.3) } else { mix(dark, theme.green, g / 0.7) };
                    put(buf, area, area.x as i32 + x as i32, area.y as i32 + y as i32, self.chars[y * w + x], color);
                }
            }
        }
        for (x, y) in heads {
            put(buf, area, area.x as i32 + x as i32, area.y as i32 + y as i32, self.chars[y * w + x], Color::Rgb(235, 255, 235));
        }
    }
}

// ---------------------------------------------------------------- starfield

#[derive(Default)]
struct Starfield {
    stars: Vec<(f32, f32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for Starfield {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme, signals) = (cx.t, cx.theme, cx.signals);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let count = (area.width as usize * area.height as usize / 12).clamp(50, 600);
        while self.stars.len() < count {
            self.stars.push((rng.float() * 2.0 - 1.0, rng.float() * 2.0 - 1.0, rng.float()));
        }
        let dt = delta(&mut self.last, t);
        let speed = cx.param("speed", 1.0) as f32;
        // near stars slide more when the workspace changes
        let shift = signals.workspace * area.width as f32 * 0.15;
        let (cx, cy) = (area.width as f32 / 2.0, area.height as f32 / 2.0);
        for star in &mut self.stars {
            star.2 -= dt * 0.25 * speed;
            let (sx, sy) = (cx + star.0 / star.2.max(0.01) * cx - shift * (1.0 - star.2), cy + star.1 / star.2.max(0.01) * cy);
            if star.2 <= 0.02 || sx < 0.0 || sy < 0.0 || sx >= area.width as f32 || sy >= area.height as f32 {
                *star = (rng.float() * 2.0 - 1.0, rng.float() * 2.0 - 1.0, 1.0);
                continue;
            }
            let near = 1.0 - star.2;
            let ch = match near {
                n if n > 0.85 => '@',
                n if n > 0.65 => '*',
                n if n > 0.4 => '+',
                n if n > 0.2 => '·',
                _ => '.',
            };
            let color = mix(theme.border, Color::Rgb(255, 255, 255), near);
            put(buf, area, area.x as i32 + sx as i32, area.y as i32 + sy as i32, ch, color);
        }
    }
}

// ---------------------------------------------------------------- fire

#[derive(Default)]
struct Fire {
    size: (u16, u16),
    heat: Vec<u8>,
    rng: Option<Rng>,
}

const FIRE_CHARS: &[char] = &[' ', '.', ':', '-', '=', '+', '*', '#', '%', '@'];
const FIRE_MAX: u8 = 36;

fn fire_color(heat: u8) -> Color {
    let stops = [
        (0.0, Color::Rgb(20, 8, 8)),
        (0.25, Color::Rgb(120, 20, 10)),
        (0.5, Color::Rgb(220, 70, 10)),
        (0.75, Color::Rgb(250, 170, 30)),
        (1.0, Color::Rgb(255, 250, 210)),
    ];
    let v = heat as f32 / FIRE_MAX as f32;
    for pair in stops.windows(2) {
        if v <= pair[1].0 {
            return mix(pair[0].1, pair[1].1, (v - pair[0].0) / (pair[1].0 - pair[0].0));
        }
    }
    stops[4].1
}

impl Scene for Fire {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let t = cx.t;
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as usize, area.height as usize);
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.heat = vec![0; w * h];
        }
        if h < 2 {
            return;
        }
        // the source breathes slowly
        let source = (FIRE_MAX as f32 * (0.85 + 0.15 * (t * 0.7).sin())) as u8;
        for x in 0..w {
            self.heat[(h - 1) * w + x] = if rng.chance(0.08) { source / 2 } else { source };
        }
        // decay faster on small screens so the flames do not hit the top
        let decay_scale = (72.0 / h as f32).max(1.0);
        for y in 1..h {
            for x in 0..w {
                let src = self.heat[y * w + x];
                let r = rng.below(4) as usize;
                let decay = ((r & 1) as f32 * decay_scale).round() as u8;
                let dst_x = (x + 1).saturating_sub(r).min(w - 1);
                self.heat[(y - 1) * w + dst_x] = src.saturating_sub(decay);
            }
        }
        for y in 0..h {
            for x in 0..w {
                let heat = self.heat[y * w + x];
                if heat == 0 {
                    continue;
                }
                let ch = FIRE_CHARS[(heat as usize * (FIRE_CHARS.len() - 1)) / FIRE_MAX as usize];
                put(buf, area, area.x as i32 + x as i32, area.y as i32 + y as i32, ch, fire_color(heat));
            }
        }
    }
}

// ---------------------------------------------------------------- plasma

struct Plasma;

const SHADES: &[char] = &[' ', '.', '·', ':', '-', '=', '+', '*', '#', '%', '@'];

impl Scene for Plasma {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let (cx, cy) = (area.width as f32 / 2.0, area.height as f32);
        let t = t * 0.6;
        let palette = [theme.blue, theme.magenta, theme.accent, theme.yellow, theme.cyan, theme.blue];
        for y in 0..area.height {
            for x in 0..area.width {
                // cells are about twice as tall as wide
                let (fx, fy) = (x as f32, y as f32 * 2.0);
                let v = (fx * 0.06 + t).sin()
                    + ((fy * 0.05 + t * 0.7).sin())
                    + ((fx * 0.04 + fy * 0.03 + t * 0.5).sin())
                    + (((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() * 0.07 - t * 1.3).sin();
                let v = (v + 4.0) / 8.0;
                let hue = (v * 2.0 + t * 0.1).fract() * (palette.len() - 1) as f32;
                let i = hue as usize;
                let color = mix(palette[i], palette[i + 1], hue.fract());
                let shade = ((v * 1.6 - 0.3).clamp(0.0, 1.0) * (SHADES.len() - 1) as f32) as usize;
                let color = mix(theme.bg, color, 0.35 + 0.65 * v);
                put(buf, area, (area.x + x) as i32, (area.y + y) as i32, SHADES[shade], color);
            }
        }
    }
}

// ---------------------------------------------------------------- life

#[derive(Default)]
struct Life {
    size: (u16, u16),
    /// Age of each living cell, 0 when dead.
    cells: Vec<u16>,
    /// Fading trail of recently dead cells.
    ghost: Vec<f32>,
    rng: Option<Rng>,
    acc: f32,
    last: f32,
    history: Vec<usize>,
}

impl Life {
    fn seed(&mut self, w: usize, h: usize) {
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        self.cells = (0..w * h).map(|_| rng.chance(0.22) as u16).collect();
        self.ghost = vec![0.0; w * h];
        self.history.clear();
    }

    fn step(&mut self, w: usize, h: usize) {
        let mut next = vec![0u16; w * h];
        for y in 0..h {
            for x in 0..w {
                let mut n = 0;
                for (dx, dy) in [(-1i32, -1i32), (0, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1)] {
                    let nx = (x as i32 + dx).rem_euclid(w as i32) as usize;
                    let ny = (y as i32 + dy).rem_euclid(h as i32) as usize;
                    n += (self.cells[ny * w + nx] > 0) as u8;
                }
                let i = y * w + x;
                let alive = self.cells[i] > 0;
                next[i] = match (alive, n) {
                    (true, 2 | 3) => self.cells[i].saturating_add(1),
                    (false, 3) => 1,
                    _ => 0,
                };
                if alive && next[i] == 0 {
                    self.ghost[i] = 1.0;
                }
            }
        }
        self.cells = next;
        // reseed once the board settles into still lifes and blinkers
        let population = self.cells.iter().filter(|c| **c > 0).count();
        self.history.push(population);
        if self.history.len() > 60 {
            self.history.remove(0);
            let (min, max) = (self.history.iter().min().copied().unwrap_or(0), self.history.iter().max().copied().unwrap_or(0));
            if max - min < (w * h / 500).max(3) {
                self.seed(w, h);
            }
        }
    }
}

impl Scene for Life {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let (w, h) = (area.width as usize, area.height as usize);
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.seed(w, h);
        }
        // a click drops a glider there
        for &(px, py) in &cx.signals.clicks {
            if px < area.x || py < area.y || px >= area.right() || py >= area.bottom() {
                continue;
            }
            let (gx, gy) = ((px - area.x) as usize, (py - area.y) as usize);
            for (dx, dy) in [(1, 0), (2, 1), (0, 2), (1, 2), (2, 2)] {
                self.cells[(gy + dy) % h * w + (gx + dx) % w] = 1;
            }
            self.history.clear();
        }
        let dt = delta(&mut self.last, t);
        self.acc += dt;
        while self.acc >= 0.12 {
            self.acc -= 0.12;
            self.step(w, h);
        }
        let fade = (-dt * 3.0).exp();
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                let (px, py) = (area.x as i32 + x as i32, area.y as i32 + y as i32);
                if self.cells[i] > 0 {
                    let age = (self.cells[i] as f32 / 30.0).min(1.0);
                    put(buf, area, px, py, '●', mix(theme.green, theme.blue, age));
                } else {
                    self.ghost[i] *= fade;
                    if self.ghost[i] > 0.1 {
                        put(buf, area, px, py, '·', mix(theme.bg, theme.magenta, self.ghost[i]));
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------- pipes

#[derive(Default)]
struct Pipes {
    size: (u16, u16),
    canvas: Vec<Option<(char, Color)>>,
    /// `(x, y, direction 0..4, color)`, directions are up, right, down, left.
    pipes: Vec<(i32, i32, u8, Color)>,
    rng: Option<Rng>,
    acc: f32,
    last: f32,
    steps: usize,
}

fn pipe_char(from: u8, to: u8) -> char {
    match (from, to) {
        (0, 0) | (2, 2) => '│',
        (1, 1) | (3, 3) => '─',
        (0, 1) | (3, 2) => '┌',
        (0, 3) | (1, 2) => '┐',
        (2, 1) | (3, 0) => '└',
        (2, 3) | (1, 0) => '┘',
        _ => '┼',
    }
}

impl Scene for Pipes {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as i32, area.height as i32);
        let palette = [theme.red, theme.green, theme.yellow, theme.blue, theme.magenta, theme.cyan, theme.accent];
        if self.size != (area.width, area.height) || self.steps > (w * h) as usize * 2 {
            self.size = (area.width, area.height);
            self.canvas = vec![None; (w * h) as usize];
            self.pipes = (0..5)
                .map(|_| (rng.below(w as u64) as i32, rng.below(h as u64) as i32, rng.below(4) as u8, palette[rng.below(7) as usize]))
                .collect();
            self.steps = 0;
        }
        let dt = delta(&mut self.last, t);
        self.acc += dt;
        while self.acc >= 0.02 {
            self.acc -= 0.02;
            self.steps += 1;
            for pipe in &mut self.pipes {
                let from = pipe.2;
                if rng.chance(0.12) {
                    pipe.2 = (pipe.2 + if rng.chance(0.5) { 1 } else { 3 }) % 4;
                }
                let ch = pipe_char(from, pipe.2);
                if pipe.0 >= 0 && pipe.1 >= 0 && pipe.0 < w && pipe.1 < h {
                    self.canvas[(pipe.1 * w + pipe.0) as usize] = Some((ch, pipe.3));
                }
                // horizontal moves are doubled so pipes look square
                let (dx, dy) = [(0, -1), (1, 0), (0, 1), (-1, 0)][pipe.2 as usize];
                pipe.0 += dx;
                pipe.1 += dy;
                if pipe.0 < 0 || pipe.1 < 0 || pipe.0 >= w || pipe.1 >= h {
                    *pipe = (rng.below(w as u64) as i32, rng.below(h as u64) as i32, rng.below(4) as u8, palette[rng.below(7) as usize]);
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                if let Some((ch, color)) = self.canvas[(y * w + x) as usize] {
                    put(buf, area, area.x as i32 + x, area.y as i32 + y, ch, color);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- aquarium

const FISH_RIGHT: [&str; 5] = ["><>", "><((°>", "><(((('>", ">=>", "><)))°>"];
const FISH_LEFT: [&str; 5] = ["<><", "<°))><", "<'))))><", "<=<", "<°(((><"];

struct Fish {
    x: f32,
    y: i32,
    speed: f32,
    kind: usize,
    color: Color,
}

#[derive(Default)]
struct Aquarium {
    size: (u16, u16),
    fish: Vec<Fish>,
    bubbles: Vec<(f32, f32)>,
    weeds: Vec<(i32, i32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for Aquarium {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as i32, area.height as i32);
        let palette = [theme.accent, theme.yellow, theme.magenta, theme.cyan, theme.red, theme.blue];
        let new_fish = |rng: &mut Rng, anywhere: bool| {
            let speed = (3.0 + rng.float() * 9.0) * if rng.chance(0.5) { 1.0 } else { -1.0 };
            let x = if anywhere { rng.below(w as u64) as f32 } else if speed > 0.0 { -10.0 } else { w as f32 + 2.0 };
            Fish { x, y: 1 + rng.below((h - 4).max(1) as u64) as i32, speed, kind: rng.below(5) as usize, color: palette[rng.below(6) as usize] }
        };
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            let count = (w * h / 400).clamp(4, 30);
            self.fish = (0..count).map(|_| new_fish(rng, true)).collect();
            self.weeds = (0..(w / 9).max(2))
                .map(|_| (rng.below(w as u64) as i32, 3 + rng.below((h as u64 / 3).max(1)) as i32, rng.float() * 6.0))
                .collect();
            self.bubbles.clear();
        }
        let dt = delta(&mut self.last, t);

        // water gets darker with depth
        let water = mix(theme.bg, theme.blue, 0.12);
        let deep = mix(theme.bg, theme.blue, 0.03);
        for y in 0..h {
            let color = mix(water, deep, y as f32 / h as f32);
            for x in 0..w {
                buf[((area.x as i32 + x) as u16, (area.y as i32 + y) as u16)].set_bg(color);
            }
        }
        // light rays at the surface
        for x in 0..w {
            let ripple = ((x as f32 * 0.3 + t * 2.0).sin() + (x as f32 * 0.13 - t).sin()) * 0.5;
            put(buf, area, area.x as i32 + x, area.y as i32, if ripple > 0.3 { '~' } else { '-' }, mix(water, theme.cyan, 0.6));
        }
        // sand
        for x in 0..w {
            let ch = match (x * 7919) % 5 { 0 => '.', 1 => ',', 2 => '_', _ => '▁' };
            put_bg(buf, area, area.x as i32 + x, area.y as i32 + h - 1, ch, theme.yellow, mix(theme.bg, theme.yellow, 0.25));
        }
        for (x, height, phase) in &self.weeds {
            for i in 0..*height {
                let sway = (t * 1.3 + i as f32 * 0.6 + phase).sin();
                let ch = if sway > 0.0 { '(' } else { ')' };
                let dx = (sway * (i as f32 / 4.0)).round() as i32;
                put(buf, area, area.x as i32 + x + dx, area.y as i32 + h - 2 - i, ch, mix(theme.green, theme.cyan, i as f32 / *height as f32 * 0.5));
            }
        }
        if rng.chance(dt * 4.0) {
            self.bubbles.push((rng.below(w as u64) as f32, h as f32 - 2.0));
        }
        // a click blows bubbles
        for &(px, py) in &cx.signals.clicks {
            let (bx, by) = (px as f32 - area.x as f32, py as f32 - area.y as f32);
            if bx >= 0.0 && by >= 0.0 && bx < w as f32 && by < h as f32 {
                for i in 0..8 {
                    self.bubbles.push((bx + (i as f32 - 4.0) * 0.5, by + rng.float() * 2.0));
                }
            }
        }
        let pointer = cx.signals.pointer.map(|(x, y)| (x as f32 - area.x as f32, y as i32 - area.y as i32));
        self.bubbles.retain_mut(|b| {
            b.1 -= dt * 4.0;
            b.0 += (t * 3.0 + b.1).sin() * dt;
            b.1 > 1.0
        });
        for b in &self.bubbles {
            let ch = if b.1 < h as f32 / 3.0 { 'O' } else if b.1 < h as f32 * 2.0 / 3.0 { 'o' } else { '.' };
            put(buf, area, area.x as i32 + b.0 as i32, area.y as i32 + b.1 as i32, ch, mix(theme.cyan, Color::Rgb(255, 255, 255), 0.4));
        }
        for i in 0..self.fish.len() {
            let fish = &mut self.fish[i];
            // fish swim away from a pointer coming close
            if let Some((px, py)) = pointer {
                let ahead = (px - fish.x) * fish.speed.signum();
                if (py - fish.y).abs() <= 2 && (0.0..8.0).contains(&ahead) {
                    fish.speed = -fish.speed;
                }
            }
            fish.x += fish.speed * dt;
            let sprite = if fish.speed > 0.0 { FISH_RIGHT[fish.kind] } else { FISH_LEFT[fish.kind] };
            let len = sprite.chars().count() as f32;
            if fish.x > w as f32 + 2.0 || fish.x < -len - 2.0 {
                self.fish[i] = new_fish(rng, false);
                continue;
            }
            let bob = ((t * 1.5 + i as f32).sin() * 0.6).round() as i32;
            for (j, ch) in sprite.chars().enumerate() {
                put(buf, area, area.x as i32 + fish.x as i32 + j as i32, area.y as i32 + fish.y + bob, ch, fish.color);
            }
        }
    }
}

// ---------------------------------------------------------------- city

#[derive(Default)]
struct City {
    size: (u16, u16),
    /// `(x, width, height)` of each building.
    buildings: Vec<(i32, i32, i32)>,
    /// Lit windows, indexed by cell.
    lit: Vec<bool>,
    stars: Vec<(i32, i32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for City {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as i32, area.height as i32);
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.buildings.clear();
            // two rows of buildings, the back row is taller and darker
            let mut x = -2;
            while x < w {
                let width = 6 + rng.below(10) as i32;
                let height = h / 4 + rng.below((h / 3).max(1) as u64) as i32;
                self.buildings.push((x, width, height));
                x += width + rng.below(3) as i32;
            }
            self.lit = (0..w * h).map(|_| rng.chance(0.35)).collect();
            self.stars = (0..(w * h / 90)).map(|_| (rng.below(w as u64) as i32, rng.below((h / 2).max(1) as u64) as i32, rng.float() * 6.0)).collect();
        }
        let dt = delta(&mut self.last, t);
        let day = cx.signals.daylight;
        // the city drifts a little with the workspace
        let drift = (cx.signals.workspace * 4.0) as i32;

        // sky gradient: night, or a pale day sky
        let top = mix(theme.bg, mix(theme.bg, theme.blue, 0.45), day);
        let horizon = mix(mix(theme.bg, theme.magenta, 0.18), mix(theme.bg, theme.cyan, 0.4), day);
        for y in 0..h {
            let color = mix(top, horizon, (y as f32 / h as f32).powi(2));
            for x in 0..w {
                buf[((area.x as i32 + x) as u16, (area.y as i32 + y) as u16)].set_bg(color);
            }
        }
        for (x, y, phase) in self.stars.iter().filter(|_| day < 0.6) {
            let b = ((t * 1.7 + phase).sin() + 1.0) / 2.0 * (1.0 - day);
            let ch = if b > 0.85 { '+' } else { '.' };
            put(buf, area, area.x as i32 + x, area.y as i32 + y, ch, mix(theme.border, Color::Rgb(255, 255, 230), b));
        }
        // the moon at night
        let (mx, my, r) = (w * 4 / 5, h / 6, (h / 10).max(2) as f32);
        for dy in (-(r as i32)..=(r as i32)).filter(|_| day < 0.5) {
            for dx in -(r as i32 * 2)..=(r as i32 * 2) {
                let d = ((dx as f32 / 2.0).powi(2) + (dy as f32).powi(2)).sqrt();
                if d <= r {
                    let crater = ((dx * 3 + dy * 5) % 7 == 0) && d < r - 1.0;
                    let ch = if crater { '▓' } else { '█' };
                    put(buf, area, area.x as i32 + mx + dx, area.y as i32 + my + dy, ch, Color::Rgb(240, 230, 190));
                }
            }
        }
        // windows blink now and then
        for _ in 0..((w * h) as f32 * dt * 0.02).ceil() as usize {
            let i = rng.below((w * h) as u64) as usize;
            self.lit[i] = !self.lit[i];
        }
        let body = mix(theme.bg, theme.surface, 0.8);
        let edge = mix(theme.surface, theme.border, 0.6);
        let tallest = self.buildings.iter().max_by_key(|b| b.2).copied();
        for (bx, bw, bh) in &self.buildings {
            let top = h - bh;
            for y in top..h {
                for x in *bx..(bx + bw) {
                    if x < 0 || x >= w {
                        continue;
                    }
                    let (px, py) = (area.x as i32 + (x + drift).rem_euclid(w), area.y as i32 + y);
                    if y == top {
                        put_bg(buf, area, px, py, '▄', edge, buf[(px as u16, py as u16)].bg);
                        continue;
                    }
                    let window = (x - bx) % 2 == 1 && (y - top) % 2 == 0 && x < bx + bw - 1;
                    // fewer windows are lit by day
                    let lit = window && self.lit[(y * w + x) as usize] && ((x * 31 + y * 17) % 100) as f32 >= day * 85.0;
                    let (ch, fg) = if lit { ('▪', theme.yellow) } else if window { ('▪', mix(body, theme.bg, 0.5)) } else { (' ', body) };
                    put_bg(buf, area, px, py, ch, fg, body);
                }
            }
        }
        // a blinking aviation light on the tallest building
        if let Some((bx, bw, bh)) = tallest
            && (t * 1.2).fract() < 0.5 {
                put(buf, area, area.x as i32 + (bx + bw / 2 + drift).rem_euclid(w), area.y as i32 + h - bh - 1, '•', theme.red);
            }
    }
}

// ---------------------------------------------------------------- peaks

#[derive(Default)]
struct Peaks {
    size: (u16, u16),
    /// Ridge height per column for each layer, back to front.
    ridges: Vec<Vec<i32>>,
    flakes: Vec<(f32, f32, f32)>,
    rng: Option<Rng>,
    last: f32,
}

impl Scene for Peaks {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let rng = self.rng.get_or_insert_with(Rng::seeded);
        let (w, h) = (area.width as i32, area.height as i32);
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.ridges = (0..3)
                .map(|layer| {
                    let phases: Vec<f32> = (0..4).map(|_| rng.float() * 100.0).collect();
                    let base = h as f32 * (0.35 + layer as f32 * 0.17);
                    let amp = h as f32 * (0.22 - layer as f32 * 0.05);
                    (0..w)
                        .map(|x| {
                            let x = x as f32;
                            let n = (x * 0.021 + phases[0]).sin() * 0.5
                                + (x * 0.047 + phases[1]).sin() * 0.3
                                + (x * 0.11 + phases[2]).sin() * 0.15
                                + (x * 0.23 + phases[3]).sin() * 0.05;
                            (base - n * amp) as i32
                        })
                        .collect()
                })
                .collect();
            self.flakes = (0..(w * h / 40)).map(|_| (rng.float() * w as f32, rng.float() * h as f32, 0.5 + rng.float())).collect();
        }
        let dt = delta(&mut self.last, t);

        // a brighter sky by day
        let day = cx.signals.daylight;
        let sky_top = mix(theme.bg, mix(theme.bg, theme.blue, 0.35), day);
        let sky_low = mix(mix(theme.bg, theme.blue, 0.3), mix(theme.bg, theme.cyan, 0.55), day);
        for y in 0..h {
            let color = mix(sky_top, sky_low, y as f32 / h as f32);
            for x in 0..w {
                buf[((area.x as i32 + x) as u16, (area.y as i32 + y) as u16)].set_bg(color);
            }
        }
        let layers = [
            (mix(theme.bg, theme.blue, 0.45), mix(theme.blue, Color::Rgb(255, 255, 255), 0.5)),
            (mix(theme.bg, theme.blue, 0.28), mix(theme.blue, Color::Rgb(255, 255, 255), 0.25)),
            (mix(theme.bg, theme.surface, 0.9), theme.dim),
        ];
        for (layer, ridge) in self.ridges.iter().enumerate() {
            let (fill, line) = layers[layer];
            let peak = ridge.iter().min().copied().unwrap_or(0);
            // parallax: nearer ridges move more when the workspace changes
            let shift = (cx.signals.workspace * (3.0 + layer as f32 * 5.0)) as i32;
            let at = |x: i32| ridge[(x + shift).rem_euclid(w) as usize];
            for x in 0..w {
                let top = at(x);
                let prev = at(x - 1);
                let next = at(x + 1);
                let ch = if next < top { '/' } else if prev < top { '\\' } else if next > top || prev > top { '^' } else { '_' };
                // snow on the high parts of the back ridges
                let snowy = layer < 2 && top - peak < (h / 12).max(2);
                let line_color = if snowy { Color::Rgb(245, 248, 255) } else { line };
                for y in top.max(0)..h {
                    let (c, fg) = if y == top {
                        (ch, line_color)
                    } else if snowy && y - top <= 1 {
                        ('▒', Color::Rgb(225, 230, 240))
                    } else {
                        (' ', fill)
                    };
                    put_bg(buf, area, area.x as i32 + x, area.y as i32 + y, c, fg, fill);
                }
            }
        }
        for flake in &mut self.flakes {
            flake.1 += dt * 3.0 * flake.2;
            flake.0 += (t * 0.8 + flake.2 * 10.0).sin() * dt * 1.5;
            if flake.1 >= h as f32 {
                *flake = (rng.float() * w as f32, 0.0, flake.2);
            }
            let ch = if flake.2 > 1.2 { '*' } else if flake.2 > 0.8 { '·' } else { '.' };
            put(buf, area, area.x as i32 + flake.0 as i32, area.y as i32 + flake.1 as i32, ch, Color::Rgb(235, 240, 255));
        }
    }
}

// ---------------------------------------------------------------- waves

struct Waves;

impl Scene for Waves {
    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme) = (cx.t, cx.theme);
        let (w, h) = (area.width as i32, area.height as i32);
        let horizon = h * 11 / 20;
        let sun_x = w / 2;
        let r = (h / 5).max(3) as f32;
        // the sun rises with the day and sets into the sea at night
        let sun_y = horizon - ((cx.signals.daylight - 0.5) * 2.0 * r).round() as i32;
        let glow = mix(theme.accent, theme.magenta, 0.4);

        for y in 0..horizon {
            let k = y as f32 / horizon as f32;
            let color = mix(theme.bg, glow, k.powi(3) * 0.8);
            for x in 0..w {
                buf[((area.x as i32 + x) as u16, (area.y as i32 + y) as u16)].set_bg(color);
            }
        }
        // a striped retro sun sitting on the horizon
        for dy in -(r as i32)..=(r as i32) {
            let y = sun_y + dy;
            if y > horizon {
                continue;
            }
            let stripe = dy > -(r as i32) / 2 && (dy + (t * 2.0) as i32).rem_euclid(3) == 0;
            if stripe {
                continue;
            }
            for dx in -(r as i32 * 2)..=(r as i32 * 2) {
                let d = ((dx as f32 / 2.0).powi(2) + (dy as f32).powi(2)).sqrt();
                if d <= r {
                    let color = mix(theme.yellow, theme.red, -dy as f32 / r);
                    put(buf, area, area.x as i32 + sun_x + dx, area.y as i32 + y, '█', color);
                }
            }
        }
        // ocean with the sun's reflection
        let water = mix(theme.bg, theme.blue, 0.25);
        for y in horizon..h {
            let depth = (y - horizon) as f32 / (h - horizon).max(1) as f32;
            for x in 0..w {
                let (px, py) = (area.x as i32 + x, area.y as i32 + y);
                let fx = x as f32;
                let wave = (fx * 0.15 / (0.3 + depth) - t * 1.5 + y as f32 * 0.9).sin()
                    + (fx * 0.05 + t * 0.7 + y as f32).sin() * 0.5;
                let reflect = (x - sun_x).abs() as f32 <= r * 2.0 * (1.0 - depth * 0.5) && wave > 0.2;
                let ch = if wave > 0.9 { '~' } else if wave > 0.2 { '-' } else { ' ' };
                let fg = if reflect { mix(theme.yellow, theme.accent, depth) } else { mix(theme.blue, theme.cyan, depth * 0.5) };
                put_bg(buf, area, px, py, ch, fg, mix(water, theme.bg, depth * 0.6));
            }
        }
    }
}

// ---------------------------------------------------------------- bars

/// The audio spectrum as bars rising from a mirrored floor, falling back to
/// a slow wave while nothing plays.
#[derive(Default)]
struct Bars {
    /// Smoothed level of each column.
    levels: Vec<f32>,
}

const EIGHTHS: [char; 9] = [' ', '▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];

impl Scene for Bars {
    fn wants_audio(&self) -> bool {
        true
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        let (t, theme, signals) = (cx.t, cx.theme, cx.signals);
        let (w, h) = (area.width as usize, area.height as usize);
        // a bar every other column
        let bars = w.div_ceil(2);
        self.levels.resize(bars, 0.0);
        let silent = signals.spectrum.iter().all(|l| *l < 0.02);
        for (i, level) in self.levels.iter_mut().enumerate() {
            let target = if silent {
                // breathing while nothing plays
                ((i as f32 * 0.25 + t * 1.2).sin() * 0.5 + 0.5) * 0.12
            } else {
                let at = i * signals.spectrum.len() / bars.max(1);
                signals.spectrum.get(at).copied().unwrap_or(0.0)
            };
            *level = if target > *level { target } else { (*level - cx.dt * 0.8).max(target) };
        }
        // the floor two thirds down, bars above, their reflection below
        let floor = h * 2 / 3;
        let gain = cx.param("gain", 1.0) as f32;
        let palette = [theme.blue, theme.cyan, theme.green, theme.yellow, theme.accent, theme.red];
        for (i, level) in self.levels.iter().enumerate() {
            let x = (i * 2) as i32;
            let eighths = ((level * gain).min(1.0) * floor as f32 * 8.0) as usize;
            for row in 0..floor {
                let fill = eighths.saturating_sub(row * 8).min(8);
                if fill == 0 {
                    break;
                }
                let k = row as f32 / floor.max(1) as f32;
                let at = k * (palette.len() - 1) as f32;
                let color = mix(palette[at as usize], palette[(at as usize + 1).min(palette.len() - 1)], at.fract());
                put(buf, area, area.x as i32 + x, area.y as i32 + (floor - 1 - row) as i32, EIGHTHS[fill], color);
                // the reflection, fainter, shrinking downwards
                let mirror = floor + row;
                if mirror < h && row < h - floor {
                    put(buf, area, area.x as i32 + x, area.y as i32 + mirror as i32, '▀', mix(theme.bg, color, 0.3 * (1.0 - k)));
                }
            }
        }
    }
}

