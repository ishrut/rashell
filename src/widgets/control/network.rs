//! Network: wifi on or off, the networks nearby (and a password prompt), VPNs and the hotspot.

use super::*;

impl ControlCenter {
    pub(super) fn draw_network(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(net) = ctx.state::<Network>() else { return };
        if !net.available {
            heading(buf, 3, "NetworkManager isn't running", &theme);
            return;
        }
        let mut y = 2;
        if let Some(prompt) = &self.prompt {
            heading(buf, y, &format!("connect to {}", prompt.ssid), &theme);
            y += 2;
            let mut fields = Vec::new();
            if prompt.enterprise {
                fields.push(("identity", prompt.identity.clone(), 0));
            }
            fields.push(("password", "•".repeat(prompt.password.chars().count()), 1));
            for (label, value, field) in fields {
                let cursor = if prompt.field == field { "▏" } else { "" };
                let style = if prompt.field == field { Style::new().fg(theme.accent) } else { theme.dimmed() };
                buf.set_line(1, y, &Line::from(vec![Span::styled(format!("{label:<10}"), style), ui.text(value), Span::styled(cursor, Style::new().fg(theme.accent))]), area.width.saturating_sub(1));
                y += 1;
            }
            if y + 1 < area.height {
                buf.set_stringn(1, y + 1, "enter connect · tab next field · esc cancel", area.width as usize, theme.dimmed());
            }
            return;
        }
        let toggle = ui.button(buf, 1, y, if net.wifi_enabled { "wifi on" } else { "wifi off" }, id(TOGGLE, 0), net.wifi_enabled);
        if let Some(message) = &net.message {
            buf.set_stringn(toggle + 2, y, ellipsize(message, area.width.saturating_sub(toggle + 3) as usize), area.width as usize, Style::new().fg(theme.yellow));
        }
        y += 2;
        heading(buf, y, "networks", &theme);
        y += 1;
        let order = ap_order(net);
        let list_end = area.height.saturating_sub(4 + net.vpns.len() as u16).max(y.min(area.height));
        let rows = list_end.saturating_sub(y) as usize;
        let first = self.first_row(order.len(), rows);
        let width = area.width.saturating_sub(u16::from(order.len() > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, y, 1, rows as u16), first, rows, order.len(), theme.accent, theme.border);
        for (row, i) in order.iter().enumerate().skip(first).take(rows) {
            let ap = &net.access_points[*i];
            let mark = if ap.in_use { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            // the icon set's lock: a wide emoji here left its right half
            // on screen after switching tabs
            let lock = if ap.enterprise { " 802.1X".to_string() } else if ap.secure { format!(" {}", theme.icons().lock) } else { String::new() };
            let saved = if ap.saved && !ap.in_use { " saved" } else { "" };
            let line = Line::from(vec![mark, ui.text(ellipsize(&ap.ssid, (width as usize).saturating_sub(22))), ui.dim(format!("  {}%{lock}{saved}", ap.signal))]);
            ui.row(buf, Rect::new(0, y, width, 1), line, id(AP, *i), row == self.selected);
            y += 1;
        }
        if net.access_points.is_empty() && y < area.height {
            buf.set_stringn(1, y, if net.wifi_enabled { "scanning…" } else { "wifi is off" }, area.width as usize, theme.dimmed());
            y += 1;
        }
        y += 1;
        if y < area.height && (!net.vpns.is_empty() || self.params.hotspot_password.len() >= 8) {
            heading(buf, y, "vpn and hotspot", &theme);
            y += 1;
        }
        for (i, vpn) in net.vpns.iter().enumerate() {
            if y >= area.height {
                break;
            }
            let mark = if vpn.active { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            ui.row(buf, Rect::new(0, y, area.width, 1), Line::from(vec![mark, ui.text(vpn.name.clone()), ui.dim(format!("  {}", vpn.kind))]), id(VPN, i), false);
            y += 1;
        }
        if self.params.hotspot_password.len() >= 8 && y < area.height {
            let mark = if net.hotspot { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let line = Line::from(vec![mark, ui.text(format!("hotspot {}", self.params.hotspot_ssid))]);
            ui.row(buf, Rect::new(0, y, area.width, 1), line, id(VPN, net.vpns.len()), false);
        }
    }
}

/// The access points in the order the list shows them: the one in use,
/// then by signal.
pub(super) fn ap_order(net: &Network) -> Vec<usize> {
    let mut order: Vec<usize> = (0..net.access_points.len()).collect();
    order.sort_by_key(|i| (!net.access_points[*i].in_use, std::cmp::Reverse(net.access_points[*i].signal)));
    order
}
