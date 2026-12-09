#!/usr/bin/env -S rashell widget run
//! Shows the output of a shell command, like waybar's `custom` module.
//!
//! The command runs with `sh -c`. With `interval > 0` it runs every
//! `interval` seconds and its last line is shown. With `interval = 0` it
//! keeps running and every line it prints replaces the previous one (for
//! commands that stream, like `playerctl --follow`). Nothing is shown while
//! the output is empty.
//!
//! Use it several times with different names:
//!
//! ```toml
//! [widgets.uptime]
//! widget = "command"
//! command = "uptime -p"
//! interval = 60
//! on_click = "foot -e htop"
//! ```
//!
//! ```rashell
//! name = "command"
//! api = 1
//! surfaces = ["bar"]
//! [params]
//! command = ""
//! interval = 5        # seconds, 0 to stream
//! on_click = ""       # sh -c command run on click
//! color = "fg"        # a theme color: fg, dim, accent, red, green, yellow, blue, magenta, cyan
//! max_chars = 60
//! ```

use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use rashell_widget::prelude::*;
use rashell_widget::ui::ellipsize;
use rashell_widget::MessageSender;

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    command: String,
    interval: u64,
    on_click: String,
    color: String,
    max_chars: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self { command: String::new(), interval: 5, on_click: String::new(), color: "fg".into(), max_chars: 60 }
    }
}

/// A new line of output, tagged with the generation of the runner.
struct Output(u64, String);

struct CommandWidget {
    params: Params,
    text: String,
    /// Bumped to stop the current runner thread.
    generation: Arc<AtomicU64>,
}

impl CommandWidget {
    fn start(&mut self, sender: MessageSender<Output>) {
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current = self.generation.clone();
        let params = self.params.clone();
        if params.command.trim().is_empty() {
            return;
        }
        std::thread::spawn(move || {
            let alive = || current.load(Ordering::SeqCst) == generation;
            while alive() {
                if params.interval == 0 {
                    stream(&params.command, &sender, generation, &alive);
                    // the command ended, start it again after a pause
                    std::thread::sleep(Duration::from_secs(5));
                } else {
                    let line = run_once(&params.command);
                    if !alive() || !sender.send(Output(generation, line)) {
                        return;
                    }
                    std::thread::sleep(Duration::from_secs(params.interval));
                }
            }
        });
    }

    fn style(&self, theme: &Theme) -> Style {
        let color = match self.params.color.as_str() {
            "dim" => theme.dim,
            "accent" => theme.accent,
            "red" => theme.red,
            "green" => theme.green,
            "yellow" => theme.yellow,
            "blue" => theme.blue,
            "magenta" => theme.magenta,
            "cyan" => theme.cyan,
            _ => theme.fg,
        };
        Style::new().fg(color)
    }

    fn label(&self) -> Option<String> {
        let text = self.text.trim();
        (!text.is_empty()).then(|| format!(" {} ", ellipsize(text, self.params.max_chars)))
    }
}

/// The last non-empty line the command prints.
fn run_once(command: &str) -> String {
    let output = Command::new("sh").args(["-c", command]).stdin(Stdio::null()).stderr(Stdio::null()).output();
    match output {
        Ok(out) => String::from_utf8_lossy(&out.stdout).lines().rev().find(|l| !l.trim().is_empty()).unwrap_or_default().to_string(),
        Err(e) => format!("error: {e}"),
    }
}

/// Sends every line the command prints until it exits or the widget moves on.
fn stream(command: &str, sender: &MessageSender<Output>, generation: u64, alive: &dyn Fn() -> bool) {
    let child = Command::new("sh").args(["-c", command]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = child else { return };
    if let Some(stdout) = child.stdout.take() {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if !alive() || !sender.send(Output(generation, line)) {
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl RashellWidget for CommandWidget {
    type Message = Output;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let params = ctx.params().unwrap_or_default();
        let mut widget = CommandWidget { params, text: String::new(), generation: Arc::new(AtomicU64::new(0)) };
        widget.start(ctx.sender());
        widget
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Output>) -> Redraw {
        match event {
            Event::Message(Output(generation, line)) if generation == self.generation.load(Ordering::SeqCst) => {
                let changed = line != self.text;
                self.text = line;
                changed.into()
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.text.clear();
                self.start(ctx.sender());
                Redraw::Yes
            }
            Event::Click { .. } if !self.params.on_click.trim().is_empty() => {
                ctx.act_or_log(CompositorAction::SpawnShell(self.params.on_click.clone()));
                Redraw::No
            }
            Event::Theme => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        match self.label() {
            Some(label) => ((Span::raw(label).width() as u16).min(surface.max.0), 1),
            None => (0, 0),
        }
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let Some(label) = self.label() else { return };
        let style = self.style(ui.theme());
        let clickable = !self.params.on_click.trim().is_empty();
        ui.segment(buf, 0, 0, &[Span::styled(label, style)], clickable.then_some(0));
    }
}

fn main() {
    rashell_widget::run::<CommandWidget>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        let mut h = Harness::<CommandWidget>::new("{}");
        h.assert_any_size();
        let generation = h.widget().generation.load(Ordering::SeqCst);
        h.event(Event::Message(Output(generation, "a line of output".into())));
        h.assert_any_size();
    }

    #[test]
    fn shows_the_latest_line_of_the_current_run() {
        let mut h = Harness::<CommandWidget>::new(r#"{"max_chars":4}"#);
        assert_eq!(h.render_bar((40, 1)).area.width, 0);
        let generation = h.widget().generation.load(Ordering::SeqCst);
        h.event(Event::Message(Output(generation, "hello".into())));
        assert_eq!(text(&h.render_bar((40, 1))), [" hel… "]);
        // output of an older run is ignored
        h.event(Event::Message(Output(generation + 7, "stale".into())));
        assert_eq!(text(&h.render_bar((40, 1))), [" hel… "]);
    }

    #[test]
    fn runs_commands() {
        assert_eq!(run_once("printf 'a\\nb\\n\\n'"), "b");
        assert_eq!(run_once("exit 3"), "");
    }
}
