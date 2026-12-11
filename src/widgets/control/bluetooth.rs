//! Bluetooth: on or off, and the devices: connect, pair, trust, forget.

use super::*;

impl ControlCenter {
    pub(super) fn draw_bluetooth(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let icons = theme.icons();
        let area = buf.area;
        let Some(bt) = ctx.state::<Bluetooth>() else { return };
        if !bt.available {
            ui.empty(buf, Rect::new(0, 2, area.width, area.height.saturating_sub(2)), icons.bluetooth_off, "No Bluetooth adapter");
            return;
        }
        let mut y = 2;
        let power = if bt.powered { format!("{} on", icons.bluetooth) } else { format!("{} off", icons.bluetooth_off) };
        let w = ui.button(buf, 1, y, &power, id(TOGGLE, 1), bt.powered);
        if bt.discovering {
            buf.set_stringn(w + 3, y, format!("{} searching…", icons.refresh), area.width as usize, theme.dimmed());
        }
        y += 2;
        let rows = area.height.saturating_sub(y) as usize;
        let first = self.first_row(bt.devices.len(), rows);
        let width = area.width.saturating_sub(u16::from(bt.devices.len() > rows));
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(width, y, 1, rows as u16), first, rows, bt.devices.len(), theme.accent, theme.border);
        for (i, device) in bt.devices.iter().enumerate().skip(first).take(rows) {
            let color = if device.connected { theme.green } else if device.paired { theme.accent } else { theme.dim };
            let icon = Span::styled(crate::widgets::bluetooth::kind_icon(icons, device.icon.as_deref()), Style::new().fg(color));
            let battery = device.battery.map(|b| format!("{b}%")).unwrap_or_default();
            // the actions: pair, trust and forget chips
            let pair = format!("{} pair", icons.link);
            let trust = format!("{} trust", icons.star);
            let forget = format!("{} forget", icons.trash);
            let buttons_w = [&pair, &trust, &forget].iter().map(|b| b.chars().count() as u16 + 3).sum::<u16>();
            ui.item(buf, Rect::new(0, y, width.saturating_sub(buttons_w), 1), icon, ui.text(device.name.clone()), ui.dim(battery), id(BT, i), i == self.selected);
            let mut x = width.saturating_sub(buttons_w);
            if !device.paired {
                x += ui.button(buf, x, y, &pair, id(BT_PAIR, i), false) + 1;
            }
            x += ui.button(buf, x, y, &trust, id(BT_TRUST, i), device.trusted) + 1;
            if device.paired {
                ui.button(buf, x, y, &forget, id(BT_FORGET, i), false);
            }
            y += 1;
        }
        if bt.devices.is_empty() {
            let (icon, text) = if bt.powered { (icons.bluetooth, "No devices yet") } else { (icons.bluetooth_off, "Bluetooth is off") };
            ui.empty(buf, Rect::new(0, y, area.width, area.height.saturating_sub(y)), icon, text);
        }
    }
}
