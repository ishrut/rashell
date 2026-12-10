//! The windows of the workspace shown on the bar's monitor: each by its
//! application's icon (or name), the focused one with its title too.
//! Click one to focus it.
//! In the launcher, `@` searches the windows of every workspace.

use crate::widgets::kit::api::Compositor;
use crate::widgets::kit::desktop::icon_for_app_id;
use crate::widgets::kit::launcher::{Item, Query, fuzzy};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::ellipsize;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "windows",
    surfaces: &["bar"],
    launcher: Some(LauncherMeta { prefix: Some("@"), global: None }),
    params: r#"
title_width = 40   # cells of the focused window's title, at most
icons = true        # application icons instead of names (horizontal bars)
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    title_width: usize,
    /// Application icons instead of application names.
    icons: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { title_width: 40, icons: true }
    }
}

pub struct Windows {
    params: Params,
    /// The launcher's query, answered again when the windows change.
    query: Option<Query>,
}

/// A window on the bar: its id, its app id, where its icon goes (cells
/// from the segment's start) and the text.
struct Segment {
    id: u64,
    app: String,
    icon_at: Option<u16>,
    spans: Vec<Span<'static>>,
}

/// Cells an icon takes.
const ICON: &str = "  ";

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

    /// Icons are drawn on horizontal bars; vertical and peeking ones show words.
    fn icons(&self, surface: &SurfaceInfo) -> bool {
        self.params.icons && !surface.is_vertical() && !surface.is_peek()
    }

    fn segments(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo, theme: &Theme) -> Vec<Segment> {
        let Some(state) = ctx.state::<Compositor>() else { return Vec::new() };
        let icons = self.icons(surface);
        let windows = state.workspace_windows(surface.output());
        let short = |w: &crate::widgets::kit::api::Window| {
            let app = w.app_id.clone().unwrap_or_default();
            app.rsplit('.').next().unwrap_or(&app).to_lowercase()
        };
        let other = |w: &crate::widgets::kit::api::Window| -> Vec<Span<'static>> {
            let color = if w.is_urgent { theme.red } else { theme.dim };
            if icons { vec![Span::raw(" "), Span::raw(ICON)] } else { vec![Span::styled(format!(" {} ", ellipsize(&short(w), 14)), Style::new().fg(color))] }
        };
        // the title gets the room the other windows leave, up to title_width
        let others: u16 = windows.iter().filter(|w| !w.is_focused).map(|w| ui_width(&other(w))).sum();
        let head = if icons { 4 } else { 0 };
        let room = usize::from(surface.max.0.saturating_sub(others).saturating_sub(head + 2));
        windows
            .into_iter()
            .map(|w| {
                let app = w.app_id.clone().unwrap_or_default();
                let spans = if w.is_focused {
                    let title = ellipsize(&w.title.clone().unwrap_or_default(), self.params.title_width.min(room));
                    let mut spans = if icons {
                        vec![Span::raw(" "), Span::raw(ICON)]
                    } else {
                        vec![Span::styled(format!(" {}", short(w)), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD))]
                    };
                    if !title.is_empty() || !icons {
                        spans.push(Span::styled(format!(" {title} "), theme.text()));
                    }
                    spans
                } else {
                    other(w)
                };
                Segment { id: w.id, app, icon_at: icons.then_some(1), spans }
            })
            .collect()
    }

    /// Loads the icons of the windows on the bar.
    fn load_icons(ctx: &mut Ctx<Self>) {
        let apps: Vec<String> = ctx
            .state::<Compositor>()
            .map(|s| s.windows.iter().filter_map(|w| w.app_id.clone()).filter(|a| !a.is_empty()).collect())
            .unwrap_or_default();
        for app in apps {
            ctx.load_image(ImageSource::Icon(icon_for_app_id(&app)));
        }
    }
}

fn ui_width(spans: &[Span]) -> u16 {
    crate::widgets::kit::ui::width(spans)
}

impl RashellWidget for Windows {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Windows { params: ctx.params().unwrap_or_default(), query: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                if self.params.icons {
                    Self::load_icons(ctx);
                }
                if let Some(query) = &self.query {
                    let items = Self::search(ctx, &query.text);
                    ctx.results(query.id, items);
                }
                Redraw::Yes
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                if self.params.icons {
                    Self::load_icons(ctx);
                }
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
        surface.extent_sum(self.segments(ctx, surface, ctx.theme()).iter().map(|s| surface.extent(&s.spans)))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut x = 0;
        for segment in self.segments(ctx, surface, &theme) {
            let width = ui.segment(buf, x, 0, &segment.spans, Some(segment.id));
            if let Some(at) = segment.icon_at {
                let icon = Rect::new(x + at, 0, 2, 1).intersection(area);
                if !icon.is_empty() {
                    match ctx.images_for(&segment.app).filter(|id| ctx.image_ready(*id) == Some(true)) {
                        Some(id) => ui.image(buf, icon, id),
                        // not loaded, or no icon: the app's initial
                        None => {
                            let letter = segment.app.rsplit('.').next().and_then(|a| a.chars().next()).unwrap_or('?').to_uppercase().to_string();
                            buf.set_stringn(icon.x, icon.y, letter, icon.width as usize, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
                        }
                    }
                }
            }
            x += width;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::{StateUpdate, Window, Workspace};
    use crate::widgets::kit::testing::{Harness, text};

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
        let mut h = Harness::<Windows>::new(r#"{"title_width":6,"icons":false}"#);
        h.state(state());
        assert_eq!(text(&h.render_bar((80, 1))), [" nautilus  foot a ver… "]);
    }

    #[test]
    fn icons_instead_of_names() {
        let mut h = Harness::<Windows>::new(r#"{"title_width":6}"#);
        h.state(state());
        // icons not loaded here: the apps' initials stand in
        assert_eq!(text(&h.render_bar((80, 1))), [" N  F  a ver… "]);
    }

    #[test]
    fn the_title_shortens_to_the_room() {
        let mut h = Harness::<Windows>::new("{}");
        h.state(state());
        // 3 for the other window, 4 before the title, 2 around it
        assert_eq!(text(&h.render_bar((15, 1))), [" N  F  a ver… "]);
    }
}
