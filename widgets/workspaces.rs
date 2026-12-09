#!/usr/bin/env -S rashell widget run
//! The workspaces of the bar's monitor. Click one to focus it, scroll to
//! move between them.
//!
//! ```rashell
//! name = "workspaces"
//! api = 1
//! surfaces = ["bar"]
//! ```

use rashell_widget::api::Compositor;
use rashell_widget::prelude::*;

struct Workspaces;

impl Workspaces {
    /// One segment per workspace: `(id, label, style)`.
    fn segments(ctx: &Ctx<Self>, surface: &SurfaceInfo, theme: &Theme) -> Vec<(u64, String, Style)> {
        let Some(state) = ctx.state::<Compositor>() else { return Vec::new() };
        state
            .output_workspaces(surface.output())
            .into_iter()
            .map(|ws| {
                let label = ws.name.clone().unwrap_or_else(|| ws.idx.to_string());
                let style = if ws.is_focused || ws.is_active {
                    theme.highlight()
                } else if ws.is_urgent {
                    Style::new().fg(theme.bg).bg(theme.red)
                } else if state.occupied(ws.id) {
                    theme.text()
                } else {
                    theme.dimmed()
                };
                (ws.id, format!(" {label} "), style)
            })
            .collect()
    }
}

impl RashellWidget for Workspaces {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Workspaces
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Click { hit: Some(id), .. } => {
                ctx.act_or_log(CompositorAction::FocusWorkspace(id));
                Redraw::No
            }
            Event::Scroll { steps, .. } => {
                ctx.act_or_log(CompositorAction::CycleWorkspace { down: steps > 0 });
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        let width: usize = Self::segments(ctx, surface, ctx.theme()).iter().map(|(_, label, _)| Span::raw(label.as_str()).width()).sum();
        let width = (width.min(u16::MAX as usize) as u16).min(surface.max.0);
        (width, if width == 0 { 0 } else { 1 })
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let mut x = 0;
        for (id, label, style) in Self::segments(ctx, surface, &theme) {
            x += ui.segment(buf, x, 0, &[Span::styled(label, style)], Some(id));
        }
    }
}

fn main() {
    rashell_widget::run::<Workspaces>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::{StateUpdate, Workspace};
    use rashell_widget::testing::{Harness, text};

    fn state() -> StateUpdate {
        let ws = |id, idx, output: &str, active| Workspace {
            id,
            idx,
            name: None,
            output: Some(output.into()),
            is_active: active,
            is_focused: active && output == "DP-1",
            is_urgent: false,
        };
        StateUpdate::Compositor(Compositor {
            name: "niri".into(),
            workspaces: vec![ws(10, 2, "DP-1", false), ws(11, 1, "DP-1", true), ws(20, 1, "HDMI-A-1", true)],
            windows: vec![],
        })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Workspaces>::new("{}").assert_any_size();
        Harness::<Workspaces>::new("{}").state(state()).assert_any_size();
    }

    #[test]
    fn shows_the_bar_output_only() {
        let mut h = Harness::<Workspaces>::new("{}");
        h.state(state());
        let bar = h.open(SurfaceKind::Bar { output: Some("DP-1".into()) }, (40, 1));
        assert_eq!(text(&h.render(bar)), [" 1  2 "]);
        let other = h.open(SurfaceKind::Bar { output: Some("HDMI-A-1".into()) }, (40, 1));
        assert_eq!(text(&h.render(other)), [" 1 "]);
        let none = h.open(SurfaceKind::Bar { output: Some("gone".into()) }, (40, 1));
        assert_eq!(h.render(none).area.width, 0);
    }
}
