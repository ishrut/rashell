//! Where the user is: `[location]`, a city or coordinates, set by hand.
//! A city is turned into coordinates once with open-meteo's geocoding (the
//! service the weather comes from) and cached in the state directory.
//! Weather, the control center, the sun schedule of the theme and night
//! light use it unless they are given their own place.

use std::sync::Mutex;
use std::time::Duration;

use crate::widgets::kit::api::shell::Place;

use crate::core::bus::Bus;
use crate::core::config::LocationConfig;

static CURRENT: Mutex<Option<Place>> = Mutex::new(None);

/// The place, once known.
pub fn current() -> Option<Place> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn cache_file() -> std::path::PathBuf {
    crate::core::config::state_dir().join("location.json")
}

/// The place for a configuration: coordinates as given, a city from the
/// cache, or `None` when it must be looked up.
fn known(config: &LocationConfig) -> Option<Place> {
    if config.latitude != 0.0 || config.longitude != 0.0 {
        return Some(Place { name: config.city.clone(), latitude: config.latitude, longitude: config.longitude });
    }
    let cached: (String, Place) = serde_json::from_str(&std::fs::read_to_string(cache_file()).ok()?).ok()?;
    (cached.0 == config.city).then_some(cached.1)
}

/// Follows `[location]`, looking cities up when they change.
pub fn run(bus: &Bus) {
    let mut done: Option<LocationConfig> = None;
    while !bus.stopping() {
        let config = bus.config().get().location.clone();
        if done.as_ref() != Some(&config) {
            let place = if config.city.trim().is_empty() && config.latitude == 0.0 && config.longitude == 0.0 {
                Some(None)
            } else if let Some(place) = known(&config) {
                Some(Some(place))
            } else {
                match crate::widgets::kit::weather::geocode(&config.city) {
                    Ok((latitude, longitude, name)) => {
                        let place = Place { name, latitude, longitude };
                        if let Ok(text) = serde_json::to_string(&(&config.city, &place)) {
                            let _ = std::fs::write(cache_file(), text);
                        }
                        Some(Some(place))
                    }
                    Err(e) => {
                        crate::core::log::warn!("location: {e}");
                        // offline: try again in a while
                        None
                    }
                }
            };
            if let Some(place) = place {
                *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = place;
                done = Some(config);
                // widgets showing the weather follow at once
                if let Some(shared) = crate::services::global() {
                    shared.touch();
                }
            }
        }
        std::thread::sleep(Duration::from_secs(if done.is_some() { 2 } else { 60 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_need_no_lookup() {
        let config = LocationConfig { city: "Home".into(), latitude: 48.85, longitude: 2.35 };
        assert_eq!(known(&config), Some(Place { name: "Home".into(), latitude: 48.85, longitude: 2.35 }));
    }
}
