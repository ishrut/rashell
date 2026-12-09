#!/usr/bin/env -S rashell widget run
//! The date and time. A click opens a calendar: arrows, `hjkl` or the
//! wheel change the month, `t` or a click on the date goes back to today.
//! Days with events (`[calendar]`) are marked, and the next ones listed.
//!
//! ```cargo
//! [dependencies]
//! chrono = { version = "0.4", default-features = false, features = ["clock", "std"] }
//! ```
//!
//! ```rashell
//! name = "clock"
//! api = 1
//! surfaces = ["bar", "popup"]
//! [params]
//! format = "%a %d %b  %H:%M"   # strftime
//! ```

use std::time::Duration;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use rashell_widget::api::Calendar;
use rashell_widget::prelude::*;

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_format")]
    format: String,
}

fn default_format() -> String {
    "%a %d %b  %H:%M".into()
}

/// Hit ids of the calendar.
const PREV: u64 = 1;
const NEXT: u64 = 2;
const TODAY: u64 = 3;

struct Clock {
    format: String,
    now: String,
    /// The month the calendar shows.
    year: i32,
    month: u32,
}

impl Clock {
    fn tick(&mut self) -> Redraw {
        use std::fmt::Write;
        let mut now = String::new();
        // an invalid format makes chrono's Display fail instead of panicking
        if write!(now, "{}", Local::now().format(&self.format)).is_err() {
            now = "invalid format".into();
        }
        let changed = now != self.now;
        self.now = now;
        changed.into()
    }

    fn today(&mut self) {
        let today = Local::now().date_naive();
        (self.year, self.month) = (today.year(), today.month());
    }

    fn shift(&mut self, months: i32) {
        let index = self.year * 12 + self.month as i32 - 1 + months;
        self.year = index.div_euclid(12);
        self.month = index.rem_euclid(12) as u32 + 1;
    }

    /// Days and times of the events, in local time.
    fn events(ctx: &Ctx<Self>) -> Vec<(chrono::NaiveDateTime, bool, String)> {
        ctx.state::<Calendar>()
            .map(|c| c.events.iter().filter_map(|e| Some((Local.timestamp_opt(e.start, 0).single()?.naive_local(), e.all_day, e.summary.clone()))).collect())
            .unwrap_or_default()
    }

    fn calendar(&self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let events = Self::events(ctx);
        let theme = *ui.theme();
        let area = buf.area;
        let Some(first) = NaiveDate::from_ymd_opt(self.year, self.month, 1) else { return };
        let today = Local::now().date_naive();

        let header = first.format("%B %Y").to_string();
        let x = area.width.saturating_sub(header.chars().count() as u16) / 2;
        buf.set_stringn(x, 0, &header, area.width as usize, theme.text().add_modifier(Modifier::BOLD));
        ui.button(buf, 0, 0, "<", PREV, false);
        ui.button(buf, area.width.saturating_sub(3), 0, ">", NEXT, false);

        let grid_x = area.width.saturating_sub(20) / 2;
        for (i, day) in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].iter().enumerate() {
            let color = if i >= 5 { theme.dim } else { theme.accent };
            if area.height > 2 {
                buf.set_stringn(grid_x + i as u16 * 3, 2, day, area.width.saturating_sub(grid_x + i as u16 * 3) as usize, Style::new().fg(color));
            }
        }
        let offset = first.weekday().num_days_from_monday();
        for day in 1..=days_in_month(self.year, self.month) {
            let cell = offset + day - 1;
            let (col, row) = (cell % 7, cell / 7);
            let (x, y) = (grid_x + col as u16 * 3, 3 + row as u16);
            if y >= area.height || x >= area.width {
                continue;
            }
            let date = NaiveDate::from_ymd_opt(self.year, self.month, day);
            let busy = events.iter().any(|(start, ..)| Some(start.date()) == date);
            let style = if date == Some(today) {
                theme.highlight()
            } else if busy {
                Style::new().fg(theme.yellow).add_modifier(Modifier::BOLD)
            } else if col >= 5 {
                theme.dimmed()
            } else {
                theme.text()
            };
            buf.set_stringn(x, y, format!("{day:>2}"), (area.width - x) as usize, style);
        }

        // the next events of the month shown (from today in this month)
        let from = NaiveDate::from_ymd_opt(self.year, self.month, 1).map(|first| first.max(today)).unwrap_or(today);
        let list_top = 10u16;
        let list_end = area.height.saturating_sub(1);
        let upcoming = events.iter().filter(|(start, ..)| start.date() >= from && start.date().month() == from.month() && start.date().year() == from.year());
        for (row, (start, all_day, summary)) in upcoming.take(list_end.saturating_sub(list_top) as usize).enumerate() {
            let when = if *all_day { start.format("%d").to_string() } else { start.format("%d %H:%M").to_string() };
            let line = Line::from(vec![Span::styled(format!("{when:<9}"), theme.dimmed()), Span::styled(summary.clone(), theme.text())]);
            buf.set_line(1, list_top + row as u16, &line, area.width.saturating_sub(1));
        }

        if area.height > 0 {
            let footer = Local::now().format("%A %d %B, %H:%M").to_string();
            let y = area.height - 1;
            let x = area.width.saturating_sub(footer.chars().count() as u16) / 2;
            buf.set_stringn(x, y, &footer, area.width as usize, theme.dimmed());
            ui.hit(Rect::new(0, y, area.width, 1), TODAY);
        }
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(30)
}

impl RashellWidget for Clock {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let format = ctx.params::<Params>().map(|p| p.format).unwrap_or_else(|_| default_format());
        ctx.every(Duration::from_secs(1));
        ctx.subscribe::<Calendar>();
        let mut clock = Clock { format, now: String::new(), year: 0, month: 1 };
        clock.today();
        clock.tick();
        clock
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Timer(_) => self.tick(),
            Event::Params => {
                self.format = ctx.params::<Params>().map(|p| p.format).unwrap_or_else(|_| default_format());
                self.tick();
                Redraw::Yes
            }
            Event::Click { surface, hit, .. } if popup(ctx, surface) => {
                match hit {
                    Some(PREV) => self.shift(-1),
                    Some(NEXT) => self.shift(1),
                    Some(TODAY) => self.today(),
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.shift(steps.signum());
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Left | KeyCode::Char('h') | KeyCode::PageUp => self.shift(-1),
                    KeyCode::Right | KeyCode::Char('l') | KeyCode::PageDown => self.shift(1),
                    KeyCode::Up | KeyCode::Char('k') => self.shift(-12),
                    KeyCode::Down | KeyCode::Char('j') => self.shift(12),
                    KeyCode::Home | KeyCode::Char('t') => self.today(),
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                self.today();
                // room for the next events when there are calendars
                let rows = if ctx.state::<Calendar>().is_some_and(|c| c.configured) { 16 } else { 11 };
                ctx.toggle_popup(PopupSpec::new("calendar", (26, rows)));
                Redraw::Yes
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        surface.extent(&[Span::raw(format!(" {} ", self.now))])
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.calendar(ctx, buf, ui);
            return;
        }
        let span = ui.text(format!(" {} ", self.now));
        ui.segment(buf, 0, 0, &[span], Some(0));
    }
}

fn main() {
    rashell_widget::run::<Clock>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        Harness::<Clock>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Clock>::new(r#"{"format":"%Q"}"#).assert_any_size();
    }

    #[test]
    fn uses_the_format() {
        let mut h = Harness::<Clock>::new(r#"{"format":"[%Y]"}"#);
        let row = &text(&h.render_bar((40, 1)))[0];
        assert!(row.starts_with(" [20") && row.ends_with("] "), "{row:?}");
    }

    #[test]
    fn calendar_moves_between_months() {
        let mut h = Harness::<Clock>::new("{}");
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (24, 11));
        let first = text(&h.render(popup))[0].clone();
        h.input(popup, rashell_widget::proto::Input::Key(Key::new(KeyCode::Right)));
        let next = text(&h.render(popup))[0].clone();
        assert_ne!(first, next);
        assert!(text(&h.render(popup))[2].contains("Mo Tu We"));
    }

    #[test]
    fn shows_events() {
        use rashell_widget::api::StateUpdate;
        use rashell_widget::api::calendar::Event;
        let mut h = Harness::<Clock>::new("{}");
        let soon = Local::now().date_naive().and_hms_opt(23, 30, 0).unwrap();
        let start = Local.from_local_datetime(&soon).single().unwrap().timestamp();
        let event = Event { start, end: None, all_day: false, summary: "Late call".into(), location: String::new(), calendar: "work".into() };
        h.state(StateUpdate::Calendar(Calendar { configured: true, events: vec![event] }));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (26, 16));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("23:30") && shown.contains("Late call"), "{shown}");
        h.assert_popup_any_size();
    }

    #[test]
    fn february() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 12), 31);
    }
}
