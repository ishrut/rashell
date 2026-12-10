//! Bluetooth: the connected device, or on/off. Click for devices: nearby
//! devices are discovered while the popup is open. A click or Enter
//! connects or disconnects (pairing and trusting new devices), `t` toggles
//! trust, `x` forgets a device, `p` toggles the power.

use crate::widgets::sdk::api::bluetooth::{Bluetooth, BluetoothAction, Device};
use crate::widgets::sdk::api::BluetoothScan;
use crate::widgets::sdk::prelude::*;
use crate::widgets::sdk::ui::{ellipsize, scroll_offset};
use crate::widgets::sdk::RequestId;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "bluetooth",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"

"#,
};

const POWER: u64 = u64::MAX;

pub struct BluetoothWidget {
    selected: usize,
    offset: usize,
    /// The device an action runs for, and that action.
    busy: Option<(String, RequestId)>,
    message: Option<String>,
}

impl BluetoothWidget {
    fn state(ctx: &Ctx<Self>) -> Option<&Bluetooth> {
        ctx.state::<Bluetooth>().filter(|b| b.available)
    }

    fn label(ctx: &Ctx<Self>) -> Option<(String, Color)> {
        let bt = Self::state(ctx)?;
        let theme = ctx.theme();
        let text = match bt.connected().count() {
            _ if !bt.powered => "off".to_string(),
            0 => "on".to_string(),
            1 => ellipsize(&bt.connected().next().map(|d| d.name.clone()).unwrap_or_default(), 14),
            n => n.to_string(),
        };
        let color = if bt.powered { theme.blue } else { theme.dim };
        Some((format!(" {} {text} ", theme.icons().bluetooth), color))
    }

    fn device(ctx: &Ctx<Self>, index: usize) -> Option<Device> {
        Self::state(ctx)?.devices.get(index).cloned()
    }

    fn toggle(&mut self, ctx: &mut Ctx<Self>, index: usize) {
        let Some(device) = Self::device(ctx, index) else { return };
        let action = if device.connected {
            BluetoothAction::Disconnect(device.path.clone())
        } else if device.paired {
            BluetoothAction::Connect(device.path.clone())
        } else {
            BluetoothAction::Pair(device.path.clone())
        };
        self.message = None;
        self.busy = Some((device.path, ctx.request(action)));
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(bt) = Self::state(ctx) else {
            buf.set_stringn(0, 0, "no bluetooth adapter", area.width as usize, theme.dimmed());
            return;
        };
        let x = ui.button(buf, 0, 0, if bt.powered { "power: on" } else { "power: off" }, POWER, bt.powered);
        if bt.discovering && area.width > x + 1 {
            buf.set_stringn(x + 1, 0, "scanning…", (area.width - x - 1) as usize, theme.dimmed());
        }
        let list_h = area.height.saturating_sub(4) as usize;
        self.selected = self.selected.min(bt.devices.len().saturating_sub(1));
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        let icons = theme.icons();
        for (row, (i, device)) in bt.devices.iter().enumerate().skip(first).take(list_h).enumerate() {
            let busy = self.busy.as_ref().is_some_and(|(p, _)| *p == device.path);
            let state = if busy {
                Span::styled("…", Style::new().fg(theme.yellow))
            } else if device.connected {
                Span::styled(icons.dot, Style::new().fg(theme.green))
            } else if device.paired {
                ui.dim(icons.dot)
            } else {
                ui.dim("○")
            };
            let mut extra = device.battery.map(|b| format!(" {b}%")).unwrap_or_default();
            if device.trusted {
                extra.push_str(" ★");
            }
            let name_w = (area.width as usize).saturating_sub(4 + extra.chars().count());
            let line = Line::from(vec![ui.text(" "), state, ui.text(format!(" {}", ellipsize(&device.name, name_w))), ui.dim(extra)]);
            ui.row(buf, Rect::new(0, 2 + row as u16, area.width, 1), line, i as u64, i == self.selected);
        }
        if bt.devices.is_empty() && area.height > 2 {
            let text = if bt.powered { "looking for devices…" } else { "bluetooth is off" };
            buf.set_stringn(0, 2, text, area.width as usize, theme.dimmed());
        }
        if area.height > 0 {
            let help = self.message.clone().unwrap_or_else(|| " enter connect · t trust · x forget · p power".into());
            let style = if self.message.is_some() { Style::new().fg(theme.yellow) } else { theme.dimmed() };
            buf.set_stringn(0, area.height - 1, ellipsize(&help, area.width as usize), area.width as usize, style);
        }
    }
}

impl RashellWidget for BluetoothWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Bluetooth>();
        BluetoothWidget { selected: 0, offset: 0, busy: None, message: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        let powered = Self::state(ctx).is_some_and(|b| b.powered);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                // discover devices while the list is shown
                ctx.subscribe::<BluetoothScan>();
                Redraw::Yes
            }
            Event::SurfaceClosed(_) => {
                if ctx.popups().next().is_none() {
                    ctx.unsubscribe::<BluetoothScan>();
                }
                Redraw::No
            }
            Event::Reply { request, result } if self.busy.as_ref().is_some_and(|(_, r)| *r == request) => {
                self.busy = None;
                self.message = result.err();
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(POWER), .. } if popup(ctx, surface) => {
                ctx.act_or_log(BluetoothAction::SetPowered(!powered));
                Redraw::No
            }
            Event::Click { surface, hit: Some(i), .. } if popup(ctx, surface) => {
                self.selected = i as usize;
                self.toggle(ctx, i as usize);
                Redraw::Yes
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.selected = (self.selected as i32 + steps).max(0) as usize;
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected += 1,
                    KeyCode::Enter => self.toggle(ctx, self.selected),
                    KeyCode::Char('p') => ctx.act_or_log(BluetoothAction::SetPowered(!powered)),
                    KeyCode::Char('t') => {
                        if let Some(d) = Self::device(ctx, self.selected) {
                            ctx.act_or_log(BluetoothAction::SetTrusted(d.path, !d.trusted));
                        }
                    }
                    KeyCode::Char('x') => {
                        if let Some(d) = Self::device(ctx, self.selected) {
                            ctx.act_or_log(BluetoothAction::Remove(d.path));
                        }
                    }
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Click { button: Button::Right, .. } => {
                ctx.act_or_log(BluetoothAction::SetPowered(!powered));
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                self.message = None;
                ctx.toggle_popup(PopupSpec::new("bluetooth", (48, 16)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        match Self::label(ctx) {
            Some((label, _)) => surface.extent(&[Span::raw(label)]),
            None => (0, 0),
        }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.popup(ctx, buf, ui);
        } else if let Some((label, color)) = Self::label(ctx) {
            ui.segment(buf, 0, 0, &[Span::styled(label, Style::new().fg(color))], Some(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::{Harness, text};

    fn state() -> StateUpdate {
        let device = |name: &str, connected, paired| Device {
            path: format!("/org/bluez/hci0/{name}"),
            name: name.into(),
            icon: None,
            connected,
            paired,
            trusted: paired,
            battery: connected.then_some(80),
        };
        StateUpdate::Bluetooth(Bluetooth { available: true, powered: true, discovering: true, devices: vec![device("headphones", true, true), device("speaker", false, false)] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<BluetoothWidget>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<BluetoothWidget>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn bar_and_list() {
        let mut h = Harness::<BluetoothWidget>::new("{}");
        h.state(state());
        assert!(text(&h.render_bar((40, 1)))[0].contains("headphones"));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (48, 16));
        let list = text(&h.render(popup)).join("\n");
        assert!(list.contains("headphones 80% ★") && list.contains("speaker") && list.contains("scanning"), "{list}");
    }
}
