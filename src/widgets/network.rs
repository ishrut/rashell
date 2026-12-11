//! The network connection. Click for networks: devices, wifi on/off,
//! VPNs, a hotspot, and the wifi networks in range (scanned while the popup
//! is open). Enter or a click connects, asking for a password (and an
//! identity for enterprise networks) when needed.

use crate::widgets::kit::api::network::{AccessPoint, Enterprise, HotspotConfig, Network, NetworkAction};
use crate::widgets::kit::api::{NetworkScan, Shell};
use crate::widgets::kit::icons::signal_bars;
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{ellipsize, scroll_offset, scrollbar};
use crate::widgets::kit::RequestId;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "network",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
hotspot_ssid = ""   # defaults to rashell-<host>
"#,
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    hotspot_ssid: String,
}

/// What a click in the popup refers to.
#[derive(Debug, Clone, PartialEq)]
enum Hit {
    Disconnect(String),
    Wifi,
    Vpn(String, bool),
    Hotspot,
    AccessPoint(usize),
}

/// A text field being filled in.
#[derive(Debug, Clone, PartialEq)]
enum Prompt {
    Password { ssid: String, text: String },
    Enterprise { ssid: String, identity: String, password: String, on_password: bool },
    Hotspot { text: String },
}

impl Prompt {
    fn field(&mut self) -> &mut String {
        match self {
            Prompt::Password { text, .. } | Prompt::Hotspot { text } => text,
            Prompt::Enterprise { identity, password, on_password, .. } => {
                if *on_password {
                    password
                } else {
                    identity
                }
            }
        }
    }

    /// Clears secrets from memory.
    fn wipe(&mut self) {
        let wipe = |s: &mut String| {
            // SAFETY: zeros are valid UTF-8
            unsafe { s.as_bytes_mut().fill(0) };
            s.clear();
        };
        match self {
            Prompt::Password { text, .. } | Prompt::Hotspot { text } => wipe(text),
            Prompt::Enterprise { password, .. } => wipe(password),
        }
    }
}

pub struct NetworkWidget {
    params: Params,
    hits: Vec<Hit>,
    selected: usize,
    offset: usize,
    prompt: Option<Prompt>,
    /// The connection attempt running, and its message.
    pending: Option<RequestId>,
    message: Option<String>,
}

impl NetworkWidget {
    fn network(ctx: &Ctx<Self>) -> Option<&Network> {
        ctx.state::<Network>().filter(|n| n.available)
    }

    fn label(ctx: &Ctx<Self>) -> Option<(String, Color)> {
        let net = Self::network(ctx)?;
        let theme = ctx.theme();
        let icons = theme.icons();
        Some(match net.primary() {
            Some(d) if d.kind == "wifi" => {
                let bars = signal_bars(theme.icon_set, net.wifi_signal().unwrap_or(0));
                (format!(" {bars} {} ", ellipsize(&d.connection, 16)), theme.green)
            }
            Some(_) => (format!(" {} eth ", icons.ethernet), theme.green),
            None => (format!(" {} offline ", icons.offline), theme.red),
        })
    }

    fn hit(&mut self, hit: Hit) -> u64 {
        self.hits.push(hit);
        self.hits.len() as u64 - 1
    }

    fn connect(&mut self, ctx: &mut Ctx<Self>, ap: &AccessPoint) {
        if ap.in_use {
            return;
        }
        if ap.enterprise && !ap.saved {
            self.prompt = Some(Prompt::Enterprise { ssid: ap.ssid.clone(), identity: String::new(), password: String::new(), on_password: false });
        } else if ap.secure && !ap.saved {
            self.prompt = Some(Prompt::Password { ssid: ap.ssid.clone(), text: String::new() });
        } else {
            self.message = Some(format!("connecting to {}…", ap.ssid));
            self.pending = Some(ctx.request(NetworkAction::Connect { ssid: ap.ssid.clone(), password: None }));
        }
    }

    fn submit(&mut self, ctx: &mut Ctx<Self>) {
        let Some(mut prompt) = self.prompt.take() else { return };
        let action = match &prompt {
            Prompt::Password { ssid, text } => {
                self.message = Some(format!("connecting to {ssid}…"));
                NetworkAction::Connect { ssid: ssid.clone(), password: Some(text.clone()) }
            }
            Prompt::Enterprise { ssid, identity, password, on_password: false } => {
                // identity typed, now the password
                self.prompt = Some(Prompt::Enterprise { ssid: ssid.clone(), identity: identity.clone(), password: password.clone(), on_password: true });
                return;
            }
            Prompt::Enterprise { ssid, identity, password, .. } => {
                self.message = Some(format!("connecting to {ssid}…"));
                let credentials = Enterprise { method: "peap".into(), identity: identity.clone(), password: password.clone(), phase2: None };
                NetworkAction::ConnectEnterprise { ssid: ssid.clone(), credentials }
            }
            Prompt::Hotspot { text } => {
                let ssid = if self.params.hotspot_ssid.is_empty() {
                    format!("rashell-{}", ctx.state::<Shell>().map(|s| s.host.clone()).unwrap_or_default())
                } else {
                    self.params.hotspot_ssid.clone()
                };
                self.message = Some(format!("starting hotspot {ssid}…"));
                NetworkAction::Hotspot(Some(HotspotConfig { ssid, password: text.clone() }))
            }
        };
        prompt.wipe();
        self.pending = Some(ctx.request(action));
    }

    fn click(&mut self, ctx: &mut Ctx<Self>, hit: Hit) {
        let Some(net) = Self::network(ctx).cloned() else { return };
        match hit {
            Hit::Disconnect(device) => ctx.act_or_log(NetworkAction::Disconnect(device)),
            Hit::Wifi => ctx.act_or_log(NetworkAction::SetWifi(!net.wifi_enabled)),
            Hit::Vpn(name, active) => {
                self.pending = Some(ctx.request(NetworkAction::SetConnection { name, active: !active }));
            }
            Hit::Hotspot if net.hotspot => ctx.act_or_log(NetworkAction::Hotspot(None)),
            Hit::Hotspot => self.prompt = Some(Prompt::Hotspot { text: String::new() }),
            Hit::AccessPoint(i) => {
                self.selected = i;
                if let Some(ap) = net.access_points.get(i) {
                    self.connect(ctx, ap);
                }
            }
        }
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let icons = theme.icons();
        let Some(net) = Self::network(ctx).cloned() else {
            ui.empty(buf, area, icons.offline, "NetworkManager is unavailable");
            return;
        };
        // the devices, with what they're connected to
        let mut y = 0;
        for device in net.devices.iter().filter(|d| d.kind != "other") {
            if y >= area.height {
                return;
            }
            let connected = device.state == "connected";
            let icon = if device.kind == "wifi" { icons.wifi } else { icons.ethernet };
            let icon = Span::styled(icon, Style::new().fg(if connected { theme.green } else { theme.dim }));
            let label = if device.connection.is_empty() { device.kind.clone() } else { device.connection.clone() };
            let row = Rect::new(0, y, area.width, 1);
            let detail = if connected { Span::raw("") } else { ui.dim(device.state.clone()) };
            ui.item(buf, row, icon, if connected { ui.text(label) } else { ui.dim(label) }, detail, u64::MAX, false);
            if connected {
                let id = self.hit(Hit::Disconnect(device.name.clone()));
                let label = format!("{} disconnect", icons.disconnect);
                ui.button(buf, area.width.saturating_sub(label.chars().count() as u16 + 3), y, &label, id, false);
            }
            y += 1;
        }

        y += 1;
        let mut x = 1;
        if net.devices.iter().any(|d| d.kind == "wifi") {
            let id = self.hit(Hit::Wifi);
            let wifi = if net.wifi_enabled { format!("{} wi-fi", icons.wifi) } else { format!("{} wi-fi off", icons.wifi_off) };
            x += ui.button(buf, x, y, &wifi, id, net.wifi_enabled) + 1;
            let id = self.hit(Hit::Hotspot);
            x += ui.button(buf, x, y, &format!("{} hotspot", icons.hotspot), id, net.hotspot) + 1;
        }
        for vpn in &net.vpns {
            let id = self.hit(Hit::Vpn(vpn.name.clone(), vpn.active));
            x += ui.button(buf, x, y, &format!("{} {}", icons.vpn, ellipsize(&vpn.name, 12)), id, vpn.active) + 1;
        }
        y += 2;

        if let Some(prompt) = &self.prompt {
            let (title, field, masked) = match prompt {
                Prompt::Password { ssid, text } => (format!("Password for {ssid}"), text.clone(), true),
                Prompt::Hotspot { text } => ("Hotspot password (8+ characters)".to_string(), text.clone(), true),
                Prompt::Enterprise { ssid, identity, on_password: false, .. } => (format!("Identity for {ssid}"), identity.clone(), false),
                Prompt::Enterprise { ssid, password, .. } => (format!("Password for {ssid}"), password.clone(), true),
            };
            ui.heading(buf, 0, y, area.width, icons.lock, &title);
            let shown = if masked { "•".repeat(field.chars().count()) } else { field };
            let field_row = Rect::new(0, y + 2, area.width, 1).intersection(area);
            buf.set_style(field_row, Style::new().bg(theme.surface));
            let line = Line::from(vec![ui.text(format!(" {shown}")), Span::styled("▏", Style::new().fg(theme.accent))]);
            if !field_row.is_empty() {
                buf.set_line(0, field_row.y, &line, area.width);
            }
            ui.hints(buf, area.bottom().saturating_sub(1), &[(icons.enter, "continue"), ("esc", "cancel")]);
            return;
        }

        if !net.access_points.is_empty() || net.wifi_enabled {
            ui.heading(buf, 0, y, area.width, icons.wifi, "Wi-Fi networks");
            y += 1;
        }
        let list_h = area.height.saturating_sub(y + 2) as usize;
        self.selected = self.selected.min(net.access_points.len().saturating_sub(1));
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        let width = area.width.saturating_sub(u16::from(net.access_points.len() > list_h));
        scrollbar(buf, Rect::new(width, y, 1, list_h as u16), first, list_h, net.access_points.len(), theme.accent, theme.border);
        for (row, (i, ap)) in net.access_points.iter().enumerate().skip(first).take(list_h).enumerate() {
            let color = if ap.in_use { theme.green } else { theme.accent };
            let icon = Span::styled(signal_bars(theme.icon_set, ap.signal), Style::new().fg(color));
            let mut detail = String::new();
            if ap.saved {
                detail.push_str(icons.star);
                detail.push_str("  ");
            }
            if ap.secure {
                detail.push_str(icons.lock);
            }
            let label = if ap.in_use { Span::styled(ap.ssid.clone(), Style::new().fg(theme.green)) } else { ui.text(ap.ssid.clone()) };
            let id = self.hit(Hit::AccessPoint(i));
            ui.item(buf, Rect::new(0, y + row as u16, width, 1), icon, label, ui.dim(detail.trim_end().to_string()), id, i == self.selected);
        }
        if net.access_points.is_empty() && net.wifi_enabled {
            ui.empty(buf, Rect::new(0, y, area.width, list_h as u16), icons.refresh, "Looking for networks…");
        }
        match self.message.as_ref().or(net.message.as_ref()) {
            Some(message) if area.height > 0 => {
                buf.set_stringn(1, area.height - 1, ellipsize(message, area.width.saturating_sub(1) as usize), area.width as usize, Style::new().fg(theme.yellow));
            }
            _ => ui.hints(buf, area.bottom().saturating_sub(1), &[(icons.enter, "connect"), ("esc", "close")]),
        }
    }
}

impl RashellWidget for NetworkWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Network>();
        ctx.subscribe::<Shell>();
        NetworkWidget { params: ctx.params().unwrap_or_default(), hits: Vec::new(), selected: 0, offset: 0, prompt: None, pending: None, message: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::No
            }
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                // scan while the list is shown
                ctx.subscribe::<NetworkScan>();
                self.message = None;
                Redraw::Yes
            }
            Event::SurfaceClosed(_) => {
                if ctx.popups().next().is_none() {
                    ctx.unsubscribe::<NetworkScan>();
                    if let Some(mut prompt) = self.prompt.take() {
                        prompt.wipe();
                    }
                }
                Redraw::No
            }
            Event::Reply { request, result } if Some(request) == self.pending => {
                self.pending = None;
                self.message = match result {
                    Ok(crate::widgets::kit::api::Reply::Message(m)) => Some(m),
                    Ok(_) => None,
                    Err(e) => Some(e),
                };
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(hit), .. } if popup(ctx, surface) => {
                if let Some(hit) = self.hits.get(hit as usize).cloned() {
                    self.click(ctx, hit);
                }
                Redraw::Yes
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.selected = (self.selected as i32 + steps).max(0) as usize;
                Redraw::Yes
            }
            Event::Key { surface, key } => {
                if let Some(prompt) = &mut self.prompt {
                    match key.code {
                        KeyCode::Esc => {
                            prompt.wipe();
                            self.prompt = None;
                        }
                        KeyCode::Enter => self.submit(ctx),
                        KeyCode::Backspace => {
                            prompt.field().pop();
                        }
                        KeyCode::Char(c) => prompt.field().push(c),
                        _ => {}
                    }
                    return Redraw::Yes;
                }
                match key.code {
                    KeyCode::Esc => ctx.close_popup(surface),
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected += 1,
                    KeyCode::Char('w') => self.click(ctx, Hit::Wifi),
                    KeyCode::Enter => {
                        let ap = Self::network(ctx).and_then(|n| n.access_points.get(self.selected)).cloned();
                        if let Some(ap) = ap {
                            self.connect(ctx, &ap);
                        }
                    }
                    _ => {}
                }
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let mut spec = PopupSpec::new(format!("{} Network", ctx.theme().icons().wifi), (56, 22));
                // Esc first cancels a password prompt
                spec.esc_closes = false;
                ctx.toggle_popup(spec);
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
            self.hits.clear();
            self.popup(ctx, buf, ui);
            return;
        }
        if let Some((label, color)) = Self::label(ctx) {
            ui.segment(buf, 0, 0, &[Span::styled(label, Style::new().fg(color))], Some(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::network::{Connection, Device};
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::messages::Input;
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        let ap = |ssid: &str, signal, in_use, secure, enterprise| AccessPoint { ssid: ssid.into(), signal, secure, in_use, saved: in_use, enterprise };
        StateUpdate::Network(Network {
            available: true,
            wifi_enabled: true,
            devices: vec![Device { name: "wlan0".into(), kind: "wifi".into(), state: "connected".into(), connection: "home".into() }],
            access_points: vec![ap("home", 80, true, true, false), ap("cafe", 40, false, true, false), ap("work", 60, false, true, true)],
            vpns: vec![Connection { name: "office".into(), kind: "wireguard".into(), active: false }],
            hotspot: false,
            message: None,
        })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<NetworkWidget>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<NetworkWidget>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn prompts_for_passwords() {
        let mut h = Harness::<NetworkWidget>::new("{}");
        h.state(state());
        assert!(text(&h.render_bar((40, 1)))[0].contains("home"));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (56, 22));
        let list = text(&h.render(popup)).join("\n");
        assert!(list.contains("cafe") && list.contains("office") && list.contains("Wi-Fi networks"), "{list}");
        h.nerd();
        let title = format!("{} Network", h.ctx().theme().icons().wifi);
        h.preview(popup, &title, "network");
        // select cafe, which needs a password
        h.input(popup, Input::Key(Key::new(KeyCode::Down)));
        h.input(popup, Input::Key(Key::new(KeyCode::Enter)));
        for c in "secret".chars() {
            h.input(popup, Input::Key(Key::new(KeyCode::Char(c))));
        }
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("Password for cafe") && shown.contains("••••••") && !shown.contains("secret"), "{shown}");
        h.input(popup, Input::Key(Key::new(KeyCode::Esc)));
        assert!(h.widget().prompt.is_none());
        // an enterprise network asks for an identity first
        h.input(popup, Input::Key(Key::new(KeyCode::Down)));
        h.input(popup, Input::Key(Key::new(KeyCode::Enter)));
        assert!(text(&h.render(popup)).join("\n").contains("Identity for work"));
    }
}
