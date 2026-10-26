//! Window helpers shared by every component.
//!
//! [`Win`] wraps both raclettui backends behind one ratatui `Backend`, so a
//! component can be written once and rendered on the CPU or the GPU.

use std::time::{Duration, Instant};

use raclettui::events::{ButtonCode, MouseEvent, WindowEvent, WindowEventQueue};
use raclettui::{CpuWindow, TerminalBuffer, WgpuWindow, WindowBuilder};
use ratatui::Terminal;
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Rect, Size};

use crate::config::{Config, Renderer};

pub type Term = Terminal<Win>;

// a single window lives for the whole program, its size does not matter
#[allow(clippy::large_enum_variant)]
pub enum Win {
    Cpu(CpuWindow),
    Wgpu(WgpuWindow),
}

macro_rules! delegate {
    ($self:expr, $w:ident => $e:expr) => {
        match $self {
            Win::Cpu($w) => $e,
            Win::Wgpu($w) => $e,
        }
    };
}

impl Backend for Win {
    type Error = raclettui::Error;

    fn draw<'a, I>(&mut self, content: I) -> Result<(), Self::Error>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        delegate!(self, w => w.draw(content))
    }
    fn hide_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn show_cursor(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
    fn get_cursor_position(&mut self) -> Result<Position, Self::Error> {
        delegate!(self, w => w.get_cursor_position())
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> Result<(), Self::Error> {
        delegate!(self, w => w.set_cursor_position(position))
    }
    fn clear(&mut self) -> Result<(), Self::Error> {
        delegate!(self, w => w.clear())
    }
    fn clear_region(&mut self, clear_type: ClearType) -> Result<(), Self::Error> {
        delegate!(self, w => w.clear_region(clear_type))
    }
    fn size(&self) -> Result<Size, Self::Error> {
        delegate!(self, w => w.size())
    }
    fn window_size(&mut self) -> Result<WindowSize, Self::Error> {
        delegate!(self, w => w.window_size())
    }
    fn flush(&mut self) -> Result<(), Self::Error> {
        delegate!(self, w => w.flush())
    }
}

impl Win {
    /// Size of a cell in pixels, used to map pointer positions to cells.
    pub fn cell_size(&self) -> (f64, f64) {
        match self {
            Win::Cpu(w) => (w.buffer().cell_width as f64, w.buffer().cell_height as f64),
            Win::Wgpu(w) => {
                let (cols, rows) = w.grid_size();
                (w.width() as f64 / cols.max(1) as f64, w.height() as f64 / rows.max(1) as f64)
            }
        }
    }

    pub fn pixel_width(&self) -> u32 {
        delegate!(self, w => w.width())
    }
}

/// Creates a window with the configured renderer, falling back to the CPU
/// renderer when no GPU is usable.
pub fn open(builder: WindowBuilder, renderer: Renderer) -> Result<(Term, WindowEventQueue), raclettui::Error> {
    let window = match renderer {
        Renderer::Wgpu => match builder.clone().init_wgpu() {
            Ok(w) => Win::Wgpu(w),
            Err(e) => {
                eprintln!("rashell: wgpu renderer unavailable ({e}), using the cpu renderer");
                Win::Cpu(builder.init_cpu()?)
            }
        },
        Renderer::Cpu => Win::Cpu(builder.init_cpu()?),
    };
    let events = delegate!(&window, w => w.get_event_queue());
    Ok((Terminal::new(window)?, events))
}

/// A builder preconfigured with the font from the configuration.
pub fn builder(config: &Config, namespace: &str, font_size: f32) -> WindowBuilder {
    let builder = WindowBuilder::new().set_namespace(namespace).set_font_size(font_size);
    match &config.font {
        Some(path) => builder.set_font_path(path),
        None => builder,
    }
}

/// Cell size in pixels for a font, to size windows before creating them.
pub fn cell_metrics(builder: &WindowBuilder) -> (u32, u32) {
    match builder.get_font() {
        Ok(font) => {
            let buffer = TerminalBuffer::new(1, 1, font, builder.font_size);
            (buffer.cell_width, buffer.cell_height)
        }
        Err(_) => ((builder.font_size * 0.6).ceil() as u32, (builder.font_size * 1.2).ceil() as u32),
    }
}

/// A pointer click, in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Middle,
}

/// High level input events with pointer positions converted to cells.
#[derive(Debug, Clone)]
pub enum Input {
    Key(raclettui::events::KeyEvent),
    Click(Click, Position),
    /// Scroll by one step at a position, positive scrolls down.
    Scroll(i32, Position),
    Hover(Option<Position>),
    Closed,
}

/// Tracks the pointer to turn raw window events into [`Input`]s.
#[derive(Default)]
pub struct Pointer {
    pub pos: Option<Position>,
    /// When the pointer left the window, if it is outside.
    pub left_at: Option<Instant>,
    pub entered: bool,
    scroll_acc: f64,
}

impl Pointer {
    pub fn translate(&mut self, events: Vec<WindowEvent>, cell: (f64, f64)) -> Vec<Input> {
        let to_cell = |x: f64, y: f64| Position::new((x / cell.0).max(0.0) as u16, (y / cell.1).max(0.0) as u16);
        let mut out = Vec::new();
        for event in events {
            match event {
                WindowEvent::Keyboard(key) => out.push(Input::Key(key)),
                WindowEvent::Closed => out.push(Input::Closed),
                WindowEvent::Resize { .. } => {}
                WindowEvent::Pointer(mouse) => match mouse {
                    MouseEvent::Enter { x, y } | MouseEvent::Motion { x, y } => {
                        let pos = to_cell(x, y);
                        self.entered = true;
                        self.left_at = None;
                        if self.pos != Some(pos) {
                            self.pos = Some(pos);
                            out.push(Input::Hover(Some(pos)));
                        }
                    }
                    MouseEvent::Leave => {
                        self.pos = None;
                        self.left_at = Some(Instant::now());
                        out.push(Input::Hover(None));
                    }
                    MouseEvent::Button { code, value: 1 } => {
                        let Some(pos) = self.pos else { continue };
                        let click = match code {
                            ButtonCode::Left => Click::Left,
                            ButtonCode::Right => Click::Right,
                            ButtonCode::Middle => Click::Middle,
                            ButtonCode::Unknown => continue,
                        };
                        out.push(Input::Click(click, pos));
                    }
                    MouseEvent::Button { .. } => {}
                    MouseEvent::Axis { code, value } => {
                        if code != raclettui::events::AxisCode::VerticalScroll {
                            continue;
                        }
                        let Some(pos) = self.pos else { continue };
                        // wheels send ~15px per notch, touchpads many small values
                        self.scroll_acc += value;
                        let steps = (self.scroll_acc / 10.0).trunc();
                        if steps != 0.0 {
                            self.scroll_acc -= steps * 10.0;
                            out.push(Input::Scroll(steps as i32, pos));
                        }
                    }
                },
            }
        }
        out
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

/// Sleeps for the rest of a frame of `period`, started at `start`.
pub fn pace(start: Instant, period: Duration) {
    if let Some(rest) = period.checked_sub(start.elapsed()) {
        std::thread::sleep(rest);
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
        Err(e) => eprintln!("rashell: failed to run {program}: {e}"),
    }
}

/// Runs a command and returns its stdout, `None` if it failed to run.
pub fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Word wraps `text` to lines of at most `width` characters.
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut line = String::new();
        for word in paragraph.split_whitespace() {
            let mut word = word.to_string();
            // words longer than a line are split
            while word.chars().count() > width {
                if !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                let head: String = word.chars().take(width).collect();
                word = word.chars().skip(width).collect();
                lines.push(head);
            }
            let len = line.chars().count();
            if len > 0 && len + 1 + word.chars().count() > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            line.push_str(&word);
        }
        lines.push(line);
    }
    while lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    lines
}
