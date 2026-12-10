//! Window helpers shared by every component.
//!
//! Windows are raclettui [`WgpuWindow`]s driven by a ratatui [`Terminal`].
//! [`Pointer`] turns raclettui's crossterm style events into the higher
//! level [`Input`]s the components handle.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use raclettui::event::{Event, EventReader, KeyEvent, KeyModifiers, MouseButton, MouseEventKind};
use raclettui::{WgpuWindow, WindowBuilder};
use ratatui::Terminal;
use ratatui::layout::{Position, Rect};

use crate::core::config::Config;

pub type Term = Terminal<WgpuWindow>;

/// Creates a window and returns its terminal and event reader.
pub fn open(builder: WindowBuilder) -> Result<(Term, EventReader), raclettui::Error> {
    let window = builder.build()?;
    let events = window.event_reader();
    Ok((Terminal::new(window)?, events))
}

/// A builder preconfigured with the font from the configuration, on
/// `output` when given (otherwise the compositor picks one).
pub fn builder(config: &Config, namespace: &str, font_size: f32) -> WindowBuilder {
    let builder = WindowBuilder::new().set_namespace(namespace).set_font_size(font_size);
    match &config.font {
        Some(path) => builder.set_font_path(path),
        None => builder,
    }
}

/// Cell size in logical pixels for a font, to size windows before creating
/// them. Loading a font scans the system fonts, so results are cached.
pub fn cell_metrics(builder: &WindowBuilder) -> (u32, u32) {
    type Font = (Option<std::path::PathBuf>, u32);
    static CACHE: Mutex<Option<HashMap<Font, (u32, u32)>>> = Mutex::new(None);
    let key = (builder.font_path.clone(), builder.font_size.to_bits());
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache.get_or_insert_with(HashMap::new);
    *cache.entry(key).or_insert_with(|| match builder.cell_size() {
        Ok(size) => size,
        Err(e) => {
            crate::core::log::warn!("cannot load the font ({e}), guessing the cell size");
            ((builder.font_size * 0.6).ceil() as u32, (builder.font_size * 1.2).ceil() as u32)
        }
    })
}

/// Whether control is held, for shortcuts like Ctrl+U.
pub fn ctrl(key: &KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
}

/// A pointer click, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Middle,
}

/// High level input events with pointer positions in cells.
#[derive(Debug, Clone)]
pub enum Input {
    Key(KeyEvent),
    Click(Click, Position),
    /// Scroll by one step at a position, positive scrolls down.
    Scroll(i32, Position),
    Hover(Option<Position>),
    /// The number of cells changed.
    Resize,
    Closed,
}

/// Tracks the pointer to turn window events into [`Input`]s.
#[derive(Default)]
pub struct Pointer {
    pub pos: Option<Position>,
    /// When the pointer left the window, if it is outside.
    pub left_at: Option<Instant>,
    pub entered: bool,
}

impl Pointer {
    /// Waits up to `timeout` for events, then returns all the pending ones.
    ///
    /// This is also the frame pacing of the components: they draw (raclettui
    /// only renders when cells changed), then wait here until either input
    /// arrives or it is time to update again.
    pub fn wait(&mut self, events: &EventReader, timeout: Duration) -> Result<Vec<Input>, String> {
        let mut out = Vec::new();
        let mut ready = events.poll(timeout).map_err(|e| e.to_string())?;
        while ready {
            let event = events.read().map_err(|e| e.to_string())?;
            self.translate(event, &mut out);
            ready = events.poll(Duration::ZERO).map_err(|e| e.to_string())?;
        }
        // crossterm style events have no "pointer left", ask for it
        if self.pos.is_some() && events.pointer_cell().is_none() {
            self.pos = None;
            self.left_at = Some(Instant::now());
            out.push(Input::Hover(None));
        }
        Ok(out)
    }

    fn translate(&mut self, event: Event, out: &mut Vec<Input>) {
        match event {
            Event::Key(key) => out.push(Input::Key(key)),
            Event::Closed => out.push(Input::Closed),
            Event::Resize(..) => out.push(Input::Resize),
            Event::Mouse(mouse) => {
                let pos = Position::new(mouse.column, mouse.row);
                if self.pos != Some(pos) {
                    self.entered = true;
                    self.left_at = None;
                    self.pos = Some(pos);
                    out.push(Input::Hover(Some(pos)));
                }
                match mouse.kind {
                    MouseEventKind::Down(button) => out.push(Input::Click(
                        match button {
                            MouseButton::Left => Click::Left,
                            MouseButton::Right => Click::Right,
                            MouseButton::Middle => Click::Middle,
                        },
                        pos,
                    )),
                    MouseEventKind::ScrollDown => out.push(Input::Scroll(1, pos)),
                    MouseEventKind::ScrollUp => out.push(Input::Scroll(-1, pos)),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Whether the pointer has been outside of the window for longer than `delay`.
    pub fn away_for(&self, delay: Duration) -> bool {
        self.entered && self.left_at.is_some_and(|t| t.elapsed() >= delay)
    }
}

/// Clickable areas recorded while drawing, matched against pointer positions.
pub struct Hitboxes<A> {
    boxes: Vec<(Rect, A)>,
}

impl<A: Clone> Hitboxes<A> {
    pub fn new() -> Self {
        Self { boxes: Vec::new() }
    }
    pub fn clear(&mut self) {
        self.boxes.clear();
    }
    pub fn push(&mut self, area: Rect, action: A) {
        self.boxes.push((area, action));
    }
    pub fn at(&self, pos: Position) -> Option<(Rect, A)> {
        self.boxes.iter().rev().find(|(r, _)| r.contains(pos)).cloned()
    }
}

/// Truncates `text` to `width` characters, ending it with an ellipsis.
pub fn ellipsize(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let mut out: String = text.chars().take(width.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// The colors of a [`chip`]: text, fill, and whether the text is bold.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChipStyle {
    pub fg: ratatui::style::Color,
    pub bg: ratatui::style::Color,
    pub bold: bool,
}

/// Draws a button as a chip at `(x, y)`: the label on a filled background,
/// with rounded ends when `rounded` (Nerd Font powerline glyphs), padded
/// with a space otherwise. It takes as many cells as `[label]` would.
/// Returns where it is, clipped to `buf`.
pub fn chip(buf: &mut ratatui::buffer::Buffer, x: u16, y: u16, label: &str, style: ChipStyle, rounded: bool) -> Rect {
    use ratatui::style::{Modifier, Style};
    let width = label.chars().count() as u16 + 2;
    let rect = Rect::new(x, y, width, 1).intersection(buf.area);
    if rect.is_empty() {
        return rect;
    }
    let mut fill = Style::new().fg(style.fg).bg(style.bg);
    if style.bold {
        fill = fill.add_modifier(Modifier::BOLD);
    }
    let (left, right) = if rounded { ("\u{e0b6}", "\u{e0b4}") } else { (" ", " ") };
    // the ends take the fill as their color when rounded
    let end = if rounded { Style::new().fg(style.bg) } else { fill };
    buf.set_stringn(rect.x, y, left, 1, end);
    if rect.width > 1 {
        buf.set_stringn(rect.x + 1, y, label, (rect.width - 1) as usize, fill);
    }
    if rect.width == width {
        buf.set_stringn(rect.right() - 1, y, right, 1, end);
    }
    rect
}

/// Spawns a detached command, its output is discarded.
pub fn spawn_detached(program: &str, args: &[&str]) {
    use std::os::unix::process::CommandExt;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    // a new session so the child outlives rashell
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    match cmd.spawn() {
        // reap the child in the background to avoid zombies
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => crate::core::log::warn!("failed to run {program}: {e}"),
    }
}


/// Keeps `selected` visible in a list of `visible` rows, returns the first row.
pub fn scroll_offset(offset: &mut usize, selected: usize, visible: usize) -> usize {
    if selected < *offset {
        *offset = selected;
    } else if visible > 0 && selected >= *offset + visible {
        *offset = selected + 1 - visible;
    }
    *offset
}

/// Runs a command and returns its stdout, `None` if it failed to run.
pub fn output_of(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Whether a program is on `PATH`.
pub fn on_path(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}
