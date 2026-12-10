//! VPNs (NetworkManager VPN and WireGuard connections): the active one in
//! the bar, a click lists them to bring up or down. Hidden without VPNs.

use crate::widgets::kit::api::network::{Network, NetworkAction};
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "vpn",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"

"#,
};

pub struct Vpn;

impl Vpn {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(net) = ctx.state::<Network>().filter(|n| !n.vpns.is_empty()) else { return Vec::new() };
        let theme = ctx.theme();
        match net.vpns.iter().find(|v| v.active) {
            Some(v) => vec![Span::styled(format!(" {} {} ", theme.icons().vpn, v.name), Style::new().fg(theme.green))],
            None => vec![Span::styled(format!(" {} ", theme.icons().vpn), theme.dimmed())],
        }
    }
}

impl RashellWidget for Vpn {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Network>();
        Vpn
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Click { surface, hit: Some(i), .. } if popup(ctx, surface) => {
                if let Some(v) = ctx.state::<Network>().and_then(|n| n.vpns.get(i as usize)).cloned() {
                    ctx.request(NetworkAction::SetConnection { name: v.name, active: !v.active });
                }
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let rows = ctx.state::<Network>().map_or(1, |n| n.vpns.len().max(1));
                ctx.toggle_popup(PopupSpec::new("vpn", (36, rows as u16)));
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
        for (i, v) in ctx.state::<Network>().map(|n| n.vpns.clone()).unwrap_or_default().iter().enumerate() {
            let mark = if v.active { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            ui.row(buf, Rect::new(0, i as u16, buf.area.width, 1), Line::from(vec![mark, ui.text(v.name.clone()), ui.dim(format!("  {}", v.kind))]), i as u64, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::network::Connection;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        Harness::<Vpn>::new("{}").assert_any_size().assert_popup_any_size();
        let net = Network { available: true, vpns: vec![Connection { name: "office".into(), kind: "wireguard".into(), active: true }], ..Default::default() };
        let mut h = Harness::<Vpn>::new("{}");
        h.state(StateUpdate::Network(net)).assert_any_size().assert_popup_any_size();
        assert!(h.render_bar((30, 1)).area.width > 3);
    }
}
