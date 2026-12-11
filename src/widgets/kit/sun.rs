//! Sunrise and sunset, for the wallpaper scenes that follow daylight.
//! NOAA's general solar position approximation: good to a few minutes.

/// Sunrise and sunset of day `day_of_year` (1 to 366) at a place, in
/// minutes after midnight UTC. `None` during polar day or night.
pub fn times(day_of_year: u32, latitude: f64, longitude: f64) -> Option<(f64, f64)> {
    let gamma = 2.0 * std::f64::consts::PI / 365.0 * (f64::from(day_of_year) - 1.0);
    let eqtime = 229.18 * (0.000075 + 0.001868 * gamma.cos() - 0.032077 * gamma.sin() - 0.014615 * (2.0 * gamma).cos() - 0.040849 * (2.0 * gamma).sin());
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin() - 0.006758 * (2.0 * gamma).cos() + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();
    let lat = latitude.to_radians();
    // the sun's centre 0.833° below the horizon: refraction and its radius
    let cos_ha = (90.833f64.to_radians().cos()) / (lat.cos() * decl.cos()) - lat.tan() * decl.tan();
    if !(-1.0..=1.0).contains(&cos_ha) {
        return None;
    }
    let ha = cos_ha.acos().to_degrees();
    Some((720.0 - 4.0 * (longitude + ha) - eqtime, 720.0 - 4.0 * (longitude - ha) - eqtime))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paris_and_the_poles() {
        // Paris on the 21st of June: sunrise about 03:47 UTC, sunset about 19:58 UTC
        let (rise, set) = times(172, 48.85, 2.35).unwrap();
        assert!((rise - (3.0 * 60.0 + 47.0)).abs() < 8.0, "{rise}");
        assert!((set - (19.0 * 60.0 + 58.0)).abs() < 8.0, "{set}");
        // polar day and night
        assert!(times(172, 80.0, 0.0).is_none());
    }
}
