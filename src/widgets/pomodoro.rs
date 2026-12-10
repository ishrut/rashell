//! A pomodoro timer: click to start or pause, right click to reset,
//! scroll to change the time left by a minute. A notification marks the
//! end of each work or break period.

use std::time::Duration;

use crate::widgets::kit::api::NotificationAction;
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "pomodoro",
    surfaces: &["bar", "desktop"],
    launcher: None,
    params: r#"
work = 25          # minutes
short_break = 5
long_break = 15
rounds = 4         # work periods before a long break
"#,
};

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    work: u64,
    short_break: u64,
    long_break: u64,
    rounds: u32,
}

impl Default for Params {
    fn default() -> Self {
        Self { work: 25, short_break: 5, long_break: 15, rounds: 4 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Work,
    Break,
}

pub struct Pomodoro {
    params: Params,
    phase: Phase,
    /// Seconds left in the phase.
    left: u64,
    running: bool,
    /// Work periods done.
    done: u32,
}

impl Pomodoro {
    fn reset(&mut self) {
        self.phase = Phase::Work;
        self.left = self.params.work * 60;
        self.running = false;
        self.done = 0;
    }

    /// One second passed.
    fn tick(&mut self, ctx: &mut Ctx<Self>) {
        if !self.running {
            return;
        }
        self.left = self.left.saturating_sub(1);
        if self.left > 0 {
            return;
        }
        let (summary, body) = match self.phase {
            Phase::Work => {
                self.done += 1;
                let long = self.params.rounds > 0 && self.done.is_multiple_of(self.params.rounds);
                self.phase = Phase::Break;
                self.left = if long { self.params.long_break } else { self.params.short_break } * 60;
                ("Time for a break", if long { "a long one" } else { "a short one" })
            }
            Phase::Break => {
                self.phase = Phase::Work;
                self.left = self.params.work * 60;
                ("Back to work", "")
            }
        };
        ctx.act_or_log(NotificationAction::Toast { summary: summary.into(), body: body.into() });
    }

    fn spans(&self, theme: &Theme) -> Vec<Span<'static>> {
        let color = match (self.running, self.phase) {
            (false, _) => theme.dim,
            (true, Phase::Work) => theme.red,
            (true, Phase::Break) => theme.green,
        };
        vec![Span::styled(format!(" {} {:02}:{:02} ", theme.icons().timer, self.left / 60, self.left % 60), Style::new().fg(color))]
    }
}

impl RashellWidget for Pomodoro {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.every(Duration::from_secs(1));
        let mut widget = Pomodoro { params: ctx.params().unwrap_or_default(), phase: Phase::Work, left: 0, running: false, done: 0 };
        widget.reset();
        widget
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Timer(_) => {
                self.tick(ctx);
                self.running.into()
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.reset();
                Redraw::Yes
            }
            Event::Click { button: Button::Right, .. } => {
                self.reset();
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                self.running = !self.running;
                Redraw::Yes
            }
            Event::Scroll { steps, .. } => {
                self.left = (self.left as i64 - i64::from(steps) * 60).max(60) as u64;
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_desktop() { surface.max } else { surface.extent(&self.spans(ctx.theme())) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &self.spans(ctx.theme()), Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::testing::{Harness, text};

    #[test]
    fn counts_down_and_switches() {
        let mut h = Harness::<Pomodoro>::new(r#"{"work":1,"short_break":2,"rounds":2}"#);
        h.assert_any_size().assert_desktop_any_size();
        assert_eq!(text(&h.render_bar((20, 1)))[0].trim_end(), " ◷ 01:00");
        h.event(Event::Activate { output: None });
        for _ in 0..60 {
            h.event(Event::Timer(crate::widgets::kit::TimerId(1)));
        }
        assert_eq!(h.widget().phase, Phase::Break);
        assert_eq!(h.widget().left, 120);
    }
}
