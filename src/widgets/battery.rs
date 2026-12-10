//! The battery: level, charging, time left. Click for every battery
//! (peripherals too: mice, headsets) and the power profile. Hidden on
//! machines without a battery.

use crate::widgets::kit::api::hardware::{Battery, Power, PowerAction};
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "battery",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
warning = 20    # percent: yellow below
critical = 10   # percent: red below
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    warning: f32,
    critical: f32,
}

impl Default for Params {
    fn default() -> Self {
        Self { warning: 20.0, critical: 10.0 }
    }
}

/// `1h 05m` or `12m`.
fn duration(seconds: u64) -> String {
    let (h, m) = (seconds / 3600, seconds % 3600 / 60);
    if h > 0 { format!("{h}h {m:02}m") } else { format!("{m}m") }
}

pub struct BatteryWidget {
    params: Params,
}

impl BatteryWidget {
    fn color(&self, theme: &Theme, b: &Battery) -> Color {
        match b.percent {
            _ if b.state == "charging" || b.state == "full" => theme.green,
            p if p < self.params.critical => theme.red,
            p if p < self.params.warning => theme.yellow,
            _ => theme.fg,
        }
    }

    fn spans(&self, ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(b) = ctx.state::<Power>().and_then(Power::system) else { return Vec::new() };
        let theme = ctx.theme();
        let icons = theme.icons();
        let icon = if b.state == "charging" { icons.charging } else { icons.battery };
        vec![Span::styled(format!(" {icon} {:.0}% ", b.percent), Style::new().fg(self.color(theme, b)))]
    }

    fn popup(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let w = buf.area.width;
        let Some(power) = ctx.state::<Power>() else { return };
        let mut y = 0;
        for b in &power.batteries {
            if y >= buf.area.height {
                return;
            }
            let time = match (b.state.as_str(), b.time_to_empty, b.time_to_full) {
                ("discharging", Some(t), _) => format!(", {} left", duration(t)),
                ("charging", _, Some(t)) => format!(", full in {}", duration(t)),
                _ => String::new(),
            };
            let line = Line::from(vec![
                Span::styled(format!("{:>4.0}% ", b.percent), Style::new().fg(self.color(&theme, b))),
                ui.text(format!("{} ", crate::widgets::kit::ui::ellipsize(&b.name, 20))),
                ui.dim(format!("{} {}{time}", b.kind, b.state)),
            ]);
            buf.set_line(0, y, &line, w);
            y += 1;
        }
        if power.batteries.is_empty() && buf.area.height > 0 {
            buf.set_stringn(0, 0, "no batteries", w as usize, theme.dimmed());
            y = 1;
        }
        if !power.profiles.is_empty() && y + 2 <= buf.area.height {
            y += 1;
            let mut x = 0;
            for (i, profile) in power.profiles.iter().enumerate() {
                let active = power.profile.as_ref() == Some(profile);
                x += ui.button(buf, x, y, profile, i as u64, active) + 1;
            }
        }
    }
}

impl RashellWidget for BatteryWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Power>();
        BatteryWidget { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(i), .. } if popup(ctx, surface) => {
                let profile = ctx.state::<Power>().and_then(|p| p.profiles.get(i as usize).cloned());
                if let Some(profile) = profile {
                    ctx.act_or_log(PowerAction::SetProfile(profile));
                }
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let rows = ctx.state::<Power>().map_or(1, |p| p.batteries.len().max(1) + if p.profiles.is_empty() { 0 } else { 2 });
                ctx.toggle_popup(PopupSpec::new("power", (52, rows as u16)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() { surface.max } else { surface.extent(&self.spans(ctx)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.popup(ctx, buf, ui);
        } else {
            ui.segment(buf, 0, 0, &self.spans(ctx), Some(u64::MAX));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        let b = |name: &str, kind: &str, percent, system| Battery { name: name.into(), kind: kind.into(), percent, state: "discharging".into(), time_to_empty: Some(3900), time_to_full: None, system, capacity: None };
        StateUpdate::Power(Power { batteries: vec![b("BAT0", "battery", 8.0, true), b("MX Master", "mouse", 70.0, false)], on_battery: true, profile: Some("balanced".into()), profiles: vec!["power-saver".into(), "balanced".into()], can_hibernate: false })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<BatteryWidget>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<BatteryWidget>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn shows_levels() {
        let mut h = Harness::<BatteryWidget>::new("{}");
        assert_eq!(h.render_bar((40, 1)).area.width, 0, "no battery, no widget");
        h.state(state());
        assert!(text(&h.render_bar((40, 1)))[0].contains("8%"));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (52, 5));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("MX Master") && shown.contains("1h 05m left") && shown.contains("[balanced]"), "{shown}");
    }
}
