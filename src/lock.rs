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

/// A secret string, wiped from memory when changed or dropped.
#[derive(Default)]
struct Secret(Vec<u8>);

impl Secret {
    fn push(&mut self, c: char) {
        let mut buf = [0; 4];
        self.0.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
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
    fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.0)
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

/// What the lock screen shows.
struct View<'a> {
    theme: &'a Theme,
    user: &'a str,
    host: &'a str,
    typed: usize,
    message: Option<(&'a str, Color)>,
    caps: bool,
    t: f32,
}

pub fn run(config: &Config) -> Result<(), String> {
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

    let theme = config.theme;
    let (tx, rx) = mpsc::channel::<bool>();
    let mut password = Secret::default();
    let mut verifying = false;
    let mut failures = 0;
    let mut caps = false;
    let mut message: Option<(String, Color)> = None;
    let start = Instant::now();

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
                break;
            }
            failures += 1;
            message = Some((format!("wrong password ({failures})"), theme.red));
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

        // only the changed cells are rendered, so drawing every tick is cheap
        let view = View {
            theme: &theme,
            user: &user,
            host: &host,
            typed: password.chars(),
            message: message.as_ref().map(|(m, c)| (m.as_str(), *c)),
            caps,
            t: start.elapsed().as_secs_f32(),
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

        let mut next = events.poll(Duration::from_millis(100));
        while let Ok(true) = next {
            let Ok(event) = events.read() else { break };
            next = events.poll(Duration::ZERO);
            let Event::Key(key) = event else { continue };
            caps = key.state.contains(KeyEventState::CAPS_LOCK);
            if verifying || key.kind == KeyEventKind::Release {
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

/// The clock, the date and the password box, over the background.
fn draw(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;

    let now = chrono::Local::now();
    let time = now.format("%H:%M").to_string();
    let scale: u16 = if area.width >= 80 && area.height >= 30 { 2 } else { 1 };
    let glyph_w = 3 * 2 * scale;
    let clock_w = time.len() as u16 * (glyph_w + 2 * scale) - 2 * scale;
    let clock_h = 5 * scale;
    let box_h = 7;
    let total = clock_h + 2 + 1 + 2 + box_h;
    let mut y = area.y + area.height.saturating_sub(total) / 2;
    let mut x = area.x + area.width.saturating_sub(clock_w) / 2;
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
    y += clock_h + 2;
    let date = now.format("%A, %d %B %Y").to_string();
    let date_rect = Rect::new(area.x + area.width.saturating_sub(date.len() as u16 + 4) / 2, y, date.len() as u16 + 4, 1).intersection(area);
    Clear.render(date_rect, buf);
    buf.set_style(date_rect, Style::new().bg(theme.bg));
    Paragraph::new(date).centered().style(Style::new().fg(theme.fg)).render(Rect::new(area.x, y, area.width, 1), buf);
    y += 3;

    let box_w = 44.min(area.width);
    let rect = Rect::new(area.x + area.width.saturating_sub(box_w) / 2, y, box_w, box_h).intersection(area);
    let block = theme
        .block()
        .border_style(Style::new().fg(theme.accent))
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
        (None, true) => Span::styled("caps lock is on", Style::new().fg(theme.yellow)),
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
    let hint = Rect::new(area.x, rect.bottom() + 1, area.width, 1).intersection(area);
    Paragraph::new("enter unlock · esc clear").centered().style(Style::new().fg(theme.dim)).render(hint, buf);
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
    fn lock_screen_draws_at_any_size() {
        let theme = Theme::default();
        let preview = std::env::var_os("RASHELL_PREVIEW_DIR").map(PathBuf::from);
        for (w, h) in [(120, 40), (30, 10), (1, 1)] {
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            let view = View { theme: &theme, user: "ishrut", host: "alice", typed: 7, message: None, caps: true, t: 1.0 };
            stars(&mut buf, area, &view);
            draw(&mut buf, area, &view);
            if let (Some(dir), 120) = (&preview, w) {
                crate::wallpaper::tests::write_png(&buf, &dir.join("lock.png"));
            }
        }
    }
}
