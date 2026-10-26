use chrono::{Datelike, Local, NaiveDate};
use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow};
use crate::ui::Click;

pub struct Calendar {
    year: i32,
    month: u32,
}

#[derive(Clone)]
pub enum Action {
    Prev,
    Next,
    Today,
}

impl Calendar {
    pub fn new() -> Self {
        let today = Local::now().date_naive();
        Self { year: today.year(), month: today.month() }
    }

    fn shift(&mut self, months: i32) {
        let index = self.year * 12 + self.month as i32 - 1 + months;
        self.year = index.div_euclid(12);
        self.month = index.rem_euclid(12) as u32 + 1;
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(30)
}

impl Content for Calendar {
    type Action = Action;

    fn title(&self) -> String {
        "calendar".into()
    }

    fn size(&self) -> (u16, u16) {
        (26, 13)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let now = Local::now();
        let today = now.date_naive();
        let Some(first) = NaiveDate::from_ymd_opt(self.year, self.month, 1) else { return };

        // header: ‹ October 2026 ›
        let header = first.format("%B %Y").to_string();
        let x = area.x + (area.width.saturating_sub(header.chars().count() as u16)) / 2;
        f.render_widget(
            Paragraph::new(header.clone()).style(Style::new().fg(theme.fg).add_modifier(Modifier::BOLD)),
            Rect::new(x, area.y, header.chars().count() as u16, 1),
        );
        d.button(f, area.x, area.y, "<", Action::Prev, false);
        d.button(f, area.right().saturating_sub(3), area.y, ">", Action::Next, false);

        let weekdays = Line::from(
            ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"]
                .iter()
                .enumerate()
                .map(|(i, w)| Span::styled(format!("{w} "), Style::new().fg(if i >= 5 { theme.dim } else { theme.accent })))
                .collect::<Vec<_>>(),
        );
        let grid_x = area.x + (area.width.saturating_sub(20)) / 2;
        f.render_widget(Paragraph::new(weekdays), Rect::new(grid_x, area.y + 2, 21, 1));

        let offset = first.weekday().num_days_from_monday();
        for day in 1..=days_in_month(self.year, self.month) {
            let cell = offset + day - 1;
            let (col, row) = (cell % 7, cell / 7);
            let rect = Rect::new(grid_x + col as u16 * 3, area.y + 3 + row as u16, 2, 1);
            let date = NaiveDate::from_ymd_opt(self.year, self.month, day);
            let style = if date == Some(today) {
                Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD)
            } else if col >= 5 {
                Style::new().fg(theme.dim)
            } else {
                Style::new().fg(theme.fg)
            };
            f.render_widget(Paragraph::new(format!("{day:>2}")).style(style), rect.intersection(area));
        }

        let footer = now.format("%A %d %B, %H:%M").to_string();
        let footer_rect = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
        f.render_widget(Paragraph::new(footer).centered().style(Style::new().fg(theme.dim)), footer_rect);
        d.hits.push(footer_rect, Action::Today);
    }

    fn key(&mut self, key: &KeyEvent, _: &Ctx) -> Flow {
        match key.code {
            KeyCode::Left | KeyCode::Char('h') | KeyCode::PageUp => self.shift(-1),
            KeyCode::Right | KeyCode::Char('l') | KeyCode::PageDown => self.shift(1),
            KeyCode::Up | KeyCode::Char('k') => self.shift(-12),
            KeyCode::Down | KeyCode::Char('j') => self.shift(12),
            KeyCode::Home | KeyCode::Char('t') => *self = Self::new(),
            _ => {}
        }
        Flow::Continue
    }

    fn click(&mut self, action: Action, _: Click, _: &Ctx) -> Flow {
        match action {
            Action::Prev => self.shift(-1),
            Action::Next => self.shift(1),
            Action::Today => *self = Self::new(),
        }
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, _: &Ctx) {
        self.shift(steps.signum());
    }
}
