//! Bluetooth: on or off, and the devices: connect, pair, trust, forget.

use super::*;

impl ControlCenter {
    pub(super) fn draw_bluetooth(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(bt) = ctx.state::<Bluetooth>() else { return };
        if !bt.available {
            heading(buf, 3, "no bluetooth adapter", &theme);
            return;
        }
        let mut y = 2;
        let w = ui.button(buf, 1, y, if bt.powered { "bluetooth on" } else { "bluetooth off" }, id(TOGGLE, 1), bt.powered);
        if bt.discovering {
            buf.set_stringn(w + 2, y, "searching…", area.width as usize, theme.dimmed());
        }
        y += 2;
        let rows = area.height.saturating_sub(y) as usize;
        let first = self.first_row(bt.devices.len(), rows);
        let width = area.width.saturating_sub(u16::from(bt.devices.len() > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, y, 1, rows as u16), first, rows, bt.devices.len(), theme.accent, theme.border);
        let area = Rect { width, ..area };
        for (i, device) in bt.devices.iter().enumerate().skip(first).take(rows) {
            let mark = if device.connected { Span::styled(" ● ", Style::new().fg(theme.green)) } else { ui.dim(" ○ ") };
            let battery = device.battery.map(|b| format!(" {b}%")).unwrap_or_default();
            let buttons_w = 26;
            let name = ellipsize(&device.name, (area.width as usize).saturating_sub(buttons_w + 8));
            ui.row(buf, Rect::new(0, y, area.width.saturating_sub(buttons_w as u16), 1), Line::from(vec![mark, ui.text(name), ui.dim(battery)]), id(BT, i), i == self.selected);
            let mut x = area.width.saturating_sub(buttons_w as u16);
            if !device.paired {
                x += ui.button(buf, x, y, "pair", id(BT_PAIR, i), false) + 1;
            }
            x += ui.button(buf, x, y, if device.trusted { "trusted" } else { "trust" }, id(BT_TRUST, i), device.trusted) + 1;
            if device.paired {
                ui.button(buf, x, y, "forget", id(BT_FORGET, i), false);
            }
            y += 1;
        }
        if bt.devices.is_empty() && y < area.height {
            buf.set_stringn(1, y, if bt.powered { "no devices yet" } else { "bluetooth is off" }, area.width as usize, theme.dimmed());
        }
    }
}
