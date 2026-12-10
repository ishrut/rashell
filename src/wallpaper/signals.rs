//! What scenes can know about the shell: the time of day and daylight, the
//! audio spectrum, the workspace shown, the pointer over the exposed
//! desktop, notifications. Built each frame by whoever draws scenes (the
//! wallpaper with the shell's services, the lock with the time only).

use chrono::{Datelike, Local, Timelike};

/// Shell state for scenes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Signals {
    /// Local time, in hours (0 to 24).
    pub hour: f32,
    /// 0 at night, 1 in daylight, in between at dawn and dusk.
    pub daylight: f32,
    /// Audio spectrum, low frequencies first (0 to 1), empty when silent
    /// or not asked for.
    pub spectrum: Vec<f32>,
    /// Overall loudness, 0 to 1.
    pub level: f32,
    /// Position of the workspace shown on this output (0 is the first),
    /// gliding between whole numbers when switching, for parallax.
    pub workspace: f32,
    pub workspaces: usize,
    /// The cell under the pointer, while it is over the exposed desktop.
    pub pointer: Option<(u16, u16)>,
    /// Cells clicked since the last frame.
    pub clicks: Vec<(u16, u16)>,
    /// Notifications in the history.
    pub notifications: usize,
}

/// Daylight now: by the sun when the place is known, by the clock (light
/// from 7 to 19) otherwise. Dawn and dusk take about an hour.
pub fn daylight(place: Option<(f64, f64)>) -> f32 {
    let now = chrono::Utc::now();
    let ramp = |minutes_from_edge: f64| (minutes_from_edge / 45.0 + 0.5).clamp(0.0, 1.0) as f32;
    if let Some((lat, lon)) = place
        && let Some((rise, set)) = crate::widgets::sdk::sun::times(now.ordinal(), lat, lon)
    {
        let m = f64::from(now.hour() * 60 + now.minute()) + f64::from(now.second()) / 60.0;
        // the sun's times may wrap around midnight UTC
        let wrap = |x: f64| (x + 720.0).rem_euclid(1440.0) - 720.0;
        let (after_rise, before_set) = (wrap(m - rise), wrap(set - m));
        return ramp(after_rise).min(ramp(before_set));
    }
    let local = Local::now();
    let m = f64::from(local.hour() * 60 + local.minute());
    ramp(m - 7.0 * 60.0).min(ramp(19.0 * 60.0 - m))
}

/// The local hour, fractional.
pub fn hour() -> f32 {
    let now = Local::now();
    now.hour() as f32 + now.minute() as f32 / 60.0 + now.second() as f32 / 3600.0
}

/// Moves `current` toward `target`, smoothly over about a quarter second.
pub fn glide(current: f32, target: f32, dt: f32) -> f32 {
    if (target - current).abs() < 0.001 {
        return target;
    }
    current + (target - current) * (dt * 8.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daylight_and_glide() {
        let d = daylight(None);
        assert!((0.0..=1.0).contains(&d));
        assert!((0.0..=1.0).contains(&daylight(Some((48.85, 2.35)))));
        assert!((0.0..24.0).contains(&hour()));
        let mut x = 0.0;
        for _ in 0..60 {
            x = glide(x, 2.0, 1.0 / 30.0);
        }
        assert!((x - 2.0).abs() < 0.01);
    }
}
