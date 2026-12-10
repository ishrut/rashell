//! An audio visualizer: the spectrum of what plays. In the bar a strip of
//! bars, on the desktop and in its popup columns as tall as the surface.
//! Audio is only captured while the visualizer is shown.

use crate::widgets::sdk::api::Spectrum;
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "visualizer",
    surfaces: &["bar", "desktop", "popup"],
    launcher: None,
    params: r#"
width = 16         # cells in the bar
color = "accent"   # a theme color
hide_silent = true # hide in the bar when nothing plays
"#,
};

const EIGHTHS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    width: u16,
    color: String,
    hide_silent: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { width: 16, color: "accent".into(), hide_silent: true }
    }
}

pub struct Visualizer {
    params: Params,
}

/// `levels` resampled to `n` columns.
fn resample(levels: &[f32], n: usize) -> Vec<f32> {
    if levels.is_empty() || n == 0 {
        return vec![0.0; n];
    }
    (0..n)
        .map(|i| {
            let (a, b) = (i * levels.len() / n, ((i + 1) * levels.len()).div_ceil(n).max(i * levels.len() / n + 1));
            levels[a..b.min(levels.len())].iter().copied().fold(0.0, f32::max)
        })
        .collect()
}

impl Visualizer {
    fn color(&self, theme: &Theme) -> Color {
        match self.params.color.as_str() {
            "fg" => theme.fg,
            "red" => theme.red,
            "green" => theme.green,
            "yellow" => theme.yellow,
            "blue" => theme.blue,
            "magenta" => theme.magenta,
            "cyan" => theme.cyan,
            _ => theme.accent,
        }
    }

    fn silent(ctx: &Ctx<Self>) -> bool {
        ctx.state::<Spectrum>().is_none_or(|s| s.bars.iter().all(|l| *l < 0.02))
    }
}

impl RashellWidget for Visualizer {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Spectrum>();
        Visualizer { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Click { surface, .. } if ctx.surface(surface).is_some_and(SurfaceInfo::is_bar) => {
                ctx.toggle_popup(PopupSpec::new("visualizer", (64, 12)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if !surface.is_bar() {
            return surface.max;
        }
        if self.params.hide_silent && Self::silent(ctx) {
            return (0, 0);
        }
        if surface.is_vertical() { (surface.max.0, self.params.width.min(surface.max.1)) } else { (self.params.width.min(surface.max.0), 1.min(surface.max.1)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let area = buf.area;
        if area.is_empty() {
            return;
        }
        let style = Style::new().fg(self.color(ui.theme()));
        let levels = ctx.state::<Spectrum>().map(|s| s.bars.clone()).unwrap_or_default();
        if surface.is_bar() && surface.is_vertical() {
            // horizontal bars, one per row
            for (y, level) in resample(&levels, area.height as usize).into_iter().enumerate() {
                let len = (level * f32::from(area.width)).round() as usize;
                buf.set_stringn(0, y as u16, "█".repeat(len), area.width as usize, style);
            }
        } else {
            // columns of eighth blocks, `area.height` rows tall
            let rows = area.height as usize;
            for (x, level) in resample(&levels, area.width as usize).into_iter().enumerate() {
                let eighths = (level * (rows * 8) as f32).round() as usize;
                for row in 0..rows {
                    let fill = eighths.saturating_sub(row * 8).min(8);
                    if fill > 0 {
                        buf.set_string(x as u16, (rows - 1 - row) as u16, EIGHTHS[fill], style);
                    }
                }
            }
        }
        ui.hit(area, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        let spectrum = StateUpdate::Spectrum(Spectrum { bars: (0..48).map(|i| i as f32 / 48.0).collect() });
        Harness::<Visualizer>::new("{}").assert_any_size().assert_desktop_any_size().assert_popup_any_size();
        let mut h = Harness::<Visualizer>::new(r#"{"width":4}"#);
        h.state(spectrum).assert_any_size().assert_desktop_any_size().assert_popup_any_size();
        assert_eq!(text(&h.render_bar((10, 1))), ["▂▄▆█"]);
        assert_eq!(resample(&[0.1, 0.9], 4), vec![0.1, 0.1, 0.9, 0.9]);
    }
}
