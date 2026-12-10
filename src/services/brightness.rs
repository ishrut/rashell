//! Display brightness: backlights from sysfs (set through logind, so no
//! root is needed, and followed through kernel uevents) and external
//! monitors over DDC/CI (see [`ddc`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::widgets::kit::api::hardware::{Brightness, Display};
use zbus::blocking::{Connection, Proxy};

use super::{Kick, Shared};

const BACKLIGHT: &str = "/sys/class/backlight";

fn read_number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

fn backlights() -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(BACKLIGHT) else { return Vec::new() };
    let mut list: Vec<_> = entries.flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect();
    list.sort();
    list
}

/// External monitors over DDC/CI: through the `ddcutil-service` D-Bus
/// daemon when it runs (fast, detection cached there), otherwise the
/// `ddcutil` command. DDC is slow (tens of milliseconds per exchange, a
/// second for a `ddcutil` run), so it has a thread of its own and the
/// levels are cached.
mod ddc {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use crate::widgets::kit::api::hardware::Display;
    use zbus::blocking::{Connection, Proxy};

    use super::super::Kick;

    const SERVICE: &str = "com.ddcutil.DdcutilService";
    const OBJECT: &str = "/com/ddcutil/DdcutilObject";
    const INTERFACE: &str = "com.ddcutil.DdcutilInterface";
    /// How often levels are read again (they change on the monitor's own buttons).
    const READ_EVERY: Duration = Duration::from_secs(60);

    /// The monitors and their levels, as last read or set.
    pub static DISPLAYS: Mutex<Vec<Display>> = Mutex::new(Vec::new());

    /// `(bus or display number, model)` of the monitors `ddcutil detect --brief` lists.
    pub fn parse_detect(text: &str) -> Vec<(String, String)> {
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

    /// The level from `getvcp 10 --brief`: `VCP 10 C 60 100`.
    pub fn parse_getvcp(text: &str) -> Option<u8> {
        let fields: Vec<&str> = text.split_whitespace().collect();
        let (current, max): (f32, f32) = (fields.get(3)?.parse().ok()?, fields.get(4)?.parse().ok()?);
        Some((current * 100.0 / max.max(1.0)).round() as u8)
    }

    fn service() -> Option<Proxy<'static>> {
        let conn = Connection::session().ok()?;
        let proxy = Proxy::new(&conn, SERVICE, OBJECT, INTERFACE).ok()?;
        proxy.introspect().ok().map(|_| proxy)
    }

    /// `(id, model)`: `svc:<display number>` through the service, `ddc:<bus>` through the command.
    fn detect() -> Vec<(String, String)> {
        if let Some(proxy) = service() {
            // Detect(flags) -> (count, [(number, usb bus, usb device, maker, model,
            // serial, product code, edid, binary serial)], status, message)
            type Detail = (i32, i32, i32, String, String, String, u16, String, u32);
            let reply: Option<(i32, Vec<Detail>, i32, String)> = proxy.call("Detect", &(0u32,)).ok();
            if let Some((_, displays, 0, _)) = reply {
                return displays.into_iter().map(|d| (format!("svc:{}", d.0), d.4)).collect();
            }
        }
        crate::ui::output_of("ddcutil", &["detect", "--brief"]).map(|t| parse_detect(&t).into_iter().map(|(bus, model)| (format!("ddc:{bus}"), model)).collect()).unwrap_or_default()
    }

    fn get(id: &str) -> Option<u8> {
        if let Some(number) = id.strip_prefix("svc:").and_then(|n| n.parse::<i32>().ok()) {
            let (current, max, _, status, _): (u16, u16, String, i32, String) = service()?.call("GetVcp", &(number, "", 0x10u8, 0u32)).ok()?;
            return (status == 0).then(|| (f32::from(current) * 100.0 / f32::from(max.max(1))).round() as u8);
        }
        let bus = id.strip_prefix("ddc:")?;
        parse_getvcp(&crate::ui::output_of("ddcutil", &["--bus", bus, "getvcp", "10", "--brief"])?)
    }

    /// Sets a monitor's level; the cache changes at once, the monitor follows.
    pub fn set(id: &str, percent: u8) -> Result<(), String> {
        if let Some(d) = DISPLAYS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|d| d.id == id) {
            d.percent = percent;
        }
        if let Some(number) = id.strip_prefix("svc:").and_then(|n| n.parse::<i32>().ok()) {
            let proxy = service().ok_or("ddcutil-service stopped")?;
            // the level is 0 to 100 on almost every monitor
            let (status, message): (i32, String) = proxy.call("SetVcp", &(number, "", 0x10u8, u16::from(percent), 0u32)).map_err(|e| e.to_string())?;
            return if status == 0 { Ok(()) } else { Err(message) };
        }
        let bus = id.strip_prefix("ddc:").ok_or("not a DDC display")?;
        // no read back: the monitor is trusted, which halves the time
        crate::ui::spawn_detached("ddcutil", &["--bus", bus, "--noverify", "setvcp", "10", &percent.to_string()]);
        Ok(())
    }

    /// How many monitors are plugged in, from the kernel's connector states.
    fn connected() -> usize {
        std::fs::read_dir("/sys/class/drm")
            .map(|entries| entries.flatten().filter(|e| std::fs::read_to_string(e.path().join("status")).is_ok_and(|s| s.trim() == "connected")).count())
            .unwrap_or(0)
    }

    /// Detects the monitors when their number changes, and reads their
    /// levels now and then, kicking the brightness service with news.
    pub fn run(kick: Kick) {
        if !crate::ui::on_path("ddcutil") && service().is_none() {
            return;
        }
        let mut monitors: Vec<(String, String)> = Vec::new();
        let mut seen = usize::MAX;
        let mut read_at: Option<Instant> = None;
        loop {
            let now = connected();
            if now != seen {
                seen = now;
                monitors = detect();
                read_at = None;
            }
            if read_at.is_none_or(|t| t.elapsed() >= READ_EVERY) {
                read_at = Some(Instant::now());
                let displays: Vec<Display> = monitors.iter().filter_map(|(id, name)| Some(Display { id: id.clone(), name: name.clone(), percent: get(id)? })).collect();
                *DISPLAYS.lock().unwrap_or_else(|e| e.into_inner()) = displays;
                kick.kick();
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

pub fn run(shared: Shared, kick: Kick) {
    let ddc_kick = kick.clone();
    super::spawn("ddc", move || ddc::run(ddc_kick));
    loop {
        let mut displays: Vec<Display> = backlights()
            .into_iter()
            .filter_map(|(name, path)| {
                let (now, max) = (read_number(&path.join("brightness"))?, read_number(&path.join("max_brightness"))?);
                Some(Display { id: format!("backlight:{name}"), name, percent: (now * 100 / max.max(1)) as u8 })
            })
            .collect();
        displays.extend(ddc::DISPLAYS.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
        shared.lock().brightness = Brightness { displays, ..Default::default() };
        // backlight uevents and DDC reads wake it
        kick.wait(Duration::from_secs(30));
    }
}

/// Sets a display (`backlight:<name>`, `ddc:<bus>` or `svc:<n>`) to a percentage.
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
    if id.starts_with("ddc:") || id.starts_with("svc:") {
        return ddc::set(id, percent);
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

    #[test]
    fn ddcutil_output() {
        let detect = "Display 1\n   I2C bus:  /dev/i2c-5\n   Monitor:  ACR:KA272 G0:1512112303W01\n\nInvalid display\n   I2C bus:  /dev/i2c-7\n";
        assert_eq!(super::ddc::parse_detect(detect), [("5".to_string(), "KA272 G0".to_string())]);
        assert_eq!(super::ddc::parse_getvcp("VCP 10 C 60 100"), Some(60));
        assert_eq!(super::ddc::parse_getvcp("VCP 10 ERR"), None);
    }
}
