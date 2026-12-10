//! Whether the connection goes through a VPN: a closed padlock (green)
//! when it does, an open one (dimmed) when it doesn't. Status only: no
//! clicks, no popup.
//!
//! A VPN is up when NetworkManager has a VPN or WireGuard connection
//! active, or when a tunnel interface (`wg0`, `tun0`, `tailscale0`, …) is
//! up, which covers VPNs started outside NetworkManager.

use std::time::Duration;

use crate::widgets::kit::api::network::Network;
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "vpn",
    surfaces: &["bar"],
    launcher: None,
    params: r#"
"#,
};

/// `type` of interfaces without hardware addresses in `/sys/class/net`
/// (`ARPHRD_NONE`): tun devices and WireGuard.
const ARPHRD_NONE: &str = "65534";

/// Whether a tunnel interface is up, in `dir` (`/sys/class/net`).
fn tunnel_up(dir: &std::path::Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    entries.flatten().any(|entry| {
        let path = entry.path();
        let read = |file: &str| std::fs::read_to_string(path.join(file)).map(|s| s.trim().to_string()).unwrap_or_default();
        let tunnel = read("type") == ARPHRD_NONE || read("uevent").lines().any(|l| l == "DEVTYPE=wireguard");
        // tunnels report `unknown` while carrying traffic
        tunnel && matches!(read("operstate").as_str(), "up" | "unknown")
    })
}

pub struct Vpn {
    /// A tunnel interface is up.
    tunnel: bool,
}

impl Vpn {
    fn connected(&self, ctx: &Ctx<Self>) -> bool {
        self.tunnel || ctx.state::<Network>().is_some_and(|n| n.vpns.iter().any(|v| v.active))
    }

    fn spans(&self, ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        let icons = theme.icons();
        if self.connected(ctx) {
            vec![Span::styled(format!(" {} ", icons.lock), Style::new().fg(theme.green))]
        } else {
            vec![Span::styled(format!(" {} ", icons.unlocked), theme.dimmed())]
        }
    }
}

impl RashellWidget for Vpn {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Network>();
        // tunnels started outside NetworkManager don't announce themselves
        ctx.every(Duration::from_secs(5));
        Vpn { tunnel: tunnel_up(std::path::Path::new("/sys/class/net")) }
    }

    fn update(&mut self, _ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Timer(_) => {
                let tunnel = tunnel_up(std::path::Path::new("/sys/class/net"));
                let changed = tunnel != self.tunnel;
                self.tunnel = tunnel;
                changed.into()
            }
            Event::State(_) | Event::Theme => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&self.spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &self.spans(ctx), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::api::network::Connection;
    use crate::widgets::kit::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        Harness::<Vpn>::new("{}").assert_any_size();
    }

    #[test]
    fn a_padlock_closed_through_a_vpn() {
        let theme = Theme::default();
        let mut h = Harness::<Vpn>::new("{}");
        h.widget_mut().tunnel = false;
        let off = h.render_bar((10, 1));
        assert_eq!(text(&off)[0], format!(" {} ", theme.icons().unlocked));
        let net = Network { available: true, vpns: vec![Connection { name: "office".into(), kind: "wireguard".into(), active: true }], ..Default::default() };
        h.state(StateUpdate::Network(net));
        let on = h.render_bar((10, 1));
        assert_eq!(text(&on)[0], format!(" {} ", theme.icons().lock));
        assert_eq!(on[(1, 0)].fg, theme.green);
    }

    #[test]
    fn tunnels_are_found() {
        let dir = std::env::temp_dir().join(format!("rashell-vpn-{}", std::process::id()));
        let iface = |name: &str, kind: &str, state: &str| {
            let d = dir.join(name);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("type"), kind).unwrap();
            std::fs::write(d.join("operstate"), state).unwrap();
            std::fs::write(d.join("uevent"), "").unwrap();
        };
        iface("enp7s0", "1", "up");
        assert!(!tunnel_up(&dir), "ethernet isn't a tunnel");
        iface("wg0", "65534", "down");
        assert!(!tunnel_up(&dir), "a tunnel that is down");
        iface("tun0", "65534", "unknown");
        assert!(tunnel_up(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
