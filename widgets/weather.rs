#!/usr/bin/env -S rashell widget run
//! The weather from open-meteo.com (no account needed), fetched with
//! `curl`. In the bar the current conditions, in the popup and on the
//! desktop the forecast of the coming days.
//!
//! ```rashell
//! name = "weather"
//! api = 1
//! surfaces = ["bar", "popup", "desktop"]
//! [params]
//! city = "Paris"           # looked up with open-meteo's geocoding
//! latitude = 0.0           # or exact coordinates (both non-zero)
//! longitude = 0.0
//! units = "celsius"        # or "fahrenheit"
//! interval = 900           # seconds between updates
//! ```

use std::process::Command;
use std::time::Duration;

use rashell_widget::prelude::*;
use rashell_widget::serde_json::Value;

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    city: String,
    latitude: f64,
    longitude: f64,
    units: String,
    interval: u64,
}

impl Default for Params {
    fn default() -> Self {
        Self { city: "Paris".into(), latitude: 0.0, longitude: 0.0, units: "celsius".into(), interval: 900 }
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Day {
    date: String,
    code: u32,
    max: f64,
    min: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Report {
    place: String,
    temperature: f64,
    code: u32,
    wind: f64,
    days: Vec<Day>,
}

/// A glyph and a description for a WMO weather code.
fn describe(code: u32) -> (&'static str, &'static str) {
    match code {
        0 => ("☀", "clear"),
        1 => ("🌤", "mostly clear"),
        2 => ("⛅", "partly cloudy"),
        3 => ("☁", "overcast"),
        45 | 48 => ("🌫", "fog"),
        51..=57 => ("🌦", "drizzle"),
        61..=67 | 80..=82 => ("🌧", "rain"),
        71..=77 | 85 | 86 => ("❄", "snow"),
        95..=99 => ("⛈", "thunderstorm"),
        _ => ("?", "unknown"),
    }
}

fn curl(url: &str) -> Result<Value, String> {
    let out = Command::new("curl").args(["-fsSL", "--max-time", "15", url]).output().map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!("curl failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    rashell_widget::serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

/// Spaces and such in a query parameter.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

fn fetch(params: &Params) -> Result<Report, String> {
    let (lat, lon, place) = if params.latitude != 0.0 || params.longitude != 0.0 {
        (params.latitude, params.longitude, params.city.clone())
    } else {
        let found = curl(&format!("https://geocoding-api.open-meteo.com/v1/search?count=1&name={}", encode(&params.city)))?;
        let first = &found["results"][0];
        let (Some(lat), Some(lon)) = (first["latitude"].as_f64(), first["longitude"].as_f64()) else {
            return Err(format!("no place named {}", params.city));
        };
        (lat, lon, first["name"].as_str().unwrap_or(&params.city).to_string())
    };
    let unit = if params.units == "fahrenheit" { "&temperature_unit=fahrenheit" } else { "" };
    let data = curl(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto{unit}"
    ))?;
    parse(&data, place)
}

fn parse(data: &Value, place: String) -> Result<Report, String> {
    let current = &data["current"];
    let daily = &data["daily"];
    let column = |key: &str| daily[key].as_array().cloned().unwrap_or_default();
    let (dates, codes, maxs, mins) = (column("time"), column("weather_code"), column("temperature_2m_max"), column("temperature_2m_min"));
    let days = (0..dates.len())
        .map(|i| Day {
            date: dates[i].as_str().unwrap_or_default().to_string(),
            code: codes.get(i).and_then(Value::as_u64).unwrap_or(0) as u32,
            max: maxs.get(i).and_then(Value::as_f64).unwrap_or(0.0),
            min: mins.get(i).and_then(Value::as_f64).unwrap_or(0.0),
        })
        .collect();
    Ok(Report {
        place,
        temperature: current["temperature_2m"].as_f64().ok_or("no temperature in the answer")?,
        code: current["weather_code"].as_u64().unwrap_or(0) as u32,
        wind: current["wind_speed_10m"].as_f64().unwrap_or(0.0),
        days,
    })
}

struct Weather {
    params: Params,
    report: Option<Report>,
    error: Option<String>,
}

impl Weather {
    fn refresh(&self, ctx: &Ctx<Self>) {
        let (sender, params) = (ctx.sender(), self.params.clone());
        std::thread::spawn(move || {
            sender.send(fetch(&params));
        });
    }

    fn spans(&self) -> Vec<Span<'static>> {
        match &self.report {
            Some(r) => vec![Span::raw(format!(" {} {:.0}° ", describe(r.code).0, r.temperature))],
            None => Vec::new(),
        }
    }

    fn forecast(&self, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let w = buf.area.width as usize;
        let Some(r) = &self.report else {
            let text = self.error.as_deref().unwrap_or("loading…");
            if buf.area.height > 0 {
                buf.set_stringn(0, 0, text, w, theme.dimmed());
            }
            return;
        };
        let (glyph, text) = describe(r.code);
        let lines = [
            Line::from(vec![Span::styled(format!("{glyph} {:.0}°", r.temperature), theme.text().add_modifier(Modifier::BOLD)), ui.dim(format!("  {text}, wind {:.0} km/h", r.wind))]),
            Line::from(ui.dim(r.place.clone())),
        ];
        for (y, line) in lines.iter().enumerate() {
            if (y as u16) < buf.area.height {
                buf.set_line(0, y as u16, line, buf.area.width);
            }
        }
        for (i, day) in r.days.iter().enumerate() {
            let y = 3 + i as u16;
            if y >= buf.area.height {
                break;
            }
            let label = day.date.get(5..).unwrap_or(&day.date).to_string();
            let line = Line::from(vec![
                ui.dim(format!("{label:<6}")),
                ui.text(format!("{} ", describe(day.code).0)),
                Span::styled(format!("{:>4.0}°", day.max), Style::new().fg(theme.red)),
                Span::styled(format!("{:>4.0}°", day.min), Style::new().fg(theme.blue)),
                ui.dim(format!("  {}", describe(day.code).1)),
            ]);
            buf.set_line(0, y, &line, buf.area.width);
        }
    }
}

impl RashellWidget for Weather {
    type Message = Result<Report, String>;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let params: Params = ctx.params().unwrap_or_default();
        ctx.every(Duration::from_secs(params.interval.max(60)));
        let weather = Weather { params, report: None, error: None };
        weather.refresh(ctx);
        weather
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Self::Message>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Timer(_) => {
                self.refresh(ctx);
                Redraw::No
            }
            Event::Message(Ok(report)) => {
                self.report = Some(report);
                self.error = None;
                Redraw::Yes
            }
            Event::Message(Err(e)) => {
                ctx.log(Level::Warn, e.clone());
                self.error = Some(e);
                Redraw::Yes
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.refresh(ctx);
                Redraw::No
            }
            Event::Theme => Redraw::Yes,
            Event::Click { surface, .. } if !popup(ctx, surface) => {
                ctx.toggle_popup(PopupSpec::new("weather", (44, 10)));
                Redraw::No
            }
            Event::Activate { .. } => {
                ctx.toggle_popup(PopupSpec::new("weather", (44, 10)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_bar() { surface.extent(&self.spans()) } else { surface.max }
    }

    fn render(&mut self, _ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_bar() {
            ui.segment(buf, 0, 0, &self.spans(), Some(0));
        } else {
            self.forecast(buf, ui);
        }
    }
}

fn main() {
    rashell_widget::run::<Weather>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::testing::{Harness, text};

    const ANSWER: &str = r#"{"current":{"temperature_2m":14.3,"weather_code":2,"wind_speed_10m":11.0},
        "daily":{"time":["2026-12-09","2026-12-10"],"weather_code":[2,61],"temperature_2m_max":[15.1,12.0],"temperature_2m_min":[6.0,5.5]}}"#;

    #[test]
    fn parses_forecasts() {
        let report = parse(&rashell_widget::serde_json::from_str(ANSWER).unwrap(), "Paris".into()).unwrap();
        assert_eq!((report.temperature, report.code, report.days.len()), (14.3, 2, 2));
        assert_eq!(report.days[1].code, 61);
        assert!(parse(&rashell_widget::serde_json::from_str("{}").unwrap(), "x".into()).is_err());
        assert_eq!(encode("New York"), "New%20York");
    }

    #[test]
    fn draws_at_any_size() {
        let report = parse(&rashell_widget::serde_json::from_str(ANSWER).unwrap(), "Paris".into()).unwrap();
        let mut h = Harness::<Weather>::new(r#"{"interval":3600}"#);
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        h.event(Event::Message(Ok(report)));
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        assert!(text(&h.render_bar((20, 1)))[0].contains("14°"));
    }
}
