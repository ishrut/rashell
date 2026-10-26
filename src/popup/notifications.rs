use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow};
use crate::services::notifications;
use crate::ui::{self, Click};

#[derive(Default)]
pub struct Notifications {
    /// Index of the first entry shown.
    offset: usize,
}

#[derive(Clone)]
pub enum Action {
    Dnd,
    Clear,
    Dismiss(u32),
}

/// Rows used by one entry: header, summary, body, spacing.
const ENTRY_ROWS: u16 = 4;

fn age(time: i64) -> String {
    let secs = (chrono::Local::now().timestamp() - time).max(0);
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

impl Content for Notifications {
    type Action = Action;

    fn title(&self) -> String {
        "notifications".into()
    }

    fn size(&self) -> (u16, u16) {
        (54, 24)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let center = &d.status.notifications;
        if !center.available {
            let text = vec![
                Line::from(d.text("the notification daemon is not running")),
                Line::from(d.dim("start it with `rashell notifyd`")),
            ];
            f.render_widget(Paragraph::new(text), area);
            return;
        }

        let dnd = if center.dnd { "do not disturb: on" } else { "do not disturb: off" };
        d.button(f, area.x, area.y, dnd, Action::Dnd, center.dnd);
        if !center.history.is_empty() {
            d.button(f, area.right().saturating_sub(11), area.y, "clear all", Action::Clear, false);
        }

        let visible = (area.height.saturating_sub(2) / ENTRY_ROWS) as usize;
        self.offset = self.offset.min(center.history.len().saturating_sub(visible));
        let w = area.width as usize;
        for (row, entry) in center.history.iter().skip(self.offset).take(visible).enumerate() {
            let y = area.y + 2 + row as u16 * ENTRY_ROWS;
            let color = if entry.urgency >= 2 { theme.red } else { theme.accent };
            let when = age(entry.time);
            let header = Line::from(vec![
                Span::styled(ui::ellipsize(&entry.app, w.saturating_sub(when.len() + 5)), Style::new().fg(color)),
                d.dim(format!(" · {when}")),
            ]);
            f.render_widget(Paragraph::new(header), Rect::new(area.x, y, area.width, 1));
            d.button(f, area.right().saturating_sub(3), y, "×", Action::Dismiss(entry.id), false);
            let summary = Span::styled(ui::ellipsize(&entry.summary, w), Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
            let body = entry.body.split_whitespace().collect::<Vec<_>>().join(" ");
            let lines = vec![Line::from(summary), Line::from(d.dim(ui::ellipsize(&body, w)))];
            f.render_widget(Paragraph::new(lines), Rect::new(area.x, y + 1, area.width, 2));
            d.hits.push(Rect::new(area.x, y, area.width.saturating_sub(3), 3), Action::Dismiss(entry.id));
        }
        if center.history.is_empty() {
            f.render_widget(Paragraph::new("no notifications").style(Style::new().fg(theme.dim)), Rect::new(area.x, area.y + 2, area.width, 1));
        } else if center.history.len() > visible {
            let more = format!("{}-{} of {}", self.offset + 1, (self.offset + visible).min(center.history.len()), center.history.len());
            let rect = Rect::new(area.x, area.bottom() - 1, area.width, 1);
            f.render_widget(Paragraph::new(more).right_aligned().style(Style::new().fg(theme.dim)), rect);
        }
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.offset = self.offset.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.offset += 1,
            KeyCode::Char('d') => return self.click(Action::Dnd, Click::Left, ctx),
            KeyCode::Char('c') => return self.click(Action::Clear, Click::Left, ctx),
            _ => {}
        }
        Flow::Continue
    }

    /// Entries are dismissed with a right click or with their `×` button.
    fn click(&mut self, action: Action, click: Click, ctx: &Ctx) -> Flow {
        let s = &ctx.services;
        match action {
            Action::Dnd => {
                let dnd = s.shared.lock().notifications.dnd;
                s.act(&s.notifications, move || notifications::set_dnd(!dnd));
            }
            Action::Clear => s.act(&s.notifications, notifications::clear),
            Action::Dismiss(id) if click == Click::Right || click == Click::Left => {
                s.shared.lock().notifications.history.retain(|e| e.id != id);
                s.act(&s.notifications, move || notifications::dismiss(id));
            }
            Action::Dismiss(_) => {}
        }
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, _: &Ctx) {
        self.offset = (self.offset as i32 + steps).max(0) as usize;
    }
}
