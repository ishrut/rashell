//! Lock screen using the `ext-session-lock-v1` protocol.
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
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use raclettui::colors::RaclettuiColor;
use raclettui::events::{KeyCode, KeyEvent, WindowEvent};
use raclettui::TerminalBuffer;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph, Widget};
use wayland_client::protocol::{wl_buffer, wl_compositor, wl_keyboard, wl_output, wl_registry, wl_seat, wl_shm, wl_shm_pool, wl_surface};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::ext::session_lock::v1::client::{
    ext_session_lock_manager_v1::ExtSessionLockManagerV1,
    ext_session_lock_surface_v1::{self, ExtSessionLockSurfaceV1},
    ext_session_lock_v1::{self, ExtSessionLockV1},
};
use xkbcommon::xkb;

use crate::config::{Config, Theme};
use crate::ui;

static FORCE_UNLOCK: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigusr1(_: libc::c_int) {
    FORCE_UNLOCK.store(true, Ordering::SeqCst);
}

/// Finds the setuid password helper.
fn helper() -> Option<PathBuf> {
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

struct Shm {
    file: std::fs::File,
    pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
}

impl Drop for Shm {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

struct LockSurface {
    /// Registry name of the output.
    output: u32,
    surface: wl_surface::WlSurface,
    lock_surface: ExtSessionLockSurfaceV1,
    size: (u32, u32),
    shm: Option<Shm>,
    pixels: Option<TerminalBuffer>,
    previous: Option<Buffer>,
    /// Since when the compositor reads the buffer, it must not be written to.
    busy: Option<Instant>,
}

impl Drop for LockSurface {
    fn drop(&mut self) {
        self.lock_surface.destroy();
        self.surface.destroy();
    }
}

struct State {
    compositor: Option<wl_compositor::WlCompositor>,
    shm: Option<wl_shm::WlShm>,
    seat: Option<wl_seat::WlSeat>,
    manager: Option<ExtSessionLockManagerV1>,
    /// `(registry name, output)`
    outputs: Vec<(u32, wl_output::WlOutput)>,
    lock: Option<ExtSessionLockV1>,
    surfaces: Vec<LockSurface>,
    locked: bool,
    finished: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    xkb: Option<xkb::State>,
    keys: Vec<KeyEvent>,
}

impl State {
    fn add_surface(&mut self, name: u32, output: &wl_output::WlOutput, qh: &QueueHandle<Self>) {
        let (Some(compositor), Some(lock)) = (&self.compositor, &self.lock) else { return };
        let surface = compositor.create_surface(qh, ());
        let lock_surface = lock.get_lock_surface(&surface, output, qh, name);
        self.surfaces.push(LockSurface { output: name, surface, lock_surface, size: (0, 0), shm: None, pixels: None, previous: None, busy: None });
    }

    fn caps_lock(&self) -> bool {
        self.xkb.as_ref().is_some_and(|s| s.mod_name_is_active(xkb::MOD_NAME_CAPS, xkb::STATE_MODS_LOCKED))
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
    let builder = ui::builder(config, "rashell-lock", font_size);
    builder.get_font().map_err(|e| format!("cannot load the font: {e}"))?;

    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State {
        compositor: None,
        shm: None,
        seat: None,
        manager: None,
        outputs: Vec::new(),
        lock: None,
        surfaces: Vec::new(),
        locked: false,
        finished: false,
        keyboard: None,
        xkb: None,
        keys: Vec::new(),
    };
    queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
    let manager = state.manager.clone().ok_or("the compositor does not support ext-session-lock-v1")?;
    if state.compositor.is_none() || state.shm.is_none() {
        return Err("missing wl_compositor or wl_shm".into());
    }

    unsafe { libc::signal(libc::SIGUSR1, on_sigusr1 as *const () as libc::sighandler_t) };

    state.lock = Some(manager.lock(&qh, ()));
    let outputs = state.outputs.clone();
    for (name, output) in &outputs {
        state.add_surface(*name, output, &qh);
    }
    while !state.locked && !state.finished {
        queue.blocking_dispatch(&mut state).map_err(|e| e.to_string())?;
    }
    if state.finished {
        return Err("the session could not be locked, is another locker running?".into());
    }

    let theme = config.theme;
    let (tx, rx) = mpsc::channel::<bool>();
    let mut password = Secret::default();
    let mut verifying = false;
    let mut failures = 0;
    let mut message: Option<(String, Color)> = None;
    let start = Instant::now();

    loop {
        if FORCE_UNLOCK.load(Ordering::SeqCst) {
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

        for key in std::mem::take(&mut state.keys) {
            if verifying || !(key.is_press() || key.is_repeat()) {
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
                KeyCode::Char('u') if key.ctrl => password.clear(),
                KeyCode::Char(c) if !key.ctrl => {
                    password.push(*c);
                    if message.as_ref().is_some_and(|m| m.1 == theme.red) {
                        message = None;
                    }
                }
                _ => {}
            }
        }

        // only the changed cells are repainted, so drawing every tick is cheap
        let t = start.elapsed().as_secs_f32();
        let view = View {
            theme: &theme,
            user: &user,
            host: &host,
            typed: password.chars(),
            message: message.as_ref().map(|(m, c)| (m.as_str(), *c)),
            caps: state.caps_lock(),
            t,
        };
        for surface in &mut state.surfaces {
            if let Err(e) = render(surface, &view, &builder, state.shm.as_ref(), &qh) {
                eprintln!("rashell: lock screen render failed: {e}");
            }
        }

        // wait for wayland events for up to 100ms
        conn.flush().map_err(|e| e.to_string()).ok();
        if let Some(guard) = queue.prepare_read() {
            let mut fds = [libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 }];
            if unsafe { libc::poll(fds.as_mut_ptr(), 1, 100) } > 0 {
                let _ = guard.read();
            }
        }
        if queue.dispatch_pending(&mut state).is_err() {
            // the compositor is gone, nothing is locked anymore
            return Ok(());
        }
    }

    if let Some(lock) = state.lock.take() {
        state.surfaces.clear();
        lock.unlock_and_destroy();
        let _ = queue.roundtrip(&mut state);
    }
    Ok(())
}

/// Draws the lock screen of one output, only repainting the changed cells.
fn render(
    surface: &mut LockSurface,
    view: &View,
    builder: &raclettui::WindowBuilder,
    shm: Option<&wl_shm::WlShm>,
    qh: &QueueHandle<State>,
) -> Result<(), String> {
    let (w, h) = surface.size;
    // a compositor may keep the buffer until a new one is attached
    let busy = surface.busy.is_some_and(|since| since.elapsed() < Duration::from_millis(500));
    if w == 0 || h == 0 || busy {
        return Ok(());
    }
    if surface.pixels.as_ref().is_none_or(|p| p.window_size() != (w, h)) {
        let font = builder.get_font().map_err(|e| e.to_string())?;
        surface.pixels = Some(TerminalBuffer::new(w, h, font, builder.font_size));
        surface.previous = None;
        let shm = shm.ok_or("no wl_shm")?;
        let size = (w * h * 4) as i32;
        let file = tempfile::tempfile().map_err(|e| e.to_string())?;
        file.set_len(size as u64).map_err(|e| e.to_string())?;
        let pool = shm.create_pool(file.as_fd(), size, qh, ());
        let buffer = pool.create_buffer(0, w as i32, h as i32, (w * 4) as i32, wl_shm::Format::Argb8888, qh, surface.output);
        surface.shm = Some(Shm { file, pool, buffer });
    }
    let pixels = surface.pixels.as_mut().ok_or("no pixel buffer")?;
    let (cols, rows) = pixels.grid_dims();
    let area = Rect::new(0, 0, cols as u16, rows as u16);
    let mut buf = Buffer::empty(area);
    draw(&mut buf, area, view);

    let changed: Vec<(u16, u16)> = match &surface.previous {
        Some(prev) if prev.area == area => prev.diff(&buf).into_iter().map(|(x, y, _)| (x, y)).collect(),
        _ => area.positions().map(|p| (p.x, p.y)).collect(),
    };
    if changed.is_empty() && surface.previous.is_some() {
        return Ok(());
    }
    let to_color = |c: Color, fallback: Color| match c {
        Color::Reset => to_color_rgb(fallback),
        c => to_color_rgb(c),
    };
    for (x, y) in changed {
        let cell = &buf[(x, y)];
        let (mut fg, mut bg) = (to_color(cell.fg, view.theme.fg), to_color(cell.bg, view.theme.bg));
        if cell.modifier.contains(Modifier::REVERSED) {
            std::mem::swap(&mut fg, &mut bg);
        }
        pixels.set_bg_at_cell(x as u32, y as u32, &bg);
        let ch = cell.symbol().chars().next().unwrap_or(' ');
        pixels.set_char_at_cell(ch, x as u32, y as u32, &fg);
    }
    // the pixels right of and below the grid
    if surface.previous.is_none() {
        fill_margins(pixels, to_color_rgb(view.theme.bg), cols, rows);
    }
    surface.previous = Some(buf);

    let shm = surface.shm.as_ref().ok_or("no shm buffer")?;
    shm.file.write_all_at(&pixels.inner, 0).map_err(|e| e.to_string())?;
    surface.surface.attach(Some(&shm.buffer), 0, 0);
    surface.surface.damage_buffer(0, 0, w as i32, h as i32);
    surface.surface.commit();
    surface.busy = Some(Instant::now());
    Ok(())
}

fn to_color_rgb(c: Color) -> RaclettuiColor {
    match c {
        Color::Rgb(r, g, b) => RaclettuiColor::from_rgb(r, g, b),
        c => RaclettuiColor::from(c),
    }
}

fn fill_margins(pixels: &mut TerminalBuffer, color: RaclettuiColor, cols: u32, rows: u32) {
    let (w, h) = pixels.window_size();
    let (r, g, b, a) = color.to_rgba();
    let (grid_w, grid_h) = (cols * pixels.cell_width, rows * pixels.cell_height);
    for y in 0..h {
        for x in 0..w {
            if x >= grid_w || y >= grid_h {
                let i = ((y * w + x) * 4) as usize;
                pixels.inner[i..i + 4].copy_from_slice(&[b, g, r, a]);
            }
        }
    }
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

fn draw(buf: &mut Buffer, area: Rect, v: &View) {
    let theme = v.theme;
    buf.set_style(area, Style::new().bg(theme.bg).fg(theme.fg));

    // a few slowly twinkling stars
    let mut seed = 7u64;
    for _ in 0..(area.width as u32 * area.height as u32 / 60) {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        let (x, y) = ((seed % area.width as u64) as u16, ((seed >> 16) % area.height as u64) as u16);
        let b = (((seed >> 32) % 100) as f32 / 100.0 * 6.0 + v.t * 0.8).sin() * 0.5 + 0.5;
        buf[(x, y)].set_char(if b > 0.8 { '+' } else { '.' }).set_fg(crate::wallpaper::mix(theme.bg, theme.dim, b));
    }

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
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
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

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(state: &mut Self, registry: &wl_registry::WlRegistry, event: wl_registry::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        match event {
            wl_registry::Event::Global { name, interface, version } => match interface.as_str() {
                "wl_compositor" => state.compositor = Some(registry.bind(name, version.min(4), qh, ())),
                "wl_shm" => state.shm = Some(registry.bind(name, 1, qh, ())),
                "wl_seat" if state.seat.is_none() => state.seat = Some(registry.bind(name, version.min(7), qh, ())),
                "ext_session_lock_manager_v1" => state.manager = Some(registry.bind(name, 1, qh, ())),
                "wl_output" => {
                    let output: wl_output::WlOutput = registry.bind(name, version.min(4), qh, ());
                    // outputs plugged in while locked get a lock surface too
                    if state.lock.is_some() {
                        state.add_surface(name, &output, qh);
                    }
                    state.outputs.push((name, output));
                }
                _ => {}
            },
            wl_registry::Event::GlobalRemove { name } => {
                state.surfaces.retain(|s| s.output != name);
                state.outputs.retain(|(n, _)| *n != name);
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockV1, ()> for State {
    fn event(state: &mut Self, _: &ExtSessionLockV1, event: ext_session_lock_v1::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            ext_session_lock_v1::Event::Locked => state.locked = true,
            ext_session_lock_v1::Event::Finished => state.finished = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtSessionLockSurfaceV1, u32> for State {
    fn event(state: &mut Self, lock_surface: &ExtSessionLockSurfaceV1, event: ext_session_lock_surface_v1::Event, output: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let ext_session_lock_surface_v1::Event::Configure { serial, width, height } = event {
            lock_surface.ack_configure(serial);
            if let Some(surface) = state.surfaces.iter_mut().find(|s| s.output == *output) {
                surface.size = (width, height);
            }
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, u32> for State {
    fn event(state: &mut Self, _: &wl_buffer::WlBuffer, event: wl_buffer::Event, output: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event
            && let Some(surface) = state.surfaces.iter_mut().find(|s| s.output == *output) {
                surface.busy = None;
            }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for State {
    fn event(state: &mut Self, seat: &wl_seat::WlSeat, event: wl_seat::Event, _: &(), _: &Connection, qh: &QueueHandle<Self>) {
        if let wl_seat::Event::Capabilities { capabilities: WEnum::Value(caps) } = event
            && caps.contains(wl_seat::Capability::Keyboard) && state.keyboard.is_none() {
                state.keyboard = Some(seat.get_keyboard(qh, ()));
            }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for State {
    fn event(state: &mut Self, _: &wl_keyboard::WlKeyboard, event: wl_keyboard::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_keyboard::Event::Keymap { fd, size, .. } => {
                let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
                let keymap = unsafe {
                    xkb::Keymap::new_from_fd(&context, fd, size as usize, xkb::KEYMAP_FORMAT_TEXT_V1, xkb::KEYMAP_COMPILE_NO_FLAGS)
                };
                if let Ok(Some(keymap)) = keymap {
                    state.xkb = Some(xkb::State::new(&keymap));
                }
            }
            wl_keyboard::Event::Key { key, state: WEnum::Value(key_state), .. } => {
                if let Some(xkb) = &state.xkb
                    && let WindowEvent::Keyboard(event) = WindowEvent::new_keyboard_event(xkb, key, key_state as u32) {
                        state.keys.push(event);
                    }
            }
            wl_keyboard::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                if let Some(xkb) = &mut state.xkb {
                    xkb.update_mask(mods_depressed, mods_latched, mods_locked, 0, 0, group);
                }
            }
            _ => {}
        }
    }
}

delegate_noop!(State: ignore wl_compositor::WlCompositor);
delegate_noop!(State: ignore wl_surface::WlSurface);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_output::WlOutput);
delegate_noop!(State: ignore ExtSessionLockManagerV1);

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
            draw(&mut buf, area, &view);
            if let (Some(dir), 120) = (&preview, w) {
                crate::wallpaper::tests::write_ppm(&buf, &dir.join("lock.ppm"));
            }
        }
    }
}
