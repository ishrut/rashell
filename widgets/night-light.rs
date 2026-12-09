#!/usr/bin/env -S rashell widget run
//! Night light: tints the screens warmer. Click to toggle, scroll to
//! change the temperature. With `from` and `to`, or `schedule = "sun"` and
//! your coordinates (on from sunset to sunrise), it turns on and off by
//! itself; a click still overrides it until the next change.
//!
//! ```cargo
//! [dependencies]
//! chrono = { version = "0.4", default-features = false, features = ["clock", "std"] }
//! ```
//!
//! ```rashell
//! name = "night-light"
//! api = 1
//! surfaces = ["bar"]
//! [params]
//! temperature = 4000   # kelvin
//! from = ""            # e.g. "20:00"
//! to = ""              # e.g. "07:00"
//! schedule = "time"    # or "sun": from sunset to sunrise
//! latitude = 0.0       # where; the shell's `[location]` when unset
//! longitude = 0.0
//! ```

use std::time::Duration;

use rashell_widget::api::{Shell, ShellAction};
use rashell_widget::prelude::*;

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    temperature: u32,
    from: String,
    to: String,
    schedule: String,
    latitude: f64,
    longitude: f64,
}

impl Default for Params {
    fn default() -> Self {
        Self { temperature: 4000, from: String::new(), to: String::new(), schedule: "time".into(), latitude: 0.0, longitude: 0.0 }
    }
}

/// Whether it is night at a place, by the sun.
fn sun_night(params: &Params, now: chrono::DateTime<chrono::Utc>) -> bool {
    use chrono::{Datelike, Timelike};
    !rashell_widget::sun::is_day(now.ordinal(), f64::from(now.hour() * 60 + now.minute()), params.latitude, params.longitude)
}

/// Minutes since midnight of `HH:MM`.
fn minutes(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether `now` (minutes) is within the period, which may wrap midnight.
fn in_period(now: u32, from: u32, to: u32) -> bool {
    if from <= to { now >= from && now < to } else { now >= from || now < to }
}

/// Local minutes since midnight.
fn now_minutes() -> u32 {
    // the local offset from `date`, so no time zone crate is needed
    let offset = std::process::Command::new("date").arg("+%z").output().ok().and_then(|o| {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let sign = if s.starts_with('-') { -1 } else { 1 };
        let digits = s.trim_start_matches(['+', '-']);
        let (h, m): (i64, i64) = (digits.get(..2)?.parse().ok()?, digits.get(2..4)?.parse().ok()?);
        Some(sign * (h * 3600 + m * 60))
    });
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    (((utc + offset.unwrap_or(0)).rem_euclid(86400)) / 60) as u32
}

struct NightLight {
    params: Params,
    /// The scheduled state last applied, so a click lasts until the period changes.
    scheduled: Option<bool>,
}

impl NightLight {
    fn on(ctx: &Ctx<Self>) -> Option<u32> {
        ctx.state::<Shell>().and_then(|s| s.night_light)
    }

    fn schedule(&mut self, ctx: &mut Ctx<Self>) {
        let want = if self.params.schedule == "sun" {
            let mut params = self.params.clone();
            if params.latitude == 0.0 && params.longitude == 0.0 {
                let Some(place) = ctx.state::<Shell>().and_then(|s| s.location.clone()) else { return };
                (params.latitude, params.longitude) = (place.latitude, place.longitude);
            }
            sun_night(&params, chrono::Utc::now())
        } else {
            let (Some(from), Some(to)) = (minutes(&self.params.from), minutes(&self.params.to)) else { return };
            in_period(now_minutes(), from, to)
        };
        if self.scheduled != Some(want) {
            self.scheduled = Some(want);
            ctx.act_or_log(ShellAction::NightLight(want.then_some(self.params.temperature)));
        }
    }

    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        match Self::on(ctx) {
            Some(k) => vec![Span::styled(format!(" {} {k}K ", theme.icons().moon), Style::new().fg(theme.yellow))],
            None => vec![Span::styled(format!(" {} ", theme.icons().moon), theme.dimmed())],
        }
    }
}

impl RashellWidget for NightLight {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Shell>();
        ctx.every(Duration::from_secs(60));
        let mut widget = NightLight { params: ctx.params().unwrap_or_default(), scheduled: None };
        widget.schedule(ctx);
        widget
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                // the place may just have arrived
                self.schedule(ctx);
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Timer(_) => {
                self.schedule(ctx);
                Redraw::No
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.scheduled = None;
                self.schedule(ctx);
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let next = if Self::on(ctx).is_some() { None } else { Some(self.params.temperature) };
                ctx.act_or_log(ShellAction::NightLight(next));
                Redraw::No
            }
            Event::Scroll { steps, .. } => {
                // warmer when scrolling down
                self.params.temperature = (self.params.temperature as i32 - steps * 250).clamp(1500, 6500) as u32;
                if Self::on(ctx).is_some() {
                    ctx.act_or_log(ShellAction::NightLight(Some(self.params.temperature)));
                }
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&Self::spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &Self::spans(ctx), Some(0));
    }
}

fn main() {
    rashell_widget::run::<NightLight>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods() {
        assert_eq!(minutes("20:30"), Some(1230));
        assert_eq!(minutes("25:00"), None);
        assert!(in_period(1300, 1200, 420) && in_period(60, 1200, 420) && !in_period(600, 1200, 420));
        assert!(in_period(600, 540, 1020) && !in_period(1100, 540, 1020));
        assert!(now_minutes() < 1440);
        // Paris: night at midnight UTC in June, day at noon
        let paris = Params { schedule: "sun".into(), latitude: 48.85, longitude: 2.35, ..Params::default() };
        use chrono::TimeZone;
        assert!(sun_night(&paris, chrono::Utc.with_ymd_and_hms(2026, 6, 21, 0, 0, 0).unwrap()));
        assert!(!sun_night(&paris, chrono::Utc.with_ymd_and_hms(2026, 6, 21, 12, 0, 0).unwrap()));
    }

    #[test]
    fn draws_at_any_size() {
        rashell_widget::testing::Harness::<NightLight>::new("{}").assert_any_size();
    }
}
