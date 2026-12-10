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

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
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

use crate::config::{Config, Theme};
use crate::wallpaper::{Ctx, Scene, Signals};
use crate::ui;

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
        crate::log::debug!("already locked");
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
                Ok(status) if !status.success() => crate::log::error!("the lock screen failed ({status})"),
                Err(e) => crate::log::error!("the lock screen: {e}"),
                Ok(_) => {}
            });
        }
        Err(e) => crate::log::error!("cannot start the lock screen ({}): {e}", exe.display()),
    }
}

/// Checks what locking needs before asking for it, so a caller hears why
/// it would fail.
pub fn preflight() -> Result<(), String> {
    helper().map(drop).ok_or_else(|| "no setuid unix_chkpwd helper found, refusing to lock (passwords could not be checked)".to_string())
}

/// Finds the setuid password helper.
pub(crate) fn helper() -> Option<PathBuf> {
    ["/run/wrappers/bin/unix_chkpwd", "/usr/bin/unix_chkpwd", "/usr/sbin/unix_chkpwd", "/sbin/unix_chkpwd", "/bin/unix_chkpwd"]
        .iter()
        .map(PathBuf::from)
        .find(|p| std::fs::metadata(p).is_ok_and(|m| m.permissions().mode() & 0o4000 != 0))
}

fn username() -> Option<String> {
    unsafe {
        let pw = libc::getpwuid(libc::getuid());
        if pw.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr((*pw).pw_name).to_str().ok().map(str::to_string)
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname").map(|h| h.trim().to_string()).unwrap_or_default()
}

/// Checks `password` with `unix_chkpwd`. The password is wiped afterwards.
/// It must have room for one more byte (see [`Secret::take`]), so adding the
/// NUL doesn't move it and leave a copy behind.
fn authenticate(helper: &PathBuf, user: &str, mut password: Vec<u8>) -> bool {
    let child = Command::new(helper)
        .args([user, "nonull"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let ok = match child {
        Ok(mut child) => {
            if let Some(mut stdin) = child.stdin.take() {
                debug_assert!(password.len() < password.capacity());
                password.push(0);
                let _ = stdin.write_all(&password);
            }
            child.wait().is_ok_and(|s| s.success())
        }
        Err(_) => false,
    };
    password.iter_mut().for_each(|b| *b = 0);
    if !ok {
        // slow down guessing
        std::thread::sleep(Duration::from_secs(1));
    }
    ok
}

/// The most bytes a password may have. Buffers are allocated with this
/// capacity and never grow, so no copy is left behind by a reallocation.
const SECRET_CAPACITY: usize = 512;

/// A secret string, wiped from memory when changed or dropped.
struct Secret(Vec<u8>);

impl Default for Secret {
    fn default() -> Self {
        Self(Vec::with_capacity(SECRET_CAPACITY))
    }
}

impl Secret {
    /// Adds a character; ignored once full (a byte stays free for the
    /// terminating NUL `authenticate` adds).
    fn push(&mut self, c: char) {
        let mut buf = [0; 4];
        let bytes = c.encode_utf8(&mut buf).as_bytes();
        if self.0.len() + bytes.len() < SECRET_CAPACITY {
            self.0.extend_from_slice(bytes);
        }
        buf.fill(0);
    }
    fn pop(&mut self) {
        // remove one utf-8 character
        while let Some(b) = self.0.pop() {
            if b & 0xC0 != 0x80 {
                break;
            }
        }
    }
    fn clear(&mut self) {
        self.0.iter_mut().for_each(|b| *b = 0);
        self.0.clear();
    }
    /// The secret, with room for a NUL; this one is left empty.
    fn take(&mut self) -> Vec<u8> {
        std::mem::replace(&mut self.0, Vec::with_capacity(SECRET_CAPACITY))
    }
    fn chars(&self) -> usize {
        String::from_utf8_lossy(&self.0).chars().count()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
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

/// How the lock is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layout {
    /// Clock, date and password box in the middle.
    Center,
    /// The same at the bottom left.
    Corner,
    /// The clock on the left half, the box on the right.
    Split,
    /// A small clock in a corner and a password line.
    Minimal,
}

impl Layout {
    fn parse(name: &str) -> Self {
        match name {
            "corner" => Layout::Corner,
            "split" => Layout::Split,
            "minimal" => Layout::Minimal,
            _ => Layout::Center,
        }
    }
}

/// What the lock screen shows.
struct View<'a> {
    theme: &'a Theme,
    user: &'a str,
    host: &'a str,
    typed: usize,
    message: Option<(&'a str, Color)>,
    caps: bool,
    t: f32,
    layout: Layout,
    /// How visible everything is: 0 black, 1 fully shown (fading in and out).
    fade: f32,
    /// Shaking after a wrong password, from 1 down to 0.
    shake: f32,
    /// A glow after each keystroke, from 1 down to 0.
    pulse: f32,
    info: &'a Info,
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
    crate::log::info!("locked");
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
    let (tx, rx) = mpsc::channel::<bool>();
    let mut password = Secret::default();
    let mut verifying = false;
    let mut failures = 0;
    let mut caps = false;
    let mut message: Option<(String, Color)> = None;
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
            crate::log::warn!("unlocked by SIGUSR1");
            break;
        }
        if !lock.is_locked() {
            crate::log::warn!("the compositor ended the lock");
            break;
        }
        if let Ok(ok) = rx.try_recv() {
            verifying = false;
            if ok {
                unlocking = Some(Instant::now());
            } else {
                failures += 1;
                failed_at = Some(Instant::now());
                message = Some((format!("wrong password ({failures})"), theme.red));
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
                        Err(e) => crate::log::error!("lock screen on {:?}: {e}", output.name),
                    }
                }
            }
            Err(e) => crate::log::error!("cannot cover new outputs: {e}"),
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
                crate::log::debug!("screens off: {e}");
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
            typed: password.chars(),
            message: message.as_ref().map(|(m, c)| (m.as_str(), *c)),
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
                crate::log::error!("lock screen render failed: {e}");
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
                crate::log::info!("unlocked within the grace period");
                unlocking = Some(Instant::now());
                continue;
            }
            match &key.code {
                KeyCode::Enter if password.chars() > 0 => {
                    verifying = true;
                    message = Some(("verifying…".into(), theme.yellow));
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
                    if message.as_ref().is_some_and(|m| m.1 == theme.red) {
                        message = None;
                    }
                }
                _ => {}
            }
        }
        if let Err(e) = next {
            // the compositor is gone, nothing is locked anymore
            crate::log::warn!("lost the compositor: {e}");
            return Ok(());
        }
    }

    drop(terminals);
    lock.unlock().map_err(|e| e.to_string())?;
    crate::log::info!("unlocked");
    Ok(())
}

/// 3x5 pixel digits for the clock.
const DIGITS: [[&str; 5]; 11] = [
    ["###", "#.#", "#.#", "#.#", "###"],
    ["..#", "..#", "..#", "..#", "..#"],
    ["###", "..#", "###", "#..", "###"],
    ["###", "..#", "###", "..#", "###"],
    ["#.#", "#.#", "###", "..#", "..#"],
    ["###", "#..", "###", "..#", "###"],
    ["###", "#..", "###", "#.#", "###"],
    ["###", "..#", "..#", "..#", "..#"],
    ["###", "#.#", "###", "#.#", "###"],
    ["###", "#.#", "###", "..#", "###"],
    ["...", ".#.", "...", ".#.", "..."],
];

/// The lock's own background: a few slowly twinkling stars.
fn stars(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));
    if area.is_empty() {
        return;
    }
    let mut seed = 7u64;
    for _ in 0..(area.width as u32 * area.height as u32 / 60) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let (x, y) = ((seed % area.width as u64) as u16, ((seed >> 16) % area.height as u64) as u16);
        let b = (((seed >> 32) % 100) as f32 / 100.0 * 6.0 + v.t * 0.8).sin() * 0.5 + 0.5;
        buf[(x, y)].set_char(if b > 0.8 { '+' } else { '.' }).set_fg(crate::wallpaper::mix(theme.bg, theme.dim, b));
    }
}

/// Width and height in cells of the clock at `scale`.
fn clock_size(time: &str, scale: u16) -> (u16, u16) {
    let glyph_w = 3 * 2 * scale;
    (time.len() as u16 * (glyph_w + 2 * scale) - 2 * scale, 5 * scale)
}

/// The largest clock scale (1 or 2) that fits `width` and `height`.
fn fitting_scale(time: &str, width: u16, height: u16) -> u16 {
    let (w2, h2) = clock_size(time, 2);
    if w2 + 4 <= width && h2 + 16 <= height { 2 } else { 1 }
}

/// Draws the big clock with its top left at `(x, y)`.
fn draw_clock(buf: &mut Buffer, area: Rect, time: &str, mut x: u16, y: u16, scale: u16, theme: &Theme) {
    let glyph_w = 3 * 2 * scale;
    for c in time.chars() {
        let index = c.to_digit(10).map(|d| d as usize).unwrap_or(10);
        for (py, row) in DIGITS[index].iter().enumerate() {
            for (px, pixel) in row.chars().enumerate() {
                if pixel != '#' {
                    continue;
                }
                let color = crate::wallpaper::mix(theme.accent, theme.magenta, py as f32 / 5.0);
                for dy in 0..scale {
                    for dx in 0..2 * scale {
                        let (cx, cy) = (x + px as u16 * 2 * scale + dx, y + py as u16 * scale + dy);
                        if area.contains((cx, cy).into()) {
                            buf[(cx, cy)].set_char('█').set_fg(color);
                        }
                    }
                }
            }
        }
        x += glyph_w + 2 * scale;
    }
}

/// The information line: battery, media, notifications, layout.
fn info_line(v: &View) -> String {
    let i = v.info;
    let mut parts = Vec::new();
    if let Some((percent, charging)) = i.battery {
        parts.push(format!("{}{percent:.0}%", if charging { "⚡ " } else { "▮ " }));
    }
    if i.media {
        parts.push("♫ playing".to_string());
    }
    if let Some(n) = i.notifications.filter(|n| *n > 0) {
        parts.push(format!("✉ {n}"));
    }
    if let Some(layout) = &i.layout {
        parts.push(format!("⌨ {layout}"));
    }
    parts.join("   ")
}

/// A line of text over a cleared strip, centered on `x` (or from it).
fn label(buf: &mut Buffer, area: Rect, text: &str, (x, y): (u16, u16), centered: bool, style: Style, theme: &Theme) {
    if text.is_empty() || y >= area.bottom() || y < area.y {
        return;
    }
    let w = (text.chars().count() as u16 + 4).min(area.width);
    let left = if centered { x.saturating_sub(w / 2).max(area.x) } else { x };
    let rect = Rect::new(left, y, w, 1).intersection(area);
    Clear.render(rect, buf);
    buf.set_style(rect, Style::new().bg(theme.bg));
    buf.set_stringn(rect.x + 2.min(rect.width), y, ui::ellipsize(text, rect.width.saturating_sub(4) as usize), rect.width.saturating_sub(2) as usize, style);
}

/// The password box at `rect`.
fn password_box(buf: &mut Buffer, rect: Rect, v: &View) {
    let theme = v.theme;
    // a keystroke brightens the border, a failure turns it red
    let border = if v.shake > 0.0 { theme.red } else { crate::wallpaper::mix(theme.accent, Color::Rgb(255, 255, 255), v.pulse * 0.6) };
    let block = theme
        .block()
        .border_style(Style::new().fg(border))
        .title(Span::styled(format!(" locked · {}@{} ", v.user, v.host), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)))
        .style(Style::new().bg(theme.surface));
    let inner = block.inner(rect);
    Clear.render(rect, buf);
    block.render(rect, buf);

    let max_dots = inner.width.saturating_sub(14) as usize;
    let dots: String = "•".repeat(v.typed.min(max_dots));
    let cursor = if ((v.t * 2.0) as u64).is_multiple_of(2) { "▏" } else { " " };
    let message = match (v.message, v.caps) {
        (Some((m, c)), _) => Span::styled(m.to_string(), Style::new().fg(c)),
        (None, true) => Span::styled("caps lock is on", Style::new().fg(theme.yellow).add_modifier(Modifier::BOLD)),
        (None, false) => Span::styled("type your password", Style::new().fg(theme.dim)),
    };
    let lines = vec![
        Line::default(),
        Line::from(vec![
            Span::styled(" password: ", Style::new().fg(theme.dim)),
            Span::styled(dots, Style::new().fg(theme.fg)),
            Span::styled(cursor, Style::new().fg(theme.accent)),
        ]),
        Line::default(),
        Line::from(vec![Span::raw(" "), message]),
    ];
    Paragraph::new(lines).style(Style::new().bg(theme.surface)).render(inner, buf);
}

/// The clock, the date, the password box and the information line over
/// the background, arranged by the layout, then faded.
fn draw(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;
    if area.is_empty() {
        return;
    }
    let now = chrono::Local::now();
    let time = now.format("%H:%M").to_string();
    let date = now.format("%A, %d %B %Y").to_string();
    let info = info_line(v);
    // a wrong password shakes the box sideways
    let shake = ((v.shake * 40.0).sin() * v.shake * 3.0).round() as i32;
    let box_w = 44.min(area.width);
    let box_h = 7.min(area.height);
    let moved = |x: u16| (i32::from(x) + shake).clamp(i32::from(area.x), i32::from(area.right().saturating_sub(box_w))) as u16;
    let text = Style::new().fg(theme.fg);
    let dim = Style::new().fg(theme.dim);
    match v.layout {
        Layout::Center | Layout::Corner => {
            let scale = if v.layout == Layout::Center { fitting_scale(&time, area.width, area.height) } else { 1 };
            let (clock_w, clock_h) = clock_size(&time, scale);
            let total = clock_h + 2 + 1 + 2 + box_h + 2;
            let (x_of, mut y) = if v.layout == Layout::Center {
                (Box::new(|w: u16| area.x + area.width.saturating_sub(w) / 2) as Box<dyn Fn(u16) -> u16>, area.y + area.height.saturating_sub(total) / 2)
            } else {
                (Box::new(|_: u16| area.x + 3) as Box<dyn Fn(u16) -> u16>, area.y + area.height.saturating_sub(total + 2))
            };
            draw_clock(buf, area, &time, x_of(clock_w), y, scale, theme);
            y += clock_h + 2;
            let centered = v.layout == Layout::Center;
            let anchor = if centered { area.x + area.width / 2 } else { x_of(0) };
            label(buf, area, &date, (anchor, y), centered, text, theme);
            y += 3;
            let rect = Rect::new(moved(x_of(box_w)), y, box_w, box_h).intersection(area);
            password_box(buf, rect, v);
            y += box_h + 1;
            label(buf, area, &info, (anchor, y), centered, dim, theme);
        }
        Layout::Split => {
            let half = area.width / 2;
            let left = Rect::new(area.x, area.y, half, area.height);
            let scale = fitting_scale(&time, half, area.height);
            let (clock_w, clock_h) = clock_size(&time, scale);
            let y = area.y + area.height.saturating_sub(clock_h + 3) / 2;
            draw_clock(buf, left, &time, left.x + half.saturating_sub(clock_w) / 2, y, scale, theme);
            label(buf, left, &date, (left.x + half / 2, y + clock_h + 2), true, text, theme);
            let right_x = area.x + half + (area.width - half).saturating_sub(box_w) / 2;
            let by = area.y + area.height.saturating_sub(box_h + 2) / 2;
            password_box(buf, Rect::new(moved(right_x), by, box_w, box_h).intersection(area), v);
            label(buf, area, &info, (area.x + half + (area.width - half) / 2, by + box_h + 1), true, dim, theme);
        }
        Layout::Minimal => {
            label(buf, area, &format!("{time}  ·  {date}"), (area.x + 1, area.y + 1), false, text, theme);
            let dots: String = "•".repeat(v.typed.min(area.width.saturating_sub(16) as usize));
            let prompt = match (v.message, v.caps) {
                (Some((m, _)), _) => m.to_string(),
                (None, true) => "caps lock is on".into(),
                (None, false) => format!("{}@{} › {dots}▏", v.user, v.host),
            };
            let color = match (v.message, v.caps, v.shake > 0.0) {
                (_, _, true) => theme.red,
                (Some((_, c)), _, _) => c,
                (None, true, _) => theme.yellow,
                _ => crate::wallpaper::mix(theme.accent, Color::Rgb(255, 255, 255), v.pulse * 0.6),
            };
            let y = area.bottom().saturating_sub(3);
            label(buf, area, &prompt, ((i32::from(area.x + area.width / 2) + shake).max(0) as u16, y), true, Style::new().fg(color), theme);
            label(buf, area, &info, (area.x + area.width / 2, y + 1), true, dim, theme);
        }
    }
    // the corner layout has its text at the bottom already
    let hint = if matches!(v.layout, Layout::Minimal | Layout::Corner) { "" } else { "enter unlock · esc clear" };
    label(buf, area, hint, (area.x + area.width / 2, area.bottom().saturating_sub(2)), true, dim, theme);

    // fading in on lock and out on unlock
    if v.fade < 1.0 {
        let black = Color::Rgb(0, 0, 0);
        for cell in buf.content.iter_mut() {
            cell.fg = crate::wallpaper::mix(cell.fg, black, 1.0 - v.fade);
            cell.bg = crate::wallpaper::mix(cell.bg, black, 1.0 - v.fade);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_pops_whole_characters() {
        let mut s = Secret::default();
        s.push('a');
        s.push('é');
        assert_eq!(s.chars(), 2);
        s.pop();
        assert_eq!(s.0, b"a");
    }

    #[test]
    fn secret_never_reallocates() {
        let mut s = Secret::default();
        let start = s.0.as_ptr();
        for _ in 0..SECRET_CAPACITY * 2 {
            s.push('é');
        }
        // full, with a byte left for the NUL, in the same allocation
        assert!(s.0.len() < SECRET_CAPACITY);
        assert_eq!(s.0.as_ptr(), start);
        let mut taken = s.take();
        let before = taken.as_ptr();
        taken.push(0);
        assert_eq!(taken.as_ptr(), before);
        assert_eq!(s.0.capacity(), SECRET_CAPACITY);
    }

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
                    let view = View { theme: &theme, user: "ishrut", host: "alice", typed: 7, message: None, caps: true, t: 1.0, layout, fade, shake, pulse, info: &info };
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
}
