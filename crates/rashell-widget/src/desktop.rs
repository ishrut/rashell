//! Desktop entries: names, icons and commands of applications, for
//! widgets showing windows (taskbar) or launching apps.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

/// What a desktop entry says about an application.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DesktopEntry {
    /// The file name without `.desktop`, e.g. `org.mozilla.firefox`.
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub exec: Option<String>,
    pub wm_class: Option<String>,
}

fn data_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    let system = std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    std::iter::once(home).chain(system.split(':').filter(|s| !s.is_empty()).map(PathBuf::from)).collect()
}

/// Parses the `[Desktop Entry]` group.
pub fn parse(id: &str, text: &str) -> DesktopEntry {
    let mut entry = DesktopEntry { id: id.to_string(), ..Default::default() };
    let mut in_entry = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| in_entry) else { continue };
        let value = value.trim().to_string();
        match key.trim() {
            "Name" if entry.name.is_empty() => entry.name = value,
            "Icon" => entry.icon = Some(value),
            "Exec" => entry.exec = Some(value),
            "StartupWMClass" => entry.wm_class = Some(value),
            _ => {}
        }
    }
    entry
}

/// Every desktop entry, by lowercase id; the first directory wins.
fn entries() -> &'static Mutex<HashMap<String, DesktopEntry>> {
    static ENTRIES: OnceLock<Mutex<HashMap<String, DesktopEntry>>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let mut map = HashMap::new();
        for dir in data_dirs() {
            let Ok(files) = std::fs::read_dir(dir.join("applications")) else { continue };
            for file in files.flatten() {
                let path = file.path();
                let Some(id) = path.file_name().and_then(|n| n.to_str()).and_then(|n| n.strip_suffix(".desktop")) else { continue };
                if map.contains_key(&id.to_lowercase()) {
                    continue;
                }
                if let Ok(text) = std::fs::read_to_string(&path) {
                    map.insert(id.to_lowercase(), parse(id, &text));
                }
            }
        }
        Mutex::new(map)
    })
}

/// The desktop entry of a window's app id (niri's `app_id`), matched by
/// file name, the last part of a reverse-DNS name, or `StartupWMClass`.
pub fn for_app_id(app_id: &str) -> Option<DesktopEntry> {
    let key = app_id.to_lowercase();
    let map = entries().lock().ok()?;
    if let Some(entry) = map.get(&key) {
        return Some(entry.clone());
    }
    map.values()
        .find(|e| {
            e.wm_class.as_ref().is_some_and(|c| c.eq_ignore_ascii_case(app_id))
                || e.id.rsplit('.').next().is_some_and(|last| last.eq_ignore_ascii_case(&key))
        })
        .cloned()
}

/// The icon name for a window's app id: its desktop entry's, or the app id.
pub fn icon_for_app_id(app_id: &str) -> String {
    for_app_id(app_id).and_then(|e| e.icon).unwrap_or_else(|| app_id.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_entries() {
        let entry = parse("foot", "[Desktop Entry]\nName=Foot\nName[de]=Fuß\nIcon=foot\nExec=foot\nStartupWMClass=Foot\n[Desktop Action x]\nIcon=other");
        assert_eq!(entry, DesktopEntry { id: "foot".into(), name: "Foot".into(), icon: Some("foot".into()), exec: Some("foot".into()), wm_class: Some("Foot".into()) });
    }
}
