//! The power profile (power-profiles-daemon): click for the next one.
//! Hidden without power-profiles-daemon.

use crate::widgets::sdk::api::hardware::{Power, PowerAction};
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "power-profile",
    surfaces: &["bar"],
    launcher: None,
    params: r#"

"#,
};

pub struct PowerProfile;

impl PowerProfile {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(profile) = ctx.state::<Power>().and_then(|p| p.profile.clone()) else { return Vec::new() };
        let theme = ctx.theme();
        let icons = theme.icons();
        let (icon, color) = match profile.as_str() {
            "power-saver" => (icons.power_saver, theme.green),
            "performance" => (icons.performance, theme.red),
            _ => (icons.balanced, theme.fg),
        };
        vec![Span::styled(format!(" {icon} "), Style::new().fg(color))]
    }
}

impl RashellWidget for PowerProfile {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Power>();
        PowerProfile
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Click { .. } | Event::Scroll { .. } => {
                let next = ctx.state::<Power>().and_then(|p| {
                    let i = p.profiles.iter().position(|x| Some(x) == p.profile.as_ref())?;
                    p.profiles.get((i + 1) % p.profiles.len()).cloned()
                });
                if let Some(next) = next {
                    ctx.act_or_log(PowerAction::SetProfile(next));
                }
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&Self::spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &Self::spans(ctx), Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        Harness::<PowerProfile>::new("{}").assert_any_size();
        let state = StateUpdate::Power(Power { batteries: vec![], on_battery: false, profile: Some("performance".into()), profiles: vec!["balanced".into(), "performance".into()], can_hibernate: false });
        let mut h = Harness::<PowerProfile>::new("{}");
        h.state(state).assert_any_size();
        assert!(h.render_bar((10, 1)).area.width >= 3);
    }
}
