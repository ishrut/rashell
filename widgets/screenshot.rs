#!/usr/bin/env -S rashell widget run
//! Screenshots with the compositor: click to choose an area, right click
//! for the whole screen, middle click for the focused window.
//!
//! ```rashell
//! name = "screenshot"
//! api = 1
//! surfaces = ["bar"]
//! ```

use rashell_widget::api::ShellAction;
use rashell_widget::prelude::*;

struct Screenshot;

impl Screenshot {
    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        vec![Span::styled(format!(" {} ", ctx.theme().icons().screen), ctx.theme().text())]
    }
}

impl RashellWidget for Screenshot {
    type Message = ();

    fn new(_ctx: &mut Ctx<Self>) -> Self {
        Screenshot
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let kind = match event {
            Event::Click { button: Button::Right, .. } => "screen",
            Event::Click { button: Button::Middle, .. } => "window",
            Event::Click { .. } | Event::Activate { .. } => "area",
            Event::Theme => return Redraw::Yes,
            _ => return Redraw::No,
        };
        ctx.act_or_log(ShellAction::Screenshot(kind.into()));
        Redraw::No
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&Self::spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &Self::spans(ctx), Some(0));
    }
}

fn main() {
    rashell_widget::run::<Screenshot>();
}

#[cfg(test)]
mod tests {
    #[test]
    fn draws_at_any_size() {
        rashell_widget::testing::Harness::<super::Screenshot>::new("{}").assert_any_size();
    }
}
