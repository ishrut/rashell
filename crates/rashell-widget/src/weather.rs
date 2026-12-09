//! The weather from open-meteo.com (no account needed), fetched with
//! `curl`: current conditions and a daily forecast. Used by the bundled
//! `weather` and `control` widgets.

use std::process::Command;

use serde_json::Value;

/// Where to get the weather of.
#[derive(Debug, Clone, PartialEq)]
pub struct Location {
    /// A place name, looked up with open-meteo's geocoding.
    pub city: String,
    /// Exact coordinates instead.
    pub coordinates: Option<(f64, f64)>,
    pub fahrenheit: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Day {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub code: u32,
    pub max: f64,
    pub min: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub place: String,
    pub temperature: f64,
    pub code: u32,
    /// km/h.
    pub wind: f64,
    pub days: Vec<Day>,
}

/// A glyph and a description for a WMO weather code.
pub fn describe(code: u32) -> (&'static str, &'static str) {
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
    serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())
}

/// Spaces and such in a query parameter.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// The coordinates and proper name of a place, with open-meteo's
/// geocoding (blocking).
pub fn geocode(city: &str) -> Result<(f64, f64, String), String> {
    if city.trim().is_empty() {
        return Err("no place set: `[location]` in the configuration".into());
    }
    let found = curl(&format!("https://geocoding-api.open-meteo.com/v1/search?count=1&name={}", encode(city)))?;
    let first = &found["results"][0];
    let (Some(lat), Some(lon)) = (first["latitude"].as_f64(), first["longitude"].as_f64()) else {
        return Err(format!("no place named {city}"));
    };
    Ok((lat, lon, first["name"].as_str().unwrap_or(city).to_string()))
}

/// Fetches the weather (blocking: call it from a thread).
pub fn fetch(location: &Location) -> Result<Report, String> {
    let (lat, lon, place) = match location.coordinates {
        Some((lat, lon)) => (lat, lon, location.city.clone()),
        None => geocode(&location.city)?,
    };
    let unit = if location.fahrenheit { "&temperature_unit=fahrenheit" } else { "" };
    let data = curl(&format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}&current=temperature_2m,weather_code,wind_speed_10m&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto{unit}"
    ))?;
    parse(&data, place)
}

/// Reads open-meteo's forecast answer.
pub fn parse(data: &Value, place: String) -> Result<Report, String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"current":{"temperature_2m":14.3,"weather_code":2,"wind_speed_10m":11.0},
        "daily":{"time":["2026-12-09","2026-12-10"],"weather_code":[2,61],"temperature_2m_max":[15.1,12.0],"temperature_2m_min":[6.0,5.5]}}"#;

    #[test]
    fn parses_forecasts() {
        let report = parse(&serde_json::from_str(ANSWER).unwrap(), "Paris".into()).unwrap();
        assert_eq!((report.temperature, report.code, report.days.len()), (14.3, 2, 2));
        assert_eq!(report.days[1].code, 61);
        assert!(parse(&serde_json::from_str("{}").unwrap(), "x".into()).is_err());
        assert_eq!(encode("New York"), "New%20York");
        assert_eq!(describe(61).1, "rain");
    }
}
