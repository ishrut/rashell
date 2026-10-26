use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow, scroll_offset};
use crate::services::bluetooth;
use crate::ui::{self, Click};

#[derive(Default)]
pub struct Bluetooth {
    selected: usize,
    offset: usize,
    /// Device being connected or disconnected.
    busy: Option<String>,
}

#[derive(Clone)]
pub enum Action {
    Power,
    Scan,
    Device(usize),
}

impl Bluetooth {
    fn act(&mut self, ctx: &Ctx, action: Action) {
        let s = &ctx.services;
        let bt = s.shared.lock().bluetooth.clone();
        let Some(adapter) = bt.adapter.clone() else { return };
        match action {
            Action::Power => s.act(&s.bluetooth, move || bluetooth::set_powered(&adapter, !bt.powered)),
            Action::Scan => s.act(&s.bluetooth, move || bluetooth::set_discovering(&adapter, !bt.discovering)),
            Action::Device(i) => {
                let Some(device) = bt.devices.get(i).cloned() else { return };
                self.busy = Some(device.path.clone());
                s.act(&s.bluetooth, move || bluetooth::toggle_connection(&device));
            }
        }
    }
}

impl Content for Bluetooth {
    type Action = Action;

    fn title(&self) -> String {
        "bluetooth".into()
    }

    fn size(&self) -> (u16, u16) {
        (48, 16)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let bt = &d.status.bluetooth;
        if bt.adapter.is_none() {
            f.render_widget(Paragraph::new("no bluetooth adapter").style(Style::new().fg(theme.dim)), area);
            return;
        }
        let power = if bt.powered { "on" } else { "off" };
        let mut x = area.x;
        x += d.button(f, x, area.y, &format!("power: {power}"), Action::Power, bt.powered) + 1;
        if bt.powered {
            let scan = if bt.discovering { "scanning…" } else { "scan" };
            d.button(f, x, area.y, scan, Action::Scan, bt.discovering);
        }

        let list_h = area.height.saturating_sub(3) as usize;
        self.selected = self.selected.min(bt.devices.len().saturating_sub(1));
        let first = scroll_offset(&mut self.offset, self.selected, list_h);
        let icons = d.icons;
        for (row, (i, device)) in bt.devices.iter().enumerate().skip(first).take(list_h).enumerate() {
            if self.busy.as_ref() == Some(&device.path) && device.connected {
                self.busy = None;
            }
            let state = if self.busy.as_ref() == Some(&device.path) {
                d.colored("…", theme.yellow)
            } else if device.connected {
                d.colored(icons.dot, theme.green)
            } else if device.paired {
                d.dim(icons.dot)
            } else {
                d.dim("○")
            };
            let battery = device.battery.map(|b| format!(" {b}%")).unwrap_or_default();
            let name_w = (area.width as usize).saturating_sub(4 + battery.len());
            let spans = vec![d.text(" "), state, d.text(format!(" {}", ui::ellipsize(&device.name, name_w))), d.dim(battery)];
            d.row(f, Rect::new(area.x, area.y + 2 + row as u16, area.width, 1), spans, Action::Device(i), i == self.selected);
        }
        if bt.devices.is_empty() {
            f.render_widget(Paragraph::new("no devices, try scanning").style(Style::new().fg(theme.dim)), Rect::new(area.x, area.y + 2, area.width, 1));
        }
        let help = " enter connect/disconnect · s scan · p power";
        f.render_widget(Paragraph::new(help).style(Style::new().fg(theme.dim)), Rect::new(area.x, area.bottom() - 1, area.width, 1));
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected += 1,
            KeyCode::Enter => self.act(ctx, Action::Device(self.selected)),
            KeyCode::Char('s') => self.act(ctx, Action::Scan),
            KeyCode::Char('p') => self.act(ctx, Action::Power),
            _ => {}
        }
        Flow::Continue
    }

    fn click(&mut self, action: Action, _: Click, ctx: &Ctx) -> Flow {
        if let Action::Device(i) = action {
            self.selected = i;
        }
        self.act(ctx, action);
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, _: &Ctx) {
        self.selected = (self.selected as i32 + steps).max(0) as usize;
    }
}
