use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow, scroll_offset};
use crate::icons;
use crate::services::network::{self, AccessPoint};
use crate::ui::{self, Click};

#[derive(Default)]
pub struct Network {
    selected: usize,
    offset: usize,
    /// Network the password is being typed for, and the password.
    prompt: Option<(AccessPoint, String)>,
}

#[derive(Clone)]
pub enum Action {
    Wifi,
    Disconnect(String),
    AccessPoint(usize),
}

impl Network {
    fn connect(&mut self, ctx: &Ctx, ap: AccessPoint, password: Option<String>) {
        let s = &ctx.services;
        s.shared.lock().network.message = Some(format!("connecting to {}…", ap.ssid));
        let shared = s.shared.clone();
        s.act(&s.network, move || {
            let message = network::connect(&ap, password.as_deref());
            shared.lock().network.message = Some(message);
        });
    }

    fn activate(&mut self, ctx: &Ctx, index: usize) {
        let ap = ctx.services.shared.lock().network.access_points.get(index).cloned();
        let Some(ap) = ap else { return };
        if ap.in_use {
            return;
        }
        if ap.secure && !ap.saved {
            self.prompt = Some((ap, String::new()));
        } else {
            self.connect(ctx, ap, None);
        }
    }
}

impl Drop for Network {
    fn drop(&mut self) {
        // do not leave a typed password in memory
        if let Some((_, password)) = &mut self.prompt {
            unsafe { password.as_bytes_mut().fill(0) };
        }
    }
}

impl Content for Network {
    type Action = Action;

    fn title(&self) -> String {
        "network".into()
    }

    fn size(&self) -> (u16, u16) {
        (54, 20)
    }

    fn typing(&self) -> bool {
        self.prompt.is_some()
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let net = &d.status.network;
        if !net.available {
            f.render_widget(Paragraph::new("NetworkManager (nmcli) is unavailable").style(Style::new().fg(theme.dim)), area);
            return;
        }

        let mut y = area.y;
        for device in &net.devices {
            let color = if device.state == "connected" { theme.green } else { theme.dim };
            let conn = if device.connection.is_empty() { "-".to_string() } else { device.connection.clone() };
            let line = Line::from(vec![
                d.colored(format!("{:<9}", device.kind), theme.accent),
                d.colored(format!("{:<13}", ui::ellipsize(&device.state, 12)), color),
                d.text(ui::ellipsize(&conn, area.width.saturating_sub(36) as usize)),
            ]);
            f.render_widget(Paragraph::new(line), Rect::new(area.x, y, area.width, 1));
            if device.state == "connected" {
                d.button(f, area.right().saturating_sub(12), y, "disconnect", Action::Disconnect(device.name.clone()), false);
            }
            y += 1;
        }

        if !net.devices.iter().any(|dev| dev.kind == "wifi") {
            return;
        }
        y += 1;
        let wifi = if net.wifi_enabled { "wi-fi: on" } else { "wi-fi: off" };
        d.button(f, area.x, y, wifi, Action::Wifi, net.wifi_enabled);
        y += 2;

        if let Some((ap, password)) = &self.prompt {
            let masked = "•".repeat(password.chars().count());
            let lines = vec![
                Line::from(d.text(format!("password for {}", ap.ssid))),
                Line::from(vec![d.colored("> ", theme.accent), d.text(masked), d.colored("▏", theme.accent)]),
                Line::from(d.dim("enter connect · esc cancel")),
            ];
            f.render_widget(Paragraph::new(lines), Rect::new(area.x, y, area.width, 3));
            return;
        }

        let list_h = area.bottom().saturating_sub(y + 1) as usize;
        self.selected = self.selected.min(net.access_points.len().saturating_sub(1));
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        let set = d.icons;
        for (row, (i, ap)) in net.access_points.iter().enumerate().skip(first).take(list_h).enumerate() {
            let bars = icons::signal_bars(crate::config::IconSet::Unicode, ap.signal);
            let flags = format!("{}{}", if ap.secure { set.lock } else { " " }, if ap.saved { "★" } else { " " });
            let color = if ap.in_use { theme.green } else { theme.fg };
            let spans = vec![
                d.colored(format!(" {bars} "), color),
                d.colored(format!("{:<width$}", ui::ellipsize(&ap.ssid, area.width as usize - 12), width = area.width as usize - 12), color),
                d.dim(flags),
            ];
            d.row(f, Rect::new(area.x, y + row as u16, area.width, 1), spans, Action::AccessPoint(i), i == self.selected);
        }
        if net.access_points.is_empty() && net.wifi_enabled {
            f.render_widget(Paragraph::new("scanning…").style(Style::new().fg(theme.dim)), Rect::new(area.x, y, area.width, 1));
        }
        if let Some(message) = &net.message {
            let rect = Rect::new(area.x, area.bottom() - 1, area.width, 1);
            f.render_widget(Paragraph::new(ui::ellipsize(message, area.width as usize)).style(Style::new().fg(theme.yellow)), rect);
        }
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        if let Some((_, password)) = &mut self.prompt {
            match &key.code {
                KeyCode::Esc => self.prompt = None,
                KeyCode::Backspace => {
                    password.pop();
                }
                KeyCode::Enter => {
                    if let Some((ap, password)) = self.prompt.take() {
                        self.connect(ctx, ap, Some(password));
                    }
                }
                KeyCode::Char(c) => password.push(*c),
                _ => {}
            }
            return Flow::Continue;
        }
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected += 1,
            KeyCode::Enter => self.activate(ctx, self.selected),
            KeyCode::Char('w') => return self.click(Action::Wifi, Click::Left, ctx),
            _ => {}
        }
        Flow::Continue
    }

    fn click(&mut self, action: Action, _: Click, ctx: &Ctx) -> Flow {
        let s = &ctx.services;
        match action {
            Action::Wifi => {
                let enabled = s.shared.lock().network.wifi_enabled;
                s.act(&s.network, move || network::set_wifi(!enabled));
            }
            Action::Disconnect(device) => s.act(&s.network, move || network::disconnect(&device)),
            Action::AccessPoint(i) => {
                self.selected = i;
                self.activate(ctx, i);
            }
        }
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, _: &Ctx) {
        self.selected = (self.selected as i32 + steps).max(0) as usize;
    }
}
