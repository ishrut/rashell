//! Transitions between wallpapers, done on cells: the old frame and the
//! new scene's frames are combined for a moment.
//!
//! - `dissolve`: cells flip to the new frame in a random order;
//! - `wipe`: a bright edge sweeps across;
//! - `melt`: the old frame drips down, column by column;
//! - `scramble`: cells flicker through random glyphs before settling;
//! - `crt`: the old frame collapses into a line, the new one opens from it.

use ratatui::buffer::Buffer;
use ratatui::style::Color;

use super::mix;
use crate::core::config::Theme;

pub const KINDS: [&str; 5] = ["dissolve", "wipe", "melt", "scramble", "crt"];

/// A stable pseudo-random number (0 to 1) for a cell.
fn noise(x: u16, y: u16, salt: u32) -> f32 {
    let mut h = u32::from(x).wrapping_mul(0x9E37_79B1) ^ u32::from(y).wrapping_mul(0x85EB_CA77) ^ salt.wrapping_mul(0xC2B2_AE3D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    (h % 10_000) as f32 / 10_000.0
}

const GLYPHS: &[u8] = b"#%&@$*+=-:;!?<>/\\|01";

/// Combines `old` into `new` (the new scene's frame, drawn already) at
/// `progress` (0 to 1) of transition `kind`.
pub fn apply(kind: &str, progress: f32, old: &Buffer, new: &mut Buffer, theme: &Theme, salt: u32) {
    let area = new.area;
    if area.is_empty() || old.area != area {
        return;
    }
    let p = progress.clamp(0.0, 1.0);
    let (w, h) = (area.width, area.height);
    let at = |b: &Buffer, x: u16, y: u16| b.cell((area.x + x, area.y + y)).cloned();
    let edge = Color::Rgb(255, 255, 255);
    for y in 0..h {
        for x in 0..w {
            let (cx, cy) = (area.x + x, area.y + y);
            let n = noise(x, y, salt);
            let keep_old = match kind {
                "wipe" => {
                    let front = p * (f32::from(w) + 6.0) - 3.0;
                    let d = f32::from(x) - front;
                    if (0.0..2.0).contains(&d)
                        && let Some(cell) = new.cell_mut((cx, cy))
                    {
                        // the bright edge
                        cell.set_char(if d < 1.0 { '▌' } else { '░' }).set_fg(mix(theme.accent, edge, 0.4));
                        continue;
                    }
                    d >= 2.0
                }
                "melt" => {
                    // each column starts late by up to a third, then slides down
                    let delay = noise(x, 0, salt) * 0.35;
                    let fall = ((p - delay) / (1.0 - 0.35)).clamp(0.0, 1.0);
                    let shift = (fall * fall * f32::from(h + 1)) as u16;
                    if y >= shift {
                        // the old frame, moved down
                        if let (Some(src), Some(dst)) = (at(old, x, y - shift), new.cell_mut((cx, cy))) {
                            *dst = src;
                        }
                    }
                    continue;
                }
                "scramble" => {
                    let d = p - n;
                    if (0.0..0.12).contains(&d)
                        && let Some(cell) = new.cell_mut((cx, cy))
                    {
                        let g = GLYPHS[((n * 997.0 + p * 61.0) as usize) % GLYPHS.len()] as char;
                        let fg = if cell.fg == Color::Reset { theme.accent } else { cell.fg };
                        cell.set_char(g).set_fg(mix(fg, edge, 0.3));
                        continue;
                    }
                    d < 0.0
                }
                "crt" => {
                    // first half: the old frame squeezes into the middle row
                    // and fades; second half: the new one opens from it
                    let mid = f32::from(h) / 2.0;
                    let (frame, opening) = if p < 0.5 { (old, 1.0 - p * 2.0) } else { (&*new, (p - 0.5) * 2.0) };
                    let half = (mid * opening).max(0.5);
                    let dy = f32::from(y) + 0.5 - mid;
                    let cell = if dy.abs() <= half {
                        let src_y = (mid + dy / opening.max(0.02)).clamp(0.0, f32::from(h) - 1.0) as u16;
                        at(frame, x, src_y)
                    } else {
                        None
                    };
                    let glow = (1.0 - opening).powi(3);
                    if let Some(dst) = new.cell_mut((cx, cy)) {
                        match cell {
                            Some(mut c) => {
                                c.fg = mix(c.fg, edge, glow);
                                *dst = c;
                            }
                            None => {
                                dst.reset();
                                dst.set_bg(theme.bg);
                            }
                        }
                    }
                    continue;
                }
                // dissolve, and anything unknown
                _ => n > p,
            };
            if keep_old && let (Some(src), Some(dst)) = (at(old, x, y), new.cell_mut((cx, cy))) {
                *dst = src;
            }
        }
    }
}

/// The transition to use: the configured one, or a random one.
pub fn pick(configured: &str, seed: u64) -> Option<&'static str> {
    match configured {
        "none" | "" => None,
        "random" => Some(KINDS[(seed % KINDS.len() as u64) as usize]),
        name => KINDS.iter().find(|k| **k == name).copied().or(Some("dissolve")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::layout::Rect;

    fn frames(w: u16, h: u16) -> (Buffer, Buffer) {
        let area = Rect::new(0, 0, w, h);
        let mut old = Buffer::empty(area);
        let mut new = Buffer::empty(area);
        for y in 0..h {
            for x in 0..w {
                old[(x, y)].set_char('o');
                new[(x, y)].set_char('n');
            }
        }
        (old, new)
    }

    #[test]
    fn ends_on_the_new_frame_and_starts_on_the_old() {
        let theme = Theme::default();
        for kind in KINDS {
            let (old, new) = frames(20, 8);
            let mut start = new.clone();
            apply(kind, 0.0, &old, &mut start, &theme, 3);
            let olds = start.content().iter().filter(|c| c.symbol() == "o").count();
            assert!(olds > 20 * 8 / 2, "{kind} starts on the new frame ({olds})");
            let mut end = new.clone();
            apply(kind, 1.0, &old, &mut end, &theme, 3);
            assert!(end.content().iter().all(|c| c.symbol() != "o"), "{kind} keeps old cells at the end");
        }
    }

    #[test]
    fn any_size() {
        let theme = Theme::default();
        for kind in KINDS {
            for (w, h) in [(0, 0), (1, 1), (2, 3), (80, 24)] {
                let (old, mut new) = frames(w, h);
                for step in 0..=10 {
                    apply(kind, step as f32 / 10.0, &old, &mut new, &theme, 1);
                }
            }
        }
        assert_eq!(pick("none", 0), None);
        assert!(KINDS.contains(&pick("random", 7).unwrap()));
        assert_eq!(pick("wipe", 0), Some("wipe"));
    }
}
