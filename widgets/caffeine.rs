#!/usr/bin/env -S rashell widget run
//! Caffeine: click to keep the session awake (no blanking, no locking)
//! until clicked again.
//!
//! ```rashell
//! name = "caffeine"
//! api = 1
//! surfaces = ["bar"]
//! ```

use rashell_widget::api::{Shell, ShellAction};
use rashell_widget::prelude::*;

struct Caffeine;

impl Caffeine {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        let on = ctx.state::<Shell>().is_some_and(|s| s.caffeine);
        vec![Span::styled(format!(" {} ", theme.icons().coffee), Style::new().fg(if on { theme.yellow } else { theme.dim }))]
    }
}

impl RashellWidget for Caffeine {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Shell>();
        Caffeine
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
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

fn main() {
    rashell_widget::run::<Caffeine>();
}

#[cfg(test)]
mod tests {
    #[test]
    fn draws_at_any_size() {
        rashell_widget::testing::Harness::<super::Caffeine>::new("{}").assert_any_size();
    }
}
