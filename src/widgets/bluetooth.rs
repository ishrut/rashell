//! Bluetooth: the connected device, or on/off. Click for devices. `scan`
//! (or `s`) looks for nearby devices for a minute, marked `new`; a click
//! or Enter connects or disconnects one (pairing and trusting a new one
//! first), `t` toggles trust, `x` forgets a device, `p` toggles the power.
//! The wheel scrolls the list, the pointer selects.

use crate::widgets::kit::api::bluetooth::{Bluetooth, BluetoothAction, Device};
use crate::widgets::kit::api::BluetoothScan;
use std::time::Duration;

use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{ellipsize, scroll_offset};
use crate::widgets::kit::{RequestId, TimerId};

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
const SCAN: u64 = u64::MAX - 1;
/// How long a scan runs.
const SCAN_FOR: Duration = Duration::from_secs(60);

pub struct BluetoothWidget {
    selected: usize,
    offset: usize,
    /// The view follows the selection (keys), else keeps the wheel's offset.
    follow: bool,
    /// While scanning: the timer that stops it.
    scanning: Option<TimerId>,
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

    /// Starts or stops looking for nearby devices.
    fn set_scanning(&mut self, ctx: &mut Ctx<Self>, on: bool) {
        match (on, self.scanning.take()) {
            (true, None) => {
                ctx.subscribe::<BluetoothScan>();
                self.scanning = Some(ctx.after(SCAN_FOR));
            }
            (true, Some(timer)) => self.scanning = Some(timer),
            (false, Some(timer)) => {
                ctx.cancel(timer);
                ctx.unsubscribe::<BluetoothScan>();
            }
            (false, None) => {}
        }
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let icons = theme.icons();
        let Some(bt) = Self::state(ctx) else {
            ui.empty(buf, area, icons.bluetooth_off, "No Bluetooth adapter");
            return;
        };
        let power = if bt.powered { format!("{} on", icons.bluetooth) } else { format!("{} off", icons.bluetooth_off) };
        let x = 1 + ui.button(buf, 1, 0, &power, POWER, bt.powered);
        if bt.powered {
            let scan = if self.scanning.is_some() { format!("{} scanning…", icons.refresh) } else { format!("{} scan", icons.refresh) };
            ui.button(buf, x + 1, 0, &scan, SCAN, self.scanning.is_some());
        }
        let list_h = area.height.saturating_sub(4) as usize;
        self.selected = self.selected.min(bt.devices.len().saturating_sub(1));
        let first = if self.follow { scroll_offset(&mut self.offset, self.selected, list_h) } else { self.offset.min(bt.devices.len().saturating_sub(list_h)) };
        self.offset = first;
        crate::widgets::kit::ui::scrollbar(buf, Rect::new(area.width.saturating_sub(1), 2, 1, list_h as u16), first, list_h, bt.devices.len(), theme.accent, theme.border);
        let width = area.width.saturating_sub(u16::from(bt.devices.len() > list_h));
        for (row, (i, device)) in bt.devices.iter().enumerate().skip(first).take(list_h).enumerate() {
            let busy = self.busy.as_ref().is_some_and(|(p, _)| *p == device.path);
            let (color, state) = if busy {
                (theme.yellow, "…")
            } else if device.connected {
                (theme.green, "connected")
            } else if device.paired {
                (theme.accent, "paired")
            } else {
                // found by a scan: a click pairs and connects it
                (theme.dim, "new")
            };
            let icon = Span::styled(kind_icon(icons, device.icon.as_deref()), Style::new().fg(color));
            let mut detail = String::new();
            if let Some(battery) = device.battery {
                detail.push_str(&format!("{battery}%  "));
            }
            if device.trusted {
                detail.push_str(&format!("{}  ", icons.star));
            }
            detail.push_str(state);
            ui.item(buf, Rect::new(0, 2 + row as u16, width, 1), icon, ui.text(device.name.clone()), Span::styled(detail, Style::new().fg(if device.connected { theme.green } else { theme.dim })), i as u64, i == self.selected);
        }
        if bt.devices.is_empty() {
            let (icon, text) = match (bt.powered, self.scanning.is_some()) {
                (false, _) => (icons.bluetooth_off, "Bluetooth is off"),
                (true, true) => (icons.refresh, "Looking for devices…"),
                (true, false) => (icons.bluetooth, "No devices: scan to find some"),
            };
            ui.empty(buf, Rect::new(0, 2, area.width, list_h as u16), icon, text);
        }
        if let Some(message) = &self.message {
            if area.height > 0 {
                buf.set_stringn(1, area.height - 1, ellipsize(message, area.width.saturating_sub(1) as usize), area.width as usize, Style::new().fg(theme.yellow));
            }
        } else {
            ui.hints(buf, area.bottom().saturating_sub(1), &[(icons.enter, "connect"), ("s", "scan"), ("t", "trust"), ("x", "forget")]);
        }
    }
}

/// The icon of a kind of device (BlueZ's `Icon`, freedesktop names).
pub(crate) fn kind_icon(icons: &'static Icons, kind: Option<&str>) -> &'static str {
    match kind.unwrap_or("") {
        "audio-headphones" => icons.headphones,
        "audio-headset" => icons.headset,
        "audio-card" | "audio-speakers" => icons.speaker,
        "input-gaming" => icons.gamepad,
        "input-mouse" | "input-tablet" => icons.mouse,
        "input-keyboard" => icons.keyboard,
        "phone" => icons.phone,
        "computer" => icons.computer,
        _ => icons.bluetooth,
    }
}

impl RashellWidget for BluetoothWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Bluetooth>();
        BluetoothWidget { selected: 0, offset: 0, follow: true, scanning: None, busy: None, message: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        let powered = Self::state(ctx).is_some_and(|b| b.powered);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::SurfaceClosed(_) => {
                if ctx.popups().next().is_none() {
                    self.set_scanning(ctx, false);
                }
                Redraw::Yes
            }
            // the scan's minute is over
            Event::Timer(timer) if self.scanning == Some(timer) => {
                self.scanning = None;
                ctx.unsubscribe::<BluetoothScan>();
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(SCAN), .. } if popup(ctx, surface) => {
                let on = self.scanning.is_none();
                self.set_scanning(ctx, on);
                Redraw::Yes
            }
            Event::Hover { surface, hit: Some(i), .. } if popup(ctx, surface) && i < SCAN => {
                self.selected = i as usize;
                self.follow = false;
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
            // the wheel scrolls the list; the pointer keeps selecting
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.offset = (self.offset as i64 + i64::from(steps)).max(0) as usize;
                self.follow = false;
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.selected = self.selected.saturating_sub(1);
                        self.follow = true;
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.selected += 1;
                        self.follow = true;
                    }
                    KeyCode::Enter => self.toggle(ctx, self.selected),
                    KeyCode::Char('s') => {
                        let on = self.scanning.is_none();
                        self.set_scanning(ctx, on);
                    }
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
                ctx.toggle_popup(PopupSpec::new(format!("{} Bluetooth", ctx.theme().icons().bluetooth), (50, 16)));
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
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::{Harness, text};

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
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (50, 16));
        let rows = text(&h.render(popup));
        assert!(rows[2].contains("headphones") && rows[2].contains("80%  ★  connected") && rows[3].contains("speaker") && rows[3].ends_with("new ") && rows[0].contains(" scan "), "{rows:?}");
        h.nerd();
        let title = format!("{} Bluetooth", h.ctx().theme().icons().bluetooth);
        h.preview(popup, &title, "bluetooth");
    }

    #[test]
    fn the_scan_button_looks_for_a_minute() {
        use crate::widgets::kit::api::TopicKind;
        use crate::widgets::kit::messages::WidgetMsg;
        let mut h = Harness::<BluetoothWidget>::new("{}");
        h.state(state());
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (48, 16));
        h.render(popup);
        h.take_sent();
        let click = |surface| Event::Click { surface, pos: Position::new(14, 0), button: Button::Left, hit: Some(SCAN) };
        h.event(click(popup));
        assert!(h.take_sent().contains(&WidgetMsg::Subscribe(TopicKind::BluetoothScan)), "scanning starts");
        assert!(text(&h.render(popup))[0].contains("scanning…"));
        // the minute is over: it stops
        let timer = h.widget().scanning.unwrap();
        h.event(Event::Timer(timer));
        assert!(h.widget().scanning.is_none());
        assert!(h.take_sent().contains(&WidgetMsg::Unsubscribe(TopicKind::BluetoothScan)), "scanning stops");
        assert!(text(&h.render(popup))[0].contains(" scan "));
    }
}
