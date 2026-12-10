//! The weather from open-meteo.com (no account needed), fetched with
//! `curl`. In the bar the current conditions, in the popup and on the
//! desktop the forecast of the coming days.

use std::time::Duration;

use crate::widgets::sdk::api::Shell;
use crate::widgets::sdk::api::shell::Place;
use crate::widgets::sdk::prelude::*;
use crate::widgets::sdk::weather::{Location, Report, describe};

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "weather",
    surfaces: &["bar", "popup", "desktop"],
    launcher: None,
    params: r#"
city = ""               # empty: the shell's `[location]`; else looked up
latitude = 0.0           # or exact coordinates (both non-zero)
longitude = 0.0
units = "celsius"        # or "fahrenheit"
interval = 900           # seconds between updates
"#,
};

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    city: String,
    latitude: f64,
    longitude: f64,
    units: String,
    interval: u64,
}

impl Params {
    /// Its own place, else the shell's `[location]`.
    fn location(&self, shared: Option<&Place>) -> Option<Location> {
        let fahrenheit = self.units == "fahrenheit";
        if self.latitude != 0.0 || self.longitude != 0.0 {
            return Some(Location { city: self.city.clone(), coordinates: Some((self.latitude, self.longitude)), fahrenheit });
        }
        if !self.city.trim().is_empty() {
            return Some(Location { city: self.city.clone(), coordinates: None, fahrenheit });
        }
        shared.map(|p| Location { city: p.name.clone(), coordinates: Some((p.latitude, p.longitude)), fahrenheit })
    }
}

impl Default for Params {
    fn default() -> Self {
        Self { city: String::new(), latitude: 0.0, longitude: 0.0, units: "celsius".into(), interval: 900 }
    }
}

pub struct Weather {
    params: Params,
    /// The shell's place last used.
    place: Option<Place>,
    report: Option<Report>,
    error: Option<String>,
}

impl Weather {
    fn refresh(&self, ctx: &Ctx<Self>) {
        let sender = ctx.sender();
        let Some(location) = self.params.location(self.place.as_ref()) else {
            sender.send(Err("set `[location]` (or the widget's `city`)".into()));
            return;
        };
        std::thread::spawn(move || {
            sender.send(crate::widgets::sdk::weather::fetch(&location));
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
        ctx.subscribe::<Shell>();
        let weather = Weather { params, place: None, report: None, error: None };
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
            Event::State(_) => {
                // the shell's place arrived or moved
                let place = ctx.state::<Shell>().and_then(|s| s.location.clone());
                if place != self.place {
                    self.place = place;
                    self.refresh(ctx);
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::testing::{Harness, text};

    const ANSWER: &str = r#"{"current":{"temperature_2m":14.3,"weather_code":2,"wind_speed_10m":11.0},
        "daily":{"time":["2026-12-09","2026-12-10"],"weather_code":[2,61],"temperature_2m_max":[15.1,12.0],"temperature_2m_min":[6.0,5.5]}}"#;

    #[test]
    fn picks_a_place() {
        let shared = Place { name: "Lyon".into(), latitude: 45.76, longitude: 4.83 };
        let none = Params::default();
        assert_eq!(none.location(None), None);
        assert_eq!(none.location(Some(&shared)).unwrap().coordinates, Some((45.76, 4.83)));
        let own = Params { city: "Oslo".into(), ..Params::default() };
        let picked = own.location(Some(&shared)).unwrap();
        assert_eq!((picked.city.as_str(), picked.coordinates), ("Oslo", None));
    }

    #[test]
    fn draws_at_any_size() {
        let report = crate::widgets::sdk::weather::parse(&serde_json::from_str(ANSWER).unwrap(), "Paris".into()).unwrap();
        let mut h = Harness::<Weather>::new(r#"{"interval":3600}"#);
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        h.event(Event::Message(Ok(report)));
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        assert!(text(&h.render_bar((20, 1)))[0].contains("14°"));
    }
}
