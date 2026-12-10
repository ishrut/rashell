//! Changing wallpapers on their own: a slideshow over names, pictures and
//! folders of pictures every `interval` seconds, in order or shuffled,
//! paused while the screen is locked or a window is fullscreen; and the
//! `dark` / `light` wallpapers when the theme's mode switches.

use std::time::{Duration, Instant};

use crate::core::bus::Bus;
use crate::core::config::WallpaperConfig;

/// The wallpapers of a slideshow: names as they are, folders as their
/// pictures (sorted), `~/` expanded.
pub fn entries(list: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for entry in list {
        let path = match entry.strip_prefix("~/") {
            Some(rest) => std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
            None => std::path::PathBuf::from(entry),
        };
        if (entry.starts_with('/') || entry.starts_with('~')) && path.is_dir() {
            let mut pictures: Vec<String> =
                std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| super::image::is_image(p)).map(|p| p.to_string_lossy().into_owned()).collect();
            pictures.sort();
            out.extend(pictures);
        } else if entry.starts_with('~') {
            out.push(path.to_string_lossy().into_owned());
        } else {
            out.push(entry.clone());
        }
    }
    out
}

/// The next wallpaper after `current`: the following one, or a random other
/// one when shuffling.
pub fn next(list: &[String], current: &str, shuffle: bool, seed: u64) -> Option<String> {
    if list.is_empty() {
        return None;
    }
    let at = list.iter().position(|n| n == current);
    if shuffle && list.len() > 1 {
        let mut pick = (seed % list.len() as u64) as usize;
        if Some(pick) == at {
            pick = (pick + 1) % list.len();
        }
        return Some(list[pick].clone());
    }
    Some(list[at.map_or(0, |i| (i + 1) % list.len())].clone())
}

/// Whether the slideshow should wait: locked, or a fullscreen window.
fn paused() -> bool {
    if crate::lock::running() {
        return true;
    }
    let Some(shared) = crate::services::global() else { return false };
    let sizes = crate::compositor::get().output_sizes();
    fullscreen(&shared.lock().compositor, &sizes)
}

/// Whether a window is fullscreen: as large as its output, on a workspace
/// shown there.
fn fullscreen(compositor: &crate::compositor::State, output_sizes: &[(String, (u32, u32))]) -> bool {
    compositor.windows.iter().any(|w| {
        let Some(ws) = w.workspace_id.and_then(|id| compositor.workspaces.iter().find(|ws| ws.id == id && ws.is_active)) else { return false };
        let Some((_, size)) = output_sizes.iter().find(|(name, _)| Some(name) == ws.output.as_ref()) else { return false };
        w.size.is_some_and(|(width, height)| width >= size.0 && height >= size.1)
    })
}

fn set(bus: &Bus, name: &str) {
    let config = bus.config().get();
    match super::select(&config, "set", Some(name)) {
        Ok(name) => {
            crate::core::log::info!("wallpaper: {name}");
            bus.wallpaper_changed();
        }
        Err(e) => crate::core::log::warn!("wallpaper: {e}"),
    }
}

/// Runs the slideshow and the dark/light switch until the daemon stops.
pub fn run(bus: &Bus) {
    let mut changed_at = Instant::now();
    let mut dark: Option<bool> = None;
    let mut rng = super::Rng::seeded();
    while !bus.stopping() {
        std::thread::sleep(Duration::from_secs(1));
        let config = bus.config().get();
        let wp: &WallpaperConfig = &config.wallpaper;
        // the theme's mode switched: its wallpaper
        let mode = config.theme.dark;
        if dark != Some(mode) {
            let first = dark.is_none();
            dark = Some(mode);
            let wanted = if mode { &wp.dark } else { &wp.light };
            if !wanted.is_empty() && (!first || super::selected(&config) != *wanted) {
                set(bus, wanted);
                changed_at = Instant::now();
            }
        }
        if wp.slideshow.is_empty() || changed_at.elapsed() < Duration::from_secs(wp.interval.max(10)) {
            continue;
        }
        if paused() {
            continue;
        }
        let list = entries(&wp.slideshow);
        if let Some(name) = next(&list, &super::selected(&config), wp.shuffle, rng.next()) {
            set(bus, &name);
        }
        changed_at = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_shuffle() {
        let list: Vec<String> = ["matrix", "fire", "peaks"].map(String::from).to_vec();
        assert_eq!(next(&list, "matrix", false, 0).as_deref(), Some("fire"));
        assert_eq!(next(&list, "peaks", false, 0).as_deref(), Some("matrix"));
        assert_eq!(next(&list, "elsewhere", false, 0).as_deref(), Some("matrix"));
        // shuffling never picks the same one twice in a row
        for seed in 0..20 {
            assert_ne!(next(&list, "fire", true, seed).as_deref(), Some("fire"));
        }
        assert_eq!(next(&[], "x", false, 0), None);
    }

    #[test]
    fn folders_become_their_pictures() {
        let dir = std::env::temp_dir().join(format!("rashell-slideshow-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for f in ["b.png", "a.jpg", "notes.txt"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let list = entries(&[dir.to_string_lossy().into_owned(), "city".into()]);
        assert_eq!(list.len(), 3);
        assert!(list[0].ends_with("a.jpg") && list[1].ends_with("b.png") && list[2] == "city");
        let _ = std::fs::remove_dir_all(dir);
    }
}
