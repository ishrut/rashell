//! The date and time: a calendar icon, the date, and the time in a bright
//! pill (or one plain line with `format`). A click opens a calendar: arrows, `hjkl` or the
//! wheel change the month, `t` or a click on the date goes back to today.
//! Days with events (`[calendar]`) are marked, and the next ones listed.

use std::time::Duration;

use chrono::{Datelike, Local, NaiveDate, TimeZone};
use crate::widgets::kit::api::Calendar;
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "clock",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
date = "%a %d %b"   # strftime
time = "%H:%M"
# format = "%a %d %b  %H:%M"   # one plain line instead
"#,
};

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    /// One plain line, instead of the date and the time apart.
    format: Option<String>,
    date: String,
    time: String,
}

impl Default for Params {
    fn default() -> Self {
        Self { format: None, date: "%a %d %b".into(), time: "%H:%M".into() }
    }
}

/// `now` in a strftime `format`; an invalid format makes chrono's Display
/// fail instead of panicking.
fn strftime(now: &chrono::DateTime<Local>, format: &str) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    if write!(text, "{}", now.format(format)).is_err() {
        text = "invalid format".into();
    }
    text
}

/// Hit ids of the calendar.
const PREV: u64 = 1;
const NEXT: u64 = 2;
const TODAY: u64 = 3;

pub struct Clock {
    params: Params,
    /// The plain line (`format`), or the date and the time.
    now: String,
    date: String,
    time: String,
    /// The month the calendar shows.
    year: i32,
    month: u32,
}

impl Clock {
    fn tick(&mut self) -> Redraw {
        let now = Local::now();
        let shown = (
            self.params.format.as_deref().map(|f| strftime(&now, f)).unwrap_or_default(),
            strftime(&now, &self.params.date),
            strftime(&now, &self.params.time),
        );
        let changed = shown != (self.now.clone(), self.date.clone(), self.time.clone());
        (self.now, self.date, self.time) = shown;
        changed.into()
    }

    /// What the bar shows: the plain line, or the icon, the date and the
    /// time in a pill of the accent color.
    fn spans(&self, theme: &Theme) -> Vec<Span<'static>> {
        if self.params.format.is_some() {
            return vec![Span::styled(format!(" {} ", self.now), theme.text())];
        }
        let mut spans = vec![Span::styled(format!(" {} ", theme.icons().calendar), Style::new().fg(theme.accent))];
        if !self.date.is_empty() {
            spans.push(Span::styled(format!("{} ", self.date), Style::new().fg(theme.fg).add_modifier(Modifier::BOLD)));
        }
        if !self.time.is_empty() {
            spans.push(Span::styled(format!(" {} ", self.time), Style::new().fg(theme.bg).bg(theme.accent).add_modifier(Modifier::BOLD)));
        }
        spans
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

        let icons = theme.icons();
        let header = first.format("%B %Y").to_string();
        let x = area.width.saturating_sub(header.chars().count() as u16) / 2;
        buf.set_stringn(x, 0, &header, area.width as usize, theme.text().add_modifier(Modifier::BOLD));
        ui.button(buf, 0, 0, icons.back, PREV, false);
        ui.button(buf, area.width.saturating_sub(icons.forward.chars().count() as u16 + 2), 0, icons.forward, NEXT, false);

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
        let list_top = 11u16;
        let list_end = area.height.saturating_sub(1);
        if list_end > list_top && ctx.state::<Calendar>().is_some_and(|c| c.configured) {
            ui.heading(buf, 0, list_top - 1, area.width, icons.event, "Events");
        }
        let upcoming = events.iter().filter(|(start, ..)| start.date() >= from && start.date().month() == from.month() && start.date().year() == from.year());
        for (row, (start, all_day, summary)) in upcoming.take(list_end.saturating_sub(list_top) as usize).enumerate() {
            let when = if *all_day { start.format("%a %d").to_string() } else { start.format("%a %d %H:%M").to_string() };
            let icon = Span::styled(icons.dot, Style::new().fg(theme.yellow));
            ui.item(buf, Rect::new(0, list_top + row as u16, area.width, 1), icon, ui.text(summary.clone()), ui.dim(when), u64::MAX, false);
        }

        if area.height > 0 {
            let footer = format!("{}  {}", icons.calendar, Local::now().format("%A %d %B, %H:%M"));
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
        let params = ctx.params().unwrap_or_default();
        ctx.every(Duration::from_secs(1));
        ctx.subscribe::<Calendar>();
        let mut clock = Clock { params, now: String::new(), date: String::new(), time: String::new(), year: 0, month: 1 };
        clock.today();
        clock.tick();
        clock
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Timer(_) => self.tick(),
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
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
                let rows = if ctx.state::<Calendar>().is_some_and(|c| c.configured) { 17 } else { 11 };
                ctx.toggle_popup(PopupSpec::new(format!("{} Calendar", ctx.theme().icons().calendar), (30, rows)));
                Redraw::Yes
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        surface.extent(&self.spans(ctx.theme()))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.calendar(ctx, buf, ui);
            return;
        }
        let spans = self.spans(ui.theme());
        ui.segment(buf, 0, 0, &spans, Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::testing::{Harness, text};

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
    fn date_and_time_in_a_pill() {
        let mut h = Harness::<Clock>::new(r#"{"date":"[%Y]","time":"<%H>"}"#);
        let bar = h.render_bar((40, 1));
        let row = &text(&bar)[0];
        assert!(row.contains("[20") && row.contains("] ") && row.ends_with("> "), "{row:?}");
        // the time stands out: the accent behind it
        let theme = Theme::default();
        let x = row.chars().position(|c| c == '<').unwrap() as u16;
        assert_eq!(bar[(x, 0)].bg, theme.accent);
        Harness::<Clock>::new(r#"{"date":"","time":""}"#).assert_any_size();
    }

    #[test]
    fn calendar_moves_between_months() {
        let mut h = Harness::<Clock>::new("{}");
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (24, 11));
        let first = text(&h.render(popup))[0].clone();
        h.input(popup, crate::widgets::kit::messages::Input::Key(Key::new(KeyCode::Right)));
        let next = text(&h.render(popup))[0].clone();
        assert_ne!(first, next);
        assert!(text(&h.render(popup))[2].contains("Mo Tu We"));
    }

    #[test]
    fn shows_events() {
        use crate::widgets::kit::api::StateUpdate;
        use crate::widgets::kit::api::calendar::Event;
        let mut h = Harness::<Clock>::new("{}");
        let soon = Local::now().date_naive().and_hms_opt(23, 30, 0).unwrap();
        let start = Local.from_local_datetime(&soon).single().unwrap().timestamp();
        let event = Event { start, end: None, all_day: false, summary: "Late call".into(), location: String::new(), calendar: "work".into() };
        h.state(StateUpdate::Calendar(Calendar { configured: true, events: vec![event] }));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (30, 17));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("23:30") && shown.contains("Late call"), "{shown}");
        h.nerd();
        let title = format!("{} Calendar", h.ctx().theme().icons().calendar);
        h.preview(popup, &title, "calendar");
        h.assert_popup_any_size();
    }

    #[test]
    fn february() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2026, 12), 31);
    }
}
