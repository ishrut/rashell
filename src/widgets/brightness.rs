//! Display brightness: scroll to change it, click for a slider per display
//! (backlights, and external monitors when `ddcutil` is installed).
//! Hidden without a display it can change.

use crate::widgets::kit::api::hardware::{Brightness, BrightnessAction};
use crate::widgets::kit::api::ShellAction;
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{ellipsize, gauge};

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "brightness",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
step = 5
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    step: i8,
}

impl Default for Params {
    fn default() -> Self {
        Self { step: 5 }
    }
}

/// The dimming after a scroll (`steps` > 0 is down), `None` when the
/// hardware brightness should change instead.
fn dimming(dim: u8, lowest: bool, steps: i32) -> Option<u8> {
    match steps.signum() {
        1 if lowest || dim > 0 => Some((dim + 10).min(80)),
        -1 if dim > 0 => Some(dim.saturating_sub(10)),
        _ => None,
    }
}

pub struct BrightnessWidget {
    step: i8,
    /// Gauges of the last render: (display id, rect).
    gauges: Vec<(String, Rect)>,
}

impl BrightnessWidget {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(state) = ctx.state::<Brightness>() else { return Vec::new() };
        let Some(d) = state.displays.first() else { return Vec::new() };
        let theme = ctx.theme();
        if state.dim > 0 {
            // dimmed below the lowest brightness
            return vec![Span::styled(format!(" {} -{}% ", theme.icons().brightness, state.dim), Style::new().fg(theme.dim))];
        }
        vec![Span::styled(format!(" {} {}% ", theme.icons().brightness, d.percent), Style::new().fg(theme.yellow))]
    }
}

impl RashellWidget for BrightnessWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Brightness>();
        BrightnessWidget { step: ctx.params::<Params>().unwrap_or_default().step, gauges: Vec::new() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.step = ctx.params::<Params>().unwrap_or_default().step;
                Redraw::No
            }
            Event::Click { surface, pos, hit: Some(i), .. } if popup(ctx, surface) => {
                if let Some((id, rect)) = self.gauges.get(i as usize).cloned() {
                    let percent = (u32::from(pos.x.saturating_sub(rect.x)) * 100 / u32::from(rect.width.max(1))) as u8;
                    ctx.act_or_log(BrightnessAction::Set(Some(id), percent.max(1)));
                }
                Redraw::No
            }
            Event::Scroll { surface, steps, hit, .. } => {
                let id = if popup(ctx, surface) { hit.and_then(|i| self.gauges.get(i as usize)).map(|(id, _)| id.clone()) } else { None };
                let state = ctx.state::<Brightness>().cloned().unwrap_or_default();
                let lowest = state.displays.first().is_some_and(|d| d.percent <= 1);
                match dimming(state.dim, lowest, steps) {
                    // below the lowest brightness, software dimming takes over
                    Some(dim) if id.is_none() => ctx.act_or_log(ShellAction::Dim(dim)),
                    _ => ctx.act_or_log(BrightnessAction::Change(id, -(steps.signum() as i8) * self.step)),
                }
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let rows = ctx.state::<Brightness>().map_or(1, |b| b.displays.len().max(1));
                ctx.toggle_popup(PopupSpec::new("brightness", (48, rows as u16)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() { surface.max } else { surface.extent(&Self::spans(ctx)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if !surface.is_popup() {
            ui.segment(buf, 0, 0, &Self::spans(ctx), Some(u64::MAX));
            return;
        }
        let theme = *ui.theme();
        self.gauges.clear();
        let w = buf.area.width;
        for (row, d) in ctx.state::<Brightness>().map(|b| b.displays.clone()).unwrap_or_default().iter().enumerate() {
            let y = row as u16;
            if y >= buf.area.height {
                break;
            }
            let label_w = (w / 3).clamp(6, 16).min(w);
            buf.set_stringn(0, y, ellipsize(&d.name, label_w as usize - 1), label_w as usize, theme.text());
            let gauge_w = w.saturating_sub(label_w + 6);
            let mut x = label_w;
            for span in gauge(gauge_w, f32::from(d.percent) / 100.0, theme.yellow, theme.border) {
                let (nx, _) = buf.set_span(x, y, &span, w.saturating_sub(x));
                x = nx;
            }
            buf.set_stringn(x, y, format!("{:>4}%", d.percent), w.saturating_sub(x) as usize, Style::new().fg(theme.yellow));
            let rect = Rect::new(label_w, y, gauge_w, 1).intersection(buf.area);
            ui.hit(rect, self.gauges.len() as u64);
            self.gauges.push((d.id.clone(), rect));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::hardware::Display;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        let state = StateUpdate::Brightness(Brightness { displays: vec![Display { id: "backlight:x".into(), name: "intel_backlight".into(), percent: 40 }], dim: 0 });
        assert_eq!(dimming(0, false, 1), None);
        assert_eq!(dimming(0, true, 1), Some(10));
        assert_eq!(dimming(10, true, -1), Some(0));
        assert_eq!(dimming(0, true, -1), None);
        assert_eq!(dimming(80, true, 1), Some(80));
        Harness::<BrightnessWidget>::new("{}").assert_any_size().assert_popup_any_size();
        let mut h = Harness::<BrightnessWidget>::new("{}");
        h.state(state).assert_any_size().assert_popup_any_size();
        assert!(text(&h.render_bar((20, 1)))[0].contains("40%"));
    }
}
