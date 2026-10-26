use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;

use super::{Content, Ctx, Draw, Flow};
use crate::ui::{self, Click};

const ENTRIES: [(&str, bool); 6] = [
    // (label, needs confirmation)
    ("lock", false),
    ("monitors off", false),
    ("suspend", false),
    ("log out", true),
    ("reboot", true),
    ("shut down", true),
];

#[derive(Default)]
pub struct Power {
    selected: usize,
    /// Entry waiting for a second click to confirm.
    armed: Option<usize>,
}

impl Power {
    fn activate(&mut self, index: usize) -> Flow {
        if ENTRIES[index].1 && self.armed != Some(index) {
            self.armed = Some(index);
            return Flow::Continue;
        }
        match index {
            0 => crate::bar::spawn_self(&["lock"]),
            1 => crate::niri::action("PowerOffMonitors", serde_json::json!({})),
            2 => ui::spawn_detached("systemctl", &["suspend"]),
            3 => crate::niri::action("Quit", serde_json::json!({ "skip_confirmation": true })),
            4 => ui::spawn_detached("systemctl", &["reboot"]),
            _ => ui::spawn_detached("systemctl", &["poweroff"]),
        }
        Flow::Close
    }
}

impl Content for Power {
    type Action = usize;

    fn title(&self) -> String {
        "power".into()
    }

    fn size(&self) -> (u16, u16) {
        (26, ENTRIES.len() as u16 + 3)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<usize>) {
        let theme = *d.theme;
        for (i, (label, _)) in ENTRIES.iter().enumerate() {
            let rect = Rect::new(area.x, area.y + i as u16, area.width, 1);
            let text = if self.armed == Some(i) {
                d.colored(format!(" {label}? click again"), theme.red)
            } else {
                d.text(format!(" {label}"))
            };
            let marker = d.colored(if self.selected == i { "›" } else { " " }, theme.accent);
            d.row(f, rect, vec![marker, text], i, self.selected == i);
        }
        let help = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        f.render_widget(ratatui::widgets::Paragraph::new(" ↑↓ select · enter").style(ratatui::style::Style::new().fg(theme.dim)), help);
    }

    fn key(&mut self, key: &KeyEvent, _: &Ctx) -> Flow {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(ENTRIES.len() - 1),
            KeyCode::Enter => return self.activate(self.selected),
            _ => {}
        }
        if self.armed != Some(self.selected) {
            self.armed = None;
        }
        Flow::Continue
    }

    fn click(&mut self, index: usize, _: Click, _: &Ctx) -> Flow {
        self.selected = index;
        self.activate(index)
    }
}
