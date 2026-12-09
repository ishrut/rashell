#!/usr/bin/env -S rashell widget run
//! A recording indicator: a red `REC` while an application captures the
//! screen (screen sharing, OBS, wf-recorder through the portal). Hidden
//! otherwise.
//!
//! ```rashell
//! name = "recorder"
//! api = 1
//! surfaces = ["bar"]
//! ```

use rashell_widget::api::Audio;
use rashell_widget::prelude::*;

struct Recorder;

impl Recorder {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(audio) = ctx.state::<Audio>().filter(|a| !a.screen_users.is_empty()) else { return Vec::new() };
        let theme = ctx.theme();
        let who = audio.screen_users.join(", ");
        vec![Span::styled(format!(" {} REC ", theme.icons().record), Style::new().fg(theme.red).add_modifier(Modifier::BOLD)), Span::styled(format!("{who} "), theme.dimmed())]
    }
}

impl RashellWidget for Recorder {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Audio>();
        Recorder
    }

    fn update(&mut self, _ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        matches!(event, Event::State(_) | Event::Theme).into()
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&Self::spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &Self::spans(ctx), None);
    }
}

fn main() {
    rashell_widget::run::<Recorder>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::StateUpdate;
    use rashell_widget::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        Harness::<Recorder>::new("{}").assert_any_size();
        let mut h = Harness::<Recorder>::new("{}");
        h.state(StateUpdate::Audio(Audio { available: true, screen_users: vec!["obs".into()], ..Default::default() })).assert_any_size();
        assert!(h.render_bar((30, 1)).area.width > 0);
    }
}
