//! Display brightness: backlights from sysfs (set through logind, so no
//! root is needed) and external monitors with `ddcutil` when installed.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use rashell_widget::api::hardware::{Brightness, Display};
use zbus::blocking::{Connection, Proxy};

use super::{Kick, Shared};

const BACKLIGHT: &str = "/sys/class/backlight";
/// ddcutil is slow (a second per monitor): read external monitors this often.
const DDC_INTERVAL: Duration = Duration::from_secs(60);

fn read_number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn backlights() -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(BACKLIGHT) else { return Vec::new() };
    let mut list: Vec<_> = entries.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    list.sort();
    list
}

/// `(bus, model)` of the monitors ddcutil finds.
fn ddc_displays() -> Vec<(String, String)> {
    let Some(text) = crate::ui::output_of("ddcutil", &["detect", "--brief"]) else { return Vec::new() };
    let mut list = Vec::new();
    let mut bus = None;
    for line in text.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("I2C bus:") {
            bus = rest.trim().rsplit('-').next().map(String::from);
        } else if let Some(model) = line.strip_prefix("Monitor:")
            && let Some(bus) = bus.take()
        {
            let name = model.trim().split(':').nth(1).unwrap_or(model.trim()).to_string();
            list.push((bus, name));
        }
    }
    list
}

/// The brightness of a ddc monitor, from `getvcp 10 --brief`: `VCP 10 C 60 100`.
fn ddc_get(bus: &str) -> Option<u8> {
    let text = crate::ui::output_of("ddcutil", &["--bus", bus, "getvcp", "10", "--brief"])?;
    let fields: Vec<&str> = text.split_whitespace().collect();
    let (current, max): (f32, f32) = (fields.get(3)?.parse().ok()?, fields.get(4)?.parse().ok()?);
    Some((current * 100.0 / max.max(1.0)).round() as u8)
}

pub fn run(shared: Shared, kick: Kick) {
    let mut ddc: Vec<Display> = Vec::new();
    let mut ddc_read: Option<Instant> = None;
    let has_ddcutil = crate::ui::on_path("ddcutil");
    loop {
        let mut displays: Vec<Display> = backlights()
            .into_iter()
            .filter_map(|(name, path)| {
                let (now, max) = (read_number(&path.join("brightness"))?, read_number(&path.join("max_brightness"))?);
                Some(Display { id: format!("backlight:{name}"), name, percent: (now * 100 / max.max(1)) as u8 })
            })
            .collect();
        if has_ddcutil && ddc_read.is_none_or(|t| t.elapsed() >= DDC_INTERVAL) {
            ddc_read = Some(Instant::now());
            ddc = ddc_displays()
                .into_iter()
                .filter_map(|(bus, name)| Some(Display { id: format!("ddc:{bus}"), name, percent: ddc_get(&bus)? }))
                .collect();
        }
        displays.extend(ddc.iter().cloned());
        shared.lock().brightness = Brightness { displays, ..Default::default() };
        kick.wait(Duration::from_secs(5));
    }
}

/// Sets a display (`backlight:<name>` or `ddc:<bus>`) to a percentage.
pub fn set(id: &str, percent: u8) -> Result<(), String> {
    let percent = percent.min(100);
    if let Some(name) = id.strip_prefix("backlight:") {
        let max = read_number(&Path::new(BACKLIGHT).join(name).join("max_brightness")).ok_or("no such backlight")?;
        let value = (max * u64::from(percent) / 100).max(1) as u32;
        let conn = Connection::system().map_err(|e| e.to_string())?;
        let session = Proxy::new(&conn, "org.freedesktop.login1", "/org/freedesktop/login1/session/auto", "org.freedesktop.login1.Session")
            .map_err(|e| e.to_string())?;
        return session.call_method("SetBrightness", &("backlight", name, value)).map(drop).map_err(|e| e.to_string());
    }
    if let Some(bus) = id.strip_prefix("ddc:") {
        crate::ui::spawn_detached("ddcutil", &["--bus", bus, "setvcp", "10", &percent.to_string()]);
        return Ok(());
    }
    Err(format!("unknown display {id}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn missing_backlights_are_empty() {
        // no panic on machines without a backlight
        let _ = super::backlights();
    }
}
