#!/usr/bin/env -S rashell widget run
//! Dark or light: click to ask applications for the other (GNOME's
//! `color-scheme`, which GTK, Qt and browsers follow through the portal).
//!
//! ```rashell
//! name = "dark-mode"
//! api = 1
//! surfaces = ["bar"]
//! ```

use rashell_widget::api::{Shell, ShellAction};
use rashell_widget::prelude::*;

struct DarkMode;

impl DarkMode {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        let icons = theme.icons();
        let dark = ctx.state::<Shell>().is_some_and(|s| s.dark);
        vec![Span::styled(format!(" {} ", if dark { icons.moon } else { icons.sun }), Style::new().fg(if dark { theme.blue } else { theme.yellow }))]
    }
}

impl RashellWidget for DarkMode {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Shell>();
        DarkMode
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Click { .. } | Event::Activate { .. } => {
                let dark = ctx.state::<Shell>().is_some_and(|s| s.dark);
                ctx.act_or_log(ShellAction::ColorScheme { dark: !dark });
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
    rashell_widget::run::<DarkMode>();
}

#[cfg(test)]
mod tests {
    #[test]
    fn draws_at_any_size() {
        rashell_widget::testing::Harness::<super::DarkMode>::new("{}").assert_any_size();
    }
}
