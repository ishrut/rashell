//! Caffeine: click to keep the session awake (no blanking, no locking)
//! until clicked again; right click for 30 minutes, then 1 and 2 hours.
//! It stays on across restarts.

use std::time::Duration;

use crate::widgets::sdk::api::{Shell, ShellAction};
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "caffeine",
    surfaces: &["bar"],
    launcher: None,
    params: r#"

"#,
};

pub struct Caffeine;

/// Timed caffeine steps, in minutes.
const STEPS: [u32; 3] = [30, 60, 120];

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `25m`, `1h05`.
fn left(secs: i64) -> String {
    let minutes = (secs.max(0) + 59) / 60;
    if minutes >= 60 { format!("{}h{:02}", minutes / 60, minutes % 60) } else { format!("{minutes}m") }
}

impl Caffeine {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        let shell = ctx.state::<Shell>();
        let on = shell.is_some_and(|s| s.caffeine);
        let style = Style::new().fg(if on { theme.yellow } else { theme.dim });
        match shell.and_then(|s| s.caffeine_until).filter(|_| on) {
            Some(until) => vec![Span::styled(format!(" {} {} ", theme.icons().coffee, left(until - now())), style)],
            None => vec![Span::styled(format!(" {} ", theme.icons().coffee), style)],
        }
    }

    /// The next step of right clicks: 30m, 1h, 2h, off.
    fn next_step(shell: Option<&Shell>) -> Option<u32> {
        let left = shell.filter(|s| s.caffeine).and_then(|s| s.caffeine_until).map(|t| (t - now()) / 60);
        match left {
            None => Some(STEPS[0]),
            Some(minutes) => STEPS.iter().copied().find(|step| i64::from(*step) > minutes + 1),
        }
    }
}

impl RashellWidget for Caffeine {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Shell>();
        // the time left counts down
        ctx.every(Duration::from_secs(30));
        Caffeine
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme | Event::Timer(_) => Redraw::Yes,
            Event::Click { button: Button::Right, .. } => {
                match Self::next_step(ctx.state::<Shell>()) {
                    Some(minutes) => ctx.act_or_log(ShellAction::CaffeineFor(minutes)),
                    None => ctx.act_or_log(ShellAction::Caffeine(false)),
                }
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let on = ctx.state::<Shell>().is_some_and(|s| s.caffeine);
                ctx.act_or_log(ShellAction::Caffeine(!on));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&Self::spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &Self::spans(ctx), Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_any_size() {
        crate::widgets::sdk::testing::Harness::<Caffeine>::new("{}").assert_any_size();
        let timed = Shell { caffeine: true, caffeine_until: Some(now() + 3900), ..Default::default() };
        crate::widgets::sdk::testing::Harness::<Caffeine>::new("{}").state(crate::widgets::sdk::api::StateUpdate::Shell(timed)).assert_any_size();
    }

    #[test]
    fn steps() {
        assert_eq!(left(3900), "1h05");
        assert_eq!(left(60), "1m");
        assert_eq!(Caffeine::next_step(None), Some(30));
        let at = |minutes: i64| Shell { caffeine: true, caffeine_until: Some(now() + minutes * 60), ..Default::default() };
        assert_eq!(Caffeine::next_step(Some(&at(29))), Some(60));
        assert_eq!(Caffeine::next_step(Some(&at(59))), Some(120));
        assert_eq!(Caffeine::next_step(Some(&at(119))), None);
        // on until turned off: the first step
        assert_eq!(Caffeine::next_step(Some(&Shell { caffeine: true, ..Default::default() })), Some(30));
    }
}
