//! Palettes generated from pictures: the wallpaper image, or a frame of a
//! wallpaper scene.
//!
//! Colors are counted in a 4096-bin histogram. The background takes the hue
//! of the most common color, the accent the most colorful common one
//! (`seed`). Text and borders are tints of the background hue; the six named
//! colors keep their usual hues, pulled a little toward the accent so they
//! belong together, at lightnesses readable on the background (in the
//! spirit of matugen's roles, in HSL).

use std::path::Path;

use image::GenericImageView;
use ratatui::buffer::Buffer;
use ratatui::style::Color;

use super::palettes::Colors;

/// Hue (0 to 360), saturation and lightness (0 to 1).
pub fn to_hsl([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, s.clamp(0.0, 1.0), l)
}

pub fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u32;
    byte(r) << 16 | byte(g) << 8 | byte(b)
}

/// Moves hue `h` by `amount` (0 to 1) of the shortest way toward `to`.
fn pull(h: f32, to: f32, amount: f32) -> f32 {
    let diff = (to - h + 540.0).rem_euclid(360.0) - 180.0;
    (h + diff * amount).rem_euclid(360.0)
}

/// Dark and light palettes from weighted colors.
pub fn from_colors(colors: impl IntoIterator<Item = ([u8; 3], f32)>) -> (Colors, Colors) {
    // 16 levels per channel
    let mut bins = vec![(0.0f32, [0.0f32; 3]); 4096];
    for ([r, g, b], weight) in colors {
        let i = (usize::from(r) >> 4) << 8 | (usize::from(g) >> 4) << 4 | usize::from(b) >> 4;
        let bin = &mut bins[i];
        bin.0 += weight;
        bin.1[0] += f32::from(r) * weight;
        bin.1[1] += f32::from(g) * weight;
        bin.1[2] += f32::from(b) * weight;
    }
    let mut found: Vec<(f32, (f32, f32, f32))> = bins
        .into_iter()
        .filter(|(w, _)| *w > 0.0)
        .map(|(w, sum)| (w, to_hsl([(sum[0] / w) as u8, (sum[1] / w) as u8, (sum[2] / w) as u8])))
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let total: f32 = found.iter().map(|(w, _)| w).sum::<f32>().max(1.0);
    // the background: the most common color
    let (bg_h, bg_s) = found.first().map_or((30.0, 0.1), |(_, (h, s, _))| (*h, *s));
    // the accent: common and colorful, neither black nor white
    let seed = found
        .iter()
        .filter(|(_, (_, s, l))| *s > 0.15 && (0.15..0.9).contains(l))
        .max_by(|a, b| {
            // vivid and mid-light counts more than common
            let score = |(w, (_, s, l)): &(f32, (f32, f32, f32))| (w / total).powf(0.25) * s * s * (1.0 - (l - 0.5).abs() * 2.0);
            score(a).total_cmp(&score(b))
        })
        .map(|(_, hsl)| *hsl);
    let (seed_h, seed_s) = seed.map_or((bg_h, 0.5), |(h, s, _)| (h, s));
    let tint = bg_s.min(0.3);
    let accent_s = seed_s.clamp(0.45, 0.85);
    // red, green, yellow, blue, magenta, cyan
    let named = [355.0, 120.0, 45.0, 215.0, 300.0, 180.0].map(|h| pull(h, seed_h, 0.15));
    let build = |dark: bool| -> Colors {
        let (bg, surface, border, dim, fg, accent, color_l) = if dark { (0.09, 0.14, 0.24, 0.55, 0.88, 0.68, 0.68) } else { (0.95, 0.89, 0.78, 0.45, 0.18, 0.42, 0.40) };
        let n = |i: usize| from_hsl(named[i], 0.6, color_l);
        [
            from_hsl(bg_h, tint, bg),
            from_hsl(bg_h, tint, surface),
            from_hsl(bg_h, tint * 0.5, fg),
            from_hsl(bg_h, tint * 0.4, dim),
            from_hsl(bg_h, tint, border),
            from_hsl(seed_h, accent_s, accent),
            n(0),
            n(1),
            n(2),
            n(3),
            n(4),
            n(5),
        ]
    };
    (build(true), build(false))
}

/// Palettes from an image file.
pub fn from_image(path: &Path) -> Result<(Colors, Colors), String> {
    let image = crate::images::load(&crate::widgets::kit::image::ImageSource::File(path.to_string_lossy().into_owned()), "hicolor")?;
    let small = image.thumbnail(96, 96);
    let pixels = small.pixels().filter(|(_, _, p)| p.0[3] > 128).map(|(_, _, p)| ([p.0[0], p.0[1], p.0[2]], 1.0));
    Ok(from_colors(pixels.collect::<Vec<_>>()))
}

/// Palettes from a rendered frame: backgrounds count once, glyphs twice.
pub fn from_buffer(buf: &Buffer) -> (Colors, Colors) {
    let rgb = |c: Color| match c {
        Color::Rgb(r, g, b) => Some([r, g, b]),
        _ => None,
    };
    let mut colors = Vec::new();
    for cell in buf.content() {
        if let Some(bg) = rgb(cell.bg) {
            colors.push((bg, 1.0));
        }
        if cell.symbol() != " "
            && let Some(fg) = rgb(cell.fg)
        {
            colors.push((fg, 2.0));
        }
    }
    from_colors(colors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hsl_of(value: u32) -> (f32, f32, f32) {
        to_hsl([(value >> 16) as u8, (value >> 8) as u8, value as u8])
    }

    #[test]
    fn hsl_round_trips() {
        for value in [0x000000, 0xffffff, 0xff0000, 0x00ff80, 0x1d2021, 0xcba6f7] {
            let (h, s, l) = hsl_of(value);
            let back = from_hsl(h, s, l);
            for shift in [0, 8, 16] {
                assert!(((back >> shift & 0xff) as i32 - (value >> shift & 0xff) as i32).abs() <= 1, "{value:06x} -> {back:06x}");
            }
        }
        assert_eq!(pull(350.0, 10.0, 0.5), 0.0);
    }

    #[test]
    fn a_blue_picture_with_orange_gives_a_blue_theme_with_an_orange_accent() {
        // mostly dark blue, some orange
        let colors = std::iter::repeat_n(([20, 30, 60], 1.0), 900).chain(std::iter::repeat_n(([230, 120, 30], 1.0), 100));
        let (dark, light) = from_colors(colors);
        let (bg_h, _, bg_l) = hsl_of(dark[0]);
        assert!((200.0..250.0).contains(&bg_h) && bg_l < 0.15, "{bg_h} {bg_l}");
        let (accent_h, accent_s, _) = hsl_of(dark[5]);
        assert!((15.0..40.0).contains(&accent_h) && accent_s > 0.4, "{accent_h}");
        // light is light, text contrasts
        assert!(hsl_of(light[0]).2 > 0.9 && hsl_of(light[2]).2 < 0.3);
        assert!(hsl_of(dark[2]).2 > 0.8);
        // an empty picture still gives palettes
        let (d, _) = from_colors([]);
        assert!(hsl_of(d[0]).2 < 0.15);
    }

    #[test]
    fn frames_are_sampled() {
        let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 4, 1));
        // green backgrounds, one red glyph
        for x in 0..4 {
            buf[(x, 0)].set_bg(Color::Rgb(10, 60, 20)).set_fg(Color::Rgb(200, 40, 40)).set_symbol(if x == 0 { "#" } else { " " });
        }
        let (dark, _) = from_buffer(&buf);
        assert!((100.0..160.0).contains(&hsl_of(dark[0]).0));
    }
}
