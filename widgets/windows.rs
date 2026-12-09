#!/usr/bin/env -S rashell widget run
//! The windows of the workspace shown on the bar's monitor: the focused one
//! with its title, the others by application. Click one to focus it.
//! In the launcher, `@` searches the windows of every workspace.
//!
//! ```rashell
//! name = "windows"
//! api = 1
//! surfaces = ["bar"]
//! [launcher]
//! prefix = "@"
//! [params]
//! title_width = 40   # cells of the focused window's title
//! ```

use rashell_widget::api::Compositor;
use rashell_widget::desktop::icon_for_app_id;
use rashell_widget::launcher::{Item, Query, fuzzy};
use rashell_widget::prelude::*;
use rashell_widget::ui::ellipsize;

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_title_width")]
    title_width: usize,
}

fn default_title_width() -> usize {
    40
}

struct Windows {
    title_width: usize,
    /// The launcher's query, answered again when the windows change.
    query: Option<Query>,
}

impl Windows {
    fn search(ctx: &Ctx<Self>, text: &str) -> Vec<Item> {
        let Some(state) = ctx.state::<Compositor>() else { return Vec::new() };
        state
            .windows
            .iter()
            .filter_map(|w| {
                let title = w.title.clone().unwrap_or_default();
                let app = w.app_id.clone().unwrap_or_default();
                let score = fuzzy(text, &title).map(|s| s * 2).max(fuzzy(text, &app))?;
                let workspace = w.workspace_id.and_then(|id| state.workspaces.iter().find(|ws| ws.id == id));
                let place = workspace.map(|ws| format!(" · workspace {}", ws.name.clone().unwrap_or_else(|| ws.idx.to_string()))).unwrap_or_default();
                // the focused window last: one usually wants another
                let score = score - if w.is_focused { 1000 } else { 0 };
                Some(Item::new(w.id.to_string(), if title.is_empty() { app.clone() } else { title }).subtitle(format!("{app}{place}")).icon(icon_for_app_id(&app)).score(score))
            })
            .collect()
    }

    fn segments(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo, theme: &Theme) -> Vec<(u64, Vec<Span<'static>>)> {
        let Some(state) = ctx.state::<Compositor>() else { return Vec::new() };
        state
            .workspace_windows(surface.output())
            .into_iter()
            .map(|w| {
                let app = w.app_id.clone().unwrap_or_default();
                let app = app.rsplit('.').next().unwrap_or(&app).to_lowercase();
                let spans = if w.is_focused {
                    let title = w.title.clone().unwrap_or_default();
                    vec![
                        Span::styled(format!(" {app}"), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)),
                        Span::styled(format!(" {} ", ellipsize(&title, self.title_width)), theme.text()),
                    ]
                } else {
                    let color = if w.is_urgent { theme.red } else { theme.dim };
                    vec![Span::styled(format!(" {} ", ellipsize(&app, 14)), Style::new().fg(color))]
                };
                (w.id, spans)
            })
            .collect()
    }

    fn read_params(ctx: &Ctx<Self>) -> usize {
        ctx.params::<Params>().map(|p| p.title_width).unwrap_or_else(|_| default_title_width())
    }
}

impl RashellWidget for Windows {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Windows { title_width: Self::read_params(ctx), query: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                if let Some(query) = &self.query {
                    let items = Self::search(ctx, &query.text);
                    ctx.results(query.id, items);
                }
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Params => {
                self.title_width = Self::read_params(ctx);
                Redraw::Yes
            }
            Event::Click { hit: Some(id), .. } => {
                ctx.act_or_log(CompositorAction::FocusWindow(id));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent_sum(self.segments(ctx, surface, ctx.theme()).iter().map(|(_, s)| surface.extent(s)))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let mut x = 0;
        for (id, spans) in self.segments(ctx, surface, &theme) {
            x += ui.segment(buf, x, 0, &spans, Some(id));
        }
    }

    fn query(&mut self, ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        self.query = Some(query.clone());
        Self::search(ctx, &query.text)
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        if let Ok(id) = item.parse() {
            ctx.act_or_log(CompositorAction::FocusWindow(id));
        }
        self.query = None;
    }
}

fn main() {
    rashell_widget::run::<Windows>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::{StateUpdate, Window, Workspace};
    use rashell_widget::testing::{Harness, text};

    fn state() -> StateUpdate {
        let window = |id, app: &str, focused| Window {
            id,
            title: Some("a very long window title".into()),
            app_id: Some(app.into()),
            workspace_id: Some(1),
            is_focused: focused,
            is_urgent: false,
            order: (id as usize, 0),
        };
        StateUpdate::Compositor(Compositor {
            name: "niri".into(),
            workspaces: vec![Workspace { id: 1, idx: 1, name: None, output: Some("DP-1".into()), is_active: true, is_focused: true, is_urgent: false }],
            windows: vec![window(1, "org.gnome.Nautilus", false), window(2, "foot", true)],
        })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Windows>::new("{}").state(state()).assert_any_size();
    }

    #[test]
    fn focused_window_shows_its_title() {
        let mut h = Harness::<Windows>::new(r#"{"title_width":6}"#);
        h.state(state());
        assert_eq!(text(&h.render_bar((80, 1))), [" nautilus  foot a ver… "]);
    }
}
