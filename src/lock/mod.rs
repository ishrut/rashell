//! Lock screen using the `ext-session-lock-v1` protocol, through raclettui's
//! [`SessionLock`]: one window per output, outputs plugged in while locked
//! get one too.
//!
//! Unlike a layer surface, a session lock is enforced by the compositor: if
//! rashell crashes the session stays locked, and running `rashell lock`
//! again from a TTY (`WAYLAND_DISPLAY=wayland-1 rashell lock`) takes over.
//! As an escape hatch, `pkill -USR1 -f 'rashell lock'` unlocks, like swaylock.
//!
//! Passwords are checked with the setuid `unix_chkpwd` helper of PAM's
//! `pam_unix`, which works on NixOS and other distributions without any
//! PAM service configuration.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use raclettui::event::{Event, KeyCode, KeyEventKind, KeyEventState, KeyboardEnhancementFlags};
use raclettui::lock::SessionLock;
use ratatui::Terminal;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Widget};

use crate::core::config::{Config, Theme};
use crate::wallpaper::{Ctx, Scene, Signals};
use crate::ui;

mod auth;
mod view;

use auth::{Secret, authenticate, username};
pub(crate) use auth::helper;
use view::{Check, Layout, View, draw, stars};

static FORCE_UNLOCK: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigusr1(_: libc::c_int) {
    FORCE_UNLOCK.store(true, Ordering::SeqCst);
}

/// Whether a `rashell lock` of this user is running.
pub fn running() -> bool {
    let me = std::env::current_exe().ok();
    let uid = unsafe { libc::getuid() };
    std::fs::read_dir("/proc").into_iter().flatten().flatten().any(|e| {
        let dir = e.path();
        let ours = std::fs::metadata(&dir).is_ok_and(|m| std::os::unix::fs::MetadataExt::uid(&m) == uid);
        let args = std::fs::read(dir.join("cmdline")).unwrap_or_default();
        let mut parts = args.split(|b| *b == 0);
        let exe = parts.next().map(|a| String::from_utf8_lossy(a).into_owned()).unwrap_or_default();
        let rashell = me.as_ref().is_some_and(|m| std::path::Path::new(&exe) == m.as_path()) || exe.ends_with("/rashell") || exe == "rashell";
        ours && rashell && parts.next() == Some(b"lock".as_slice())
    })
}

/// Starts `rashell lock` with `args` in its own process and session, so it
/// outlives the daemon. Its log goes where the daemon's goes, and a lock
/// that fails is reported.
pub fn spawn(args: &[&str]) {
    use std::os::unix::process::CommandExt;
    if running() {
        crate::core::log::debug!("already locked");
        return;
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("rashell"));
    let mut command = Command::new(&exe);
    command.arg("lock").args(args).stdin(Stdio::null());
    // SAFETY: setsid is async-signal-safe
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    match command.spawn() {
        Ok(mut child) => {
            let _ = std::thread::Builder::new().name("lock".into()).spawn(move || match child.wait() {
                Ok(status) if !status.success() => crate::core::log::error!("the lock screen failed ({status})"),
                Err(e) => crate::core::log::error!("the lock screen: {e}"),
                Ok(_) => {}
            });
        }
        Err(e) => crate::core::log::error!("cannot start the lock screen ({}): {e}", exe.display()),
    }
}

/// Checks what locking needs before asking for it, so a caller hears why
/// it would fail.
pub fn preflight() -> Result<(), String> {
    helper().map(drop).ok_or_else(|| "no setuid unix_chkpwd helper found, refusing to lock (passwords could not be checked)".to_string())
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_default()
}

/// What the lock shows besides the clock: local facts only (D-Bus,
/// the compositor), never anything from the network or scripts.
#[derive(Debug, Clone, Default, PartialEq)]
struct Info {
    /// Percent and whether charging.
    battery: Option<(f32, bool)>,
    /// Whether something plays. Never its title: apps choose titles, and
    /// text they control must not reach the lock.
    media: bool,
    /// Notifications waiting, in rashell's notification center.
    notifications: Option<usize>,
    /// The active keyboard layout.
    layout: Option<String>,
}

/// Reads `Info` (blocking: from a thread).
fn read_info(show: &[String]) -> Info {
    let wants = |k: &str| show.iter().any(|s| s == k);
    let mut info = Info::default();
    if wants("battery")
        && let Ok(conn) = zbus::blocking::Connection::system()
        && let Ok(display) = zbus::blocking::Proxy::new(&conn, "org.freedesktop.UPower", "/org/freedesktop/UPower/devices/DisplayDevice", "org.freedesktop.UPower.Device")
        && display.get_property::<bool>("IsPresent").unwrap_or(false)
    {
        let percent = display.get_property::<f64>("Percentage").unwrap_or(0.0) as f32;
        // 1 charging, 4 fully charged
        let state = display.get_property::<u32>("State").unwrap_or(0);
        info.battery = Some((percent, matches!(state, 1 | 4)));
    }
    if let Ok(conn) = zbus::blocking::Connection::session() {
        if wants("media") {
            info.media = crate::services::mpris::read_all(&conn).iter().any(|p| p.status == "Playing");
        }
        if wants("notifications") {
            let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "dev.rashell.Notifications");
            let history: Option<Vec<crate::services::notifications::Wire>> = proxy.ok().and_then(|p| p.call("History", &()).ok());
            info.notifications = history.map(|h| h.len());
        }
    }
    if wants("layout") {
        info.layout = crate::compositor::get().keyboard_layout();
    }
    info
}

/// How long the fades in and out take.
const FADE: Duration = Duration::from_millis(500);

/// `rashell lock [--grace] [--off]`: `--grace` lets a keypress in the first
/// `[lock] grace_seconds` unlock without a password (locks by the idle
/// manager use it), `--off` turns the screens off once locked.
pub fn run(config: &Config, args: &[String]) -> Result<(), String> {
    let grace = if args.iter().any(|a| a == "--grace") { Duration::from_secs(config.lock.grace_seconds) } else { Duration::ZERO };
    let screens_off_now = args.iter().any(|a| a == "--off");
    // everything that can fail happens before locking, a locker that dies
    // after locking leaves the session locked
    let helper = helper().ok_or("no setuid unix_chkpwd helper found, refusing to lock (passwords could not be checked)")?;
    let user = username().ok_or("unknown user")?;
    let host = hostname();
    let font_size = config.lock.font_size.unwrap_or(config.font_size);
    // releases and lock keys too, for the caps lock warning
    let builder = ui::builder(config, "rashell-lock", font_size).set_keyboard_enhancement_flags(
        KeyboardEnhancementFlags::REPORT_EVENT_TYPES | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES,
    );

    unsafe { libc::signal(libc::SIGUSR1, on_sigusr1 as *const () as libc::sighandler_t) };

    let mut lock = SessionLock::lock(builder).map_err(|e| match e {
        raclettui::Error::LockRefused => "the session could not be locked, is another locker running?".to_string(),
        e => format!("cannot lock the session: {e}"),
    })?;
    crate::core::log::info!("locked");
    let events = lock.event_reader();
    // a window per output, each with its own scene
    let mut terminals: Vec<(ui::Term, Option<Box<dyn Scene>>)> = Vec::new();
    let scene_name = match config.lock.scene.as_str() {
        "wallpaper" => crate::wallpaper::selected(config),
        name => name.to_string(),
    };
    let mut signals = Signals::default();
    let params = config.wallpaper.params.get(&scene_name).and_then(toml::Value::as_table).cloned().unwrap_or_default();
    let mut last_frame = Instant::now();
    let layout = Layout::parse(&config.lock.layout);

    // facts for the information line, read on a thread
    let info = std::sync::Arc::new(std::sync::Mutex::new(Info::default()));
    {
        let (info, show) = (info.clone(), config.lock.show.clone());
        let _ = std::thread::Builder::new().name("lock-info".into()).spawn(move || {
            loop {
                let fresh = read_info(&show);
                *info.lock().unwrap_or_else(|e| e.into_inner()) = fresh;
                std::thread::sleep(Duration::from_secs(5));
            }
        });
    }

    let theme = config.theme;
    let icons = crate::widgets::kit::icons::get(config.icons);
    let (tx, rx) = mpsc::channel::<bool>();
    let mut password = Secret::default();
    let mut verifying = false;
    let mut caps = false;
    // refused, until something is typed again
    let mut rejected = false;
    let start = Instant::now();
    let mut failed_at: Option<Instant> = None;
    let mut typed_at: Option<Instant> = None;
    // set once the password was accepted: fade out, then unlock
    let mut unlocking: Option<Instant> = None;
    let mut last_input = Instant::now();
    let mut screens_off = false;
    // `--off`: once, a second after locking, so the lock is up first
    let mut off_pending = screens_off_now;

    // from here on errors are logged, never returned: returning would leave
    // the session locked without a way to unlock
    loop {
        if FORCE_UNLOCK.load(Ordering::SeqCst) {
            crate::core::log::warn!("unlocked by SIGUSR1");
            break;
        }
        if !lock.is_locked() {
            crate::core::log::warn!("the compositor ended the lock");
            break;
        }
        if let Ok(ok) = rx.try_recv() {
            verifying = false;
            if ok {
                unlocking = Some(Instant::now());
            } else {
                rejected = true;
                failed_at = Some(Instant::now());
            }
        }
        // the password was right: unlock once faded out
        if unlocking.is_some_and(|at| at.elapsed() >= FADE) {
            break;
        }

        // a window per output, also for outputs plugged in while locked
        match lock.new_windows() {
            Ok(windows) => {
                for (output, window) in windows {
                    match Terminal::new(window) {
                        // only scenes that are safe on the lock: built-ins and pictures
                        Ok(terminal) => terminals.push((terminal, crate::wallpaper::for_lock(&scene_name))),
                        Err(e) => crate::core::log::error!("lock screen on {:?}: {e}", output.name),
                    }
                }
            }
            Err(e) => crate::core::log::error!("cannot cover new outputs: {e}"),
        }
        terminals.retain(|(t, _)| !t.backend().is_closed());

        // screens off after a while without input (or at once with --off)
        let off_after = config.lock.screens_off_after;
        let now_off = off_pending && start.elapsed() > Duration::from_secs(1);
        let idle_off = off_after > 0 && last_input.elapsed() >= Duration::from_secs(off_after);
        if (now_off || idle_off) && !screens_off {
            off_pending = false;
            screens_off = true;
            if let Err(e) = crate::compositor::get().power_off_monitors() {
                crate::core::log::debug!("screens off: {e}");
            }
        }

        let fade = match unlocking {
            Some(at) => 1.0 - at.elapsed().as_secs_f32() / FADE.as_secs_f32(),
            None => start.elapsed().as_secs_f32() / FADE.as_secs_f32(),
        }
        .clamp(0.0, 1.0);
        let shake = failed_at.map_or(0.0, |at| 1.0 - at.elapsed().as_secs_f32() / 0.5).max(0.0);
        let pulse = typed_at.map_or(0.0, |at| 1.0 - at.elapsed().as_secs_f32() / 0.3).max(0.0);
        let info_now = info.lock().unwrap_or_else(|e| e.into_inner()).clone();
        // only the changed cells are rendered, so drawing every tick is cheap
        let view = View {
            theme: &theme,
            user: &user,
            host: &host,
            padlock: (icons.lock, icons.unlocked),
            typed: password.chars(),
            check: if unlocking.is_some() {
                Check::Accepted
            } else if verifying {
                Check::Verifying
            } else if rejected {
                Check::Rejected
            } else {
                Check::Idle
            },
            caps,
            t: start.elapsed().as_secs_f32(),
            layout,
            fade,
            shake,
            pulse,
            info: &info_now,
        };
        let dt = last_frame.elapsed().as_secs_f32().min(0.5);
        last_frame = Instant::now();
        // the lock knows the time, nothing else of the shell
        signals.hour = crate::wallpaper::signals::hour();
        signals.daylight = crate::wallpaper::signals::daylight(None);
        for (terminal, scene) in &mut terminals {
            let cell = terminal.backend().cell_size();
            if let Err(e) = terminal.draw(|f| {
                let area = f.area();
                let buf = f.buffer_mut();
                match scene {
                    Some(scene) => {
                        buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
                        let cx = Ctx { t: view.t, dt, theme: &theme, cell, signals: &signals, params: &params };
                        crate::wallpaper::render(scene.as_mut(), buf, area, &cx);
                    }
                    None => stars(buf, area, &view),
                }
                draw(buf, area, &view);
            }) {
                crate::core::log::error!("lock screen render failed: {e}");
            }
        }

        // faster while animating
        let tick = if fade < 1.0 || shake > 0.0 || pulse > 0.0 { 33 } else { 100 };
        let mut next = events.poll(Duration::from_millis(tick));
        while let Ok(true) = next {
            let Ok(event) = events.read() else { break };
            next = events.poll(Duration::ZERO);
            last_input = Instant::now();
            screens_off = false;
            let Event::Key(key) = event else { continue };
            caps = key.state.contains(KeyEventState::CAPS_LOCK);
            if verifying || unlocking.is_some() || key.kind == KeyEventKind::Release {
                continue;
            }
            // the grace period after an idle lock: any key unlocks
            if !grace.is_zero() && start.elapsed() < grace {
                crate::core::log::info!("unlocked within the grace period");
                unlocking = Some(Instant::now());
                continue;
            }
            match &key.code {
                KeyCode::Enter if password.chars() > 0 => {
                    verifying = true;
                    let (tx, helper, user, secret) = (tx.clone(), helper.clone(), user.clone(), password.take());
                    std::thread::spawn(move || {
                        let _ = tx.send(authenticate(&helper, &user, secret));
                    });
                }
                KeyCode::Backspace => password.pop(),
                KeyCode::Esc => password.clear(),
                KeyCode::Char('u') if ui::ctrl(&key) => password.clear(),
                KeyCode::Char(c) if !ui::ctrl(&key) => {
                    password.push(*c);
                    typed_at = Some(Instant::now());
                    rejected = false;
                }
                _ => {}
            }
        }
        if let Err(e) = next {
            // the compositor is gone, nothing is locked anymore
            crate::core::log::warn!("lost the compositor: {e}");
            return Ok(());
        }
    }

    drop(terminals);
    lock.unlock().map_err(|e| e.to_string())?;
    crate::core::log::info!("unlocked");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_screen_draws_at_any_size() {
        let theme = Theme::default();
        let preview = std::env::var_os("RASHELL_PREVIEW_DIR").map(PathBuf::from);
        let info = Info { battery: Some((64.0, false)), media: true, notifications: Some(3), layout: Some("English (US)".into()) };
        for layout in [Layout::Center, Layout::Corner, Layout::Split, Layout::Minimal] {
            for (w, h) in [(120, 40), (30, 10), (1, 1), (0, 0)] {
                let area = Rect::new(0, 0, w, h);
                let mut buf = Buffer::empty(area);
                for (fade, shake, pulse) in [(1.0, 0.0, 0.0), (0.3, 0.7, 1.0)] {
                    let view = View { theme: &theme, user: "ishrut", host: "alice", padlock: ("#", "-"), typed: 7, check: Check::Rejected, caps: true, t: 1.0, layout, fade, shake, pulse, info: &info };
                    stars(&mut buf, area, &view);
                    draw(&mut buf, area, &view);
                }
                if let (Some(dir), 120) = (&preview, w) {
                    crate::wallpaper::tests::write_png(&buf, &dir.join(format!("lock-{layout:?}.png")));
                }
            }
        }
        assert_eq!(Layout::parse("split"), Layout::Split);
        assert_eq!(Layout::parse("nonsense"), Layout::Center);
    }

    #[test]
    fn the_check_shows_in_colors_and_the_padlock() {
        let theme = Theme::default();
        let info = Info::default();
        let area = Rect::new(0, 0, 100, 36);
        for layout in [Layout::Center, Layout::Minimal] {
            for (check, color, padlock) in [(Check::Verifying, theme.yellow, "-"), (Check::Accepted, theme.green, "-"), (Check::Rejected, theme.red, "#")] {
                let view = View { theme: &theme, user: "me", host: "box", padlock: ("#", "-"), typed: 3, check, caps: false, t: 0.0, layout, fade: 1.0, shake: 0.0, pulse: 0.0, info: &info };
                let mut buf = Buffer::empty(area);
                draw(&mut buf, area, &view);
                let found = buf.content().iter().any(|c| c.symbol() == padlock && c.fg == color);
                assert!(found, "{layout:?} {check:?}: the padlock in its color");
                let text: String = buf.content().iter().map(|c| c.symbol()).collect();
                assert!(!text.contains("verifying") && !text.contains("wrong password") && !text.contains("locked"), "{layout:?} {check:?}: no words for it");
            }
        }
    }
}
