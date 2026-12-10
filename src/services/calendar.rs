//! Calendar events from `.ics` files and khal, read-only.
//!
//! `[calendar] calendars` lists `.ics` files and directories of them (what
//! vdirsyncer writes: one directory per calendar, one file per event);
//! `khal = true` also reads `khal list`. Events from 40 days back to 90
//! days ahead are expanded, repetitions included (`RRULE` with `FREQ`,
//! `INTERVAL`, `COUNT`, `UNTIL` and `BYDAY`, minus `EXDATE`s), and
//! published as the `Calendar` topic. Files are read again when they change.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Weekday};
use crate::widgets::kit::api::calendar::{Calendar, Event};

use super::Shared;
use crate::core::bus::Bus;
use crate::core::config::CalendarConfig;

/// An event while it is read.
#[derive(Default)]
struct Draft {
    start: Option<(NaiveDateTime, bool)>,
    end: Option<(NaiveDateTime, bool)>,
    summary: String,
    location: String,
    rule: String,
    exdates: Vec<NaiveDateTime>,
}

/// Unfolded lines of an iCalendar file.
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        let raw = raw.trim_end_matches('\r');
        match (raw.strip_prefix(' ').or_else(|| raw.strip_prefix('\t')), lines.last_mut()) {
            (Some(rest), Some(last)) => last.push_str(rest),
            _ => lines.push(raw.to_string()),
        }
    }
    lines
}

/// An iCalendar date or date-time: (start in local time, all day).
fn date(value: &str) -> Option<(NaiveDateTime, bool)> {
    let value = value.trim();
    if value.len() == 8 {
        return Some((NaiveDate::parse_from_str(value, "%Y%m%d").ok()?.and_time(NaiveTime::MIN), true));
    }
    let utc = value.ends_with('Z');
    let time = NaiveDateTime::parse_from_str(value.trim_end_matches('Z'), "%Y%m%dT%H%M%S").ok()?;
    let time = if utc { chrono::Utc.from_utc_datetime(&time).with_timezone(&Local).naive_local() } else { time };
    Some((time, false))
}

fn unescape(text: &str) -> String {
    text.replace("\\,", ",").replace("\\;", ";").replace("\\n", " ").replace("\\N", " ").replace("\\\\", "\\")
}

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

/// `BYDAY` entries: an optional position (`2` for the second, `-1` for
/// the last in the month or year) and a weekday.
fn by_day(value: &str) -> Vec<(Option<i32>, Weekday)> {
    value
        .split(',')
        .filter_map(|item| {
            let item = item.trim();
            let split = item.len().checked_sub(2)?;
            let day = weekday(&item[split..])?;
            let position = if split == 0 { None } else { Some(item[..split].parse().ok()?) };
            Some((position, day))
        })
        .collect()
}

/// The days of a month matching `BYDAY` entries.
fn month_days(year: i32, month: u32, days: &[(Option<i32>, Weekday)]) -> Vec<NaiveDate> {
    let Some(first) = NaiveDate::from_ymd_opt(year, month, 1) else { return Vec::new() };
    let all: Vec<NaiveDate> = first.iter_days().take_while(|d| d.month() == month).collect();
    let mut out: Vec<NaiveDate> = Vec::new();
    for (position, day) in days {
        let matching: Vec<NaiveDate> = all.iter().copied().filter(|d| d.weekday() == *day).collect();
        match position {
            None => out.extend(matching),
            Some(n) if *n > 0 => out.extend(matching.get(*n as usize - 1).copied()),
            Some(n) => out.extend(matching.len().checked_sub(n.unsigned_abs() as usize).and_then(|i| matching.get(i)).copied()),
        }
    }
    out.sort();
    out.dedup();
    out
}

/// The starts of an event in `from..=to`.
fn occurrences(start: NaiveDateTime, rule: &str, exdates: &[NaiveDateTime], from: NaiveDate, to: NaiveDate) -> Vec<NaiveDateTime> {
    let part = |name: &str| rule.split(';').find_map(|p| p.strip_prefix(name)?.strip_prefix('='));
    let wanted = |d: &NaiveDateTime| d.date() >= from && d.date() <= to && !exdates.contains(d);
    let Some(freq) = part("FREQ") else {
        return if wanted(&start) { vec![start] } else { Vec::new() };
    };
    let interval: u32 = part("INTERVAL").and_then(|i| i.parse().ok()).unwrap_or(1).max(1);
    let until = part("UNTIL").and_then(date).map(|(d, _)| d);
    let count: Option<usize> = part("COUNT").and_then(|c| c.parse().ok());
    let days = part("BYDAY").map(by_day).unwrap_or_default();
    let time = start.time();
    // every candidate start, in order, from the first period on
    let mut produced = 0usize;
    let mut out = Vec::new();
    for period in 0..3000u32 {
        let step = period * interval;
        let candidates: Vec<NaiveDateTime> = match freq {
            "DAILY" => vec![start + chrono::Duration::days(i64::from(step))],
            "WEEKLY" if !days.is_empty() => {
                // the week of the start, moved by whole weeks
                let monday = start.date() - chrono::Duration::days(i64::from(start.weekday().num_days_from_monday())) + chrono::Duration::weeks(i64::from(step));
                let mut list: Vec<NaiveDateTime> = days.iter().map(|(_, d)| (monday + chrono::Duration::days(i64::from(d.num_days_from_monday()))).and_time(time)).collect();
                list.sort();
                list
            }
            "WEEKLY" => vec![start + chrono::Duration::weeks(i64::from(step))],
            "MONTHLY" => {
                let Some(month) = start.date().with_day(1).and_then(|d| d.checked_add_months(chrono::Months::new(step))) else { break };
                if days.is_empty() {
                    month.with_day(start.day()).map(|d| d.and_time(time)).into_iter().collect()
                } else {
                    month_days(month.year(), month.month(), &days).into_iter().map(|d| d.and_time(time)).collect()
                }
            }
            "YEARLY" => start.checked_add_months(chrono::Months::new(12 * step)).into_iter().collect(),
            _ => break,
        };
        let mut past_end = false;
        for candidate in candidates.into_iter().filter(|c| *c >= start) {
            if until.is_some_and(|u| candidate > u) || candidate.date() > to {
                past_end = true;
                break;
            }
            if count.is_some_and(|c| produced >= c) {
                past_end = true;
                break;
            }
            produced += 1;
            if wanted(&candidate) {
                out.push(candidate);
            }
        }
        if past_end {
            break;
        }
    }
    out
}

/// The events of an iCalendar file in `from..=to`.
pub fn parse_ics(text: &str, calendar: &str, from: NaiveDate, to: NaiveDate) -> Vec<Event> {
    let mut events = Vec::new();
    let mut current: Option<Draft> = None;
    let mut depth = 0;
    for line in unfold(text) {
        let (head, value) = line.split_once(':').unwrap_or((&line, ""));
        let key = head.split(';').next().unwrap_or(head);
        match (key, current.as_mut()) {
            ("BEGIN", None) if value == "VEVENT" => current = Some(Draft::default()),
            // alarms inside an event have their own fields
            ("BEGIN", Some(_)) => depth += 1,
            ("END", Some(_)) if depth > 0 => depth -= 1,
            (_, Some(_)) if depth > 0 => {}
            ("DTSTART", Some(d)) => d.start = date(value),
            ("DTEND", Some(d)) => d.end = date(value),
            ("SUMMARY", Some(d)) => d.summary = unescape(value),
            ("LOCATION", Some(d)) => d.location = unescape(value),
            ("RRULE", Some(d)) => d.rule = value.to_string(),
            ("EXDATE", Some(d)) => d.exdates.extend(value.split(',').filter_map(date).map(|(t, _)| t)),
            ("END", Some(_)) if value == "VEVENT" => {
                let Some(draft) = current.take() else { continue };
                let Some((start, all_day)) = draft.start else { continue };
                let length = draft.end.map(|(end, _)| end - start).filter(|d| *d > chrono::Duration::zero());
                for start in occurrences(start, &draft.rule, &draft.exdates, from, to) {
                    let unix = |t: NaiveDateTime| Local.from_local_datetime(&t).earliest().map_or(0, |t| t.timestamp());
                    events.push(Event {
                        start: unix(start),
                        end: length.map(|l| unix(start + l)),
                        all_day,
                        summary: draft.summary.clone(),
                        location: draft.location.clone(),
                        calendar: calendar.to_string(),
                    });
                }
            }
            _ => {}
        }
    }
    events
}

/// Events from `khal list` with the format `date|time|title`.
pub fn parse_khal(text: &str) -> Vec<Event> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '|');
            let (day, time, title) = (parts.next()?.trim(), parts.next()?.trim(), parts.next()?.trim());
            let day = ["%Y-%m-%d", "%d.%m.%Y", "%m/%d/%Y", "%d/%m/%Y"].iter().find_map(|f| NaiveDate::parse_from_str(day, f).ok())?;
            let time = ["%H:%M", "%I:%M %p"].iter().find_map(|f| NaiveTime::parse_from_str(time, f).ok());
            let start = Local.from_local_datetime(&day.and_time(time.unwrap_or(NaiveTime::MIN))).earliest()?.timestamp();
            Some(Event { start, end: None, all_day: time.is_none(), summary: title.to_string(), location: String::new(), calendar: "khal".into() })
        })
        .collect()
}

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(path),
    }
}

/// `(calendar name, file)` of every `.ics` file of the configured places.
fn files(config: &CalendarConfig) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    for entry in &config.calendars {
        let path = expand(entry);
        if path.is_dir() {
            let mut stack = vec![(path.clone(), 0)];
            while let Some((dir, depth)) = stack.pop() {
                for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                    let p = e.path();
                    if p.is_dir() && depth < 2 {
                        stack.push((p, depth + 1));
                    } else if p.extension().is_some_and(|x| x == "ics") {
                        // the calendar is the directory holding the file
                        let name = p.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        out.push((name, p));
                    }
                }
            }
        } else {
            out.push((path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), path));
        }
    }
    out
}

/// Every event of the configuration around today (blocking).
pub fn load(config: &CalendarConfig) -> Vec<Event> {
    let today = Local::now().date_naive();
    let (from, to) = (today - chrono::Duration::days(40), today + chrono::Duration::days(90));
    let mut events: Vec<Event> = files(config).iter().filter_map(|(name, f)| Some((name, std::fs::read_to_string(f).ok()?))).flat_map(|(name, t)| parse_ics(&t, name, from, to)).collect();
    if config.khal {
        let out = std::process::Command::new("khal").args(["list", "--format", "{start-date}|{start-time}|{title}", "--day-format", "", "today", "60d"]).output();
        if let Ok(out) = out {
            events.extend(parse_khal(&String::from_utf8_lossy(&out.stdout)));
        }
    }
    events.sort_by(|a, b| a.start.cmp(&b.start).then(a.summary.cmp(&b.summary)));
    events.dedup_by(|a, b| a.start == b.start && a.summary == b.summary);
    events
}

/// The newest change of the calendar files, to read them again.
fn stamp(config: &CalendarConfig) -> Option<SystemTime> {
    let mut newest = None;
    for entry in &config.calendars {
        let path = expand(entry);
        for p in std::iter::once(path.clone()).chain(files(&CalendarConfig { calendars: vec![entry.clone()], khal: false }).into_iter().map(|(_, p)| p)) {
            if let Ok(t) = std::fs::metadata(&p).and_then(|m| m.modified()) {
                newest = newest.max(Some(t));
            }
        }
    }
    newest
}

/// Keeps the `Calendar` topic current: reads the calendars again when
/// their files, the configuration or the day change.
pub fn run(bus: &Bus, shared: Shared) {
    let mut last: Option<(CalendarConfig, Option<SystemTime>, NaiveDate)> = None;
    let mut read_at = std::time::Instant::now();
    loop {
        let config = bus.config().get().calendar.clone();
        let key = (config.clone(), stamp(&config), Local::now().date_naive());
        // khal has its own storage: read it again every few minutes
        let khal_due = config.khal && read_at.elapsed() > Duration::from_secs(300);
        if last.as_ref() != Some(&key) || khal_due {
            let configured = !config.calendars.is_empty() || config.khal;
            let events = if configured { load(&config) } else { Vec::new() };
            shared.lock().calendar = Calendar { configured, events };
            last = Some(key);
            read_at = std::time::Instant::now();
        }
        // every 30 s, or as soon as the configuration changes
        let version = bus.config().version();
        for _ in 0..30 {
            if bus.stopping() || bus.config().version() != version {
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        if bus.stopping() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn days(events: &[Event]) -> Vec<String> {
        events.iter().map(|e| Local.timestamp_opt(e.start, 0).unwrap().format("%Y-%m-%d %H:%M").to_string()).collect()
    }

    fn range() -> (NaiveDate, NaiveDate) {
        (NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(), NaiveDate::from_ymd_opt(2027, 1, 31).unwrap())
    }

    #[test]
    fn repetitions() {
        let (from, to) = range();
        let ics = "BEGIN:VEVENT\r\nDTSTART:20261201T090000\r\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH;COUNT=4\r\nSUMMARY:Standup\r\nEXDATE:20261208T090000\r\nBEGIN:VALARM\r\nSUMMARY:not this\r\nEND:VALARM\r\nEND:VEVENT\r\n";
        // Tue 1, Thu 3, (Tue 8 excluded), Thu 10
        assert_eq!(days(&parse_ics(ics, "work", from, to)), ["2026-12-01 09:00", "2026-12-03 09:00", "2026-12-10 09:00"]);
        let events = parse_ics(ics, "work", from, to);
        assert_eq!((events[0].summary.as_str(), events[0].calendar.as_str()), ("Standup", "work"));
        // the second Tuesday and the last Friday of each month
        let monthly = "BEGIN:VEVENT\nDTSTART:20261201T180000\nRRULE:FREQ=MONTHLY;BYDAY=2TU,-1FR\nSUMMARY:Club\nEND:VEVENT\n";
        assert_eq!(days(&parse_ics(monthly, "c", from, to)), ["2026-12-08 18:00", "2026-12-25 18:00", "2027-01-12 18:00", "2027-01-29 18:00"]);
        // every other day until the 7th
        let daily = "BEGIN:VEVENT\nDTSTART;VALUE=DATE:20261201\nRRULE:FREQ=DAILY;INTERVAL=2;UNTIL=20261207\nSUMMARY:Water\nEND:VEVENT\n";
        let water = parse_ics(daily, "c", from, to);
        assert_eq!(days(&water), ["2026-12-01 00:00", "2026-12-03 00:00", "2026-12-05 00:00", "2026-12-07 00:00"]);
        assert!(water[0].all_day);
        // a birthday from long ago shows this year
        let yearly = "BEGIN:VEVENT\nDTSTART;VALUE=DATE:19901224\nRRULE:FREQ=YEARLY\nSUMMARY:Birthday\nEND:VEVENT\n";
        assert_eq!(days(&parse_ics(yearly, "c", from, to)), ["2026-12-24 00:00"]);
    }

    #[test]
    fn single_events_and_khal() {
        let (from, to) = range();
        let ics = "BEGIN:VEVENT\nDTSTART:20261210T143000\nDTEND:20261210T153000\nSUMMARY:Dentist\\, again\nLOCATION:Main St\nEND:VEVENT\n";
        let events = parse_ics(ics, "c", from, to);
        assert_eq!((events[0].summary.as_str(), events[0].location.as_str()), ("Dentist, again", "Main St"));
        assert_eq!(events[0].end.unwrap() - events[0].start, 3600);
        let khal = parse_khal("2026-12-11|10:00|Lunch\n12.12.2026||Party\nnot an event\n");
        assert_eq!(khal.len(), 2);
        assert!(khal[1].all_day && !khal[0].all_day);
        assert_eq!(by_day("2TU,-1FR,MO"), [(Some(2), Weekday::Tue), (Some(-1), Weekday::Fri), (None, Weekday::Mon)]);
    }
}
