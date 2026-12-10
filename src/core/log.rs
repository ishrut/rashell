//! Minimal leveled logging to stderr.
//!
//! `RASHELL_LOG` sets the most verbose level shown: `error`, `warn`, `info`
//! (the default) or `debug`. Lines are tagged with the name of the thread,
//! which is the component (`bar`, `wallpaper@DP-1`, ...). When stderr is
//! connected to the journal (`JOURNAL_STREAM` names its device and inode),
//! lines start with a `<N>` syslog priority, which the journal turns into
//! the message priority.

use std::fmt;
use std::io::Write;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 3,
    Warn = 4,
    Info = 6,
    Debug = 7,
}

impl Level {
    fn name(self) -> &'static str {
        match self {
            Level::Error => "error",
            Level::Warn => "warn",
            Level::Info => "info",
            Level::Debug => "debug",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "error" => Level::Error,
            "warn" | "warning" => Level::Warn,
            "info" => Level::Info,
            "debug" | "trace" => Level::Debug,
            _ => return None,
        })
    }
}

struct Settings {
    max: Level,
    journal: bool,
}

fn settings() -> &'static Settings {
    static SETTINGS: OnceLock<Settings> = OnceLock::new();
    SETTINGS.get_or_init(|| Settings {
        max: std::env::var("RASHELL_LOG").ok().and_then(|v| Level::parse(&v)).unwrap_or(Level::Info),
        journal: stderr_is_journal(),
    })
}

/// Whether stderr is the stream systemd connected to the journal. The
/// variable is inherited by children whose stderr goes elsewhere, so the
/// device and inode it names are compared with those of stderr.
fn stderr_is_journal() -> bool {
    let Ok(value) = std::env::var("JOURNAL_STREAM") else { return false };
    let Some((dev, ino)) = value.split_once(':') else { return false };
    let (Ok(dev), Ok(ino)) = (dev.parse::<u64>(), ino.parse::<u64>()) else { return false };
    // SAFETY: `stat` is valid for writes and fd 2 is only read
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    let ok = unsafe { libc::fstat(2, &mut stat) } == 0;
    ok && stat.st_dev as u64 == dev && stat.st_ino as u64 == ino
}

pub fn enabled(level: Level) -> bool {
    level <= settings().max
}

/// Formats one log line, see the module documentation.
fn format_line(level: Level, journal: bool, component: Option<&str>, args: fmt::Arguments) -> String {
    let component = component.filter(|c| *c != "main").map(|c| format!("{c}: ")).unwrap_or_default();
    if journal {
        format!("<{}>{component}{args}\n", level as u8)
    } else {
        format!("rashell: {}{component}{args}\n", if level == Level::Info { String::new() } else { format!("{}: ", level.name()) })
    }
}

pub fn write(level: Level, args: fmt::Arguments) {
    let settings = settings();
    if level > settings.max {
        return;
    }
    let line = format_line(level, settings.journal, std::thread::current().name(), args);
    // one write per line, so lines of different threads don't interleave
    let _ = std::io::stderr().lock().write_all(line.as_bytes());
}

macro_rules! log_error {
    ($($arg:tt)*) => { $crate::core::log::write($crate::core::log::Level::Error, format_args!($($arg)*)) };
}
macro_rules! log_warn {
    ($($arg:tt)*) => { $crate::core::log::write($crate::core::log::Level::Warn, format_args!($($arg)*)) };
}
macro_rules! log_info {
    ($($arg:tt)*) => { $crate::core::log::write($crate::core::log::Level::Info, format_args!($($arg)*)) };
}
macro_rules! log_debug {
    ($($arg:tt)*) => {
        if $crate::core::log::enabled($crate::core::log::Level::Debug) {
            $crate::core::log::write($crate::core::log::Level::Debug, format_args!($($arg)*))
        }
    };
}
pub(crate) use {log_debug as debug, log_error as error, log_info as info, log_warn as warn};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_tagged() {
        assert_eq!(format_line(Level::Warn, false, Some("bar"), format_args!("x {}", 1)), "rashell: warn: bar: x 1\n");
        assert_eq!(format_line(Level::Info, false, Some("main"), format_args!("hi")), "rashell: hi\n");
        assert_eq!(format_line(Level::Error, true, None, format_args!("boom")), "<3>boom\n");
    }

    #[test]
    fn levels_parse() {
        assert_eq!(Level::parse("DEBUG"), Some(Level::Debug));
        assert_eq!(Level::parse("warning"), Some(Level::Warn));
        assert_eq!(Level::parse("loud"), None);
        assert!(Level::Error < Level::Debug);
    }
}
