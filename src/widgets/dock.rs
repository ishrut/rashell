//! The dock's content: the windows of the workspace on the dock's monitor
//! as large icon tiles, a line under the focused one (red under an urgent
//! one). A click focuses the window. Shown by the dock (`src/dock.rs`),
//! which reveals it at the bottom edge.

use crate::widgets::kit::api::Compositor;
use crate::widgets::kit::desktop::icon_for_app_id;
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "dock",
    surfaces: &["desktop"],
    launcher: None,
    params: r#"
"#,
};

/// A tile: the icon's cells, and the room around it.
const ICON: (u16, u16) = (4, 2);
const TILE_WIDTH: u16 = ICON.0 + 2;
/// The icon, then the line marking the focused window.
const HEIGHT: u16 = ICON.1 + 1;

/// A window shown: its id, app id, and whether it is focused or urgent.
struct Tile {
    id: u64,
    app: String,
    focused: bool,
    urgent: bool,
}

pub struct Dock;

impl Dock {
    /// The windows of the workspace on the surface's monitor, in order.
    fn tiles(ctx: &Ctx<Self>, surface: &SurfaceInfo) -> Vec<Tile> {
        let Some(state) = ctx.state::<Compositor>() else { return Vec::new() };
        state
            .workspace_windows(surface.output())
            .into_iter()
            .map(|w| Tile { id: w.id, app: w.app_id.clone().unwrap_or_default(), focused: w.is_focused, urgent: w.is_urgent })
            .collect()
    }

    /// Loads the icons of every window.
    fn load_icons(ctx: &mut Ctx<Self>) {
        let apps: Vec<String> = ctx.state::<Compositor>().map(|s| s.windows.iter().filter_map(|w| w.app_id.clone()).filter(|a| !a.is_empty()).collect()).unwrap_or_default();
        for app in apps {
            ctx.load_image(ImageSource::Icon(icon_for_app_id(&app)));
        }
    }
}

impl RashellWidget for Dock {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Dock
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                Self::load_icons(ctx);
                Redraw::Yes
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Click { hit: Some(id), .. } => {
                ctx.act_or_log(CompositorAction::FocusWindow(id));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    /// A tile per window; nothing without windows.
    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        let count = Self::tiles(ctx, surface).len() as u16;
        if count == 0 {
            return (0, 0);
        }
        (count.saturating_mul(TILE_WIDTH).min(surface.max.0), HEIGHT.min(surface.max.1))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        for (k, tile) in Self::tiles(ctx, surface).iter().enumerate() {
            let x = k as u16 * TILE_WIDTH;
            let cell = Rect::new(x, 0, TILE_WIDTH, HEIGHT).intersection(area);
            if cell.is_empty() {
                break;
            }
            let icon = Rect::new(x + 1, 0, ICON.0, ICON.1).intersection(area);
            match ctx.images_for(&tile.app).filter(|id| ctx.image_ready(*id) == Some(true)) {
                Some(id) if !icon.is_empty() => ui.image(buf, icon, id),
                // no icon (yet): the app's initial
                _ => {
                    let letter = tile.app.rsplit('.').next().and_then(|a| a.chars().next()).unwrap_or('?').to_uppercase().to_string();
                    let (lx, ly) = (x + 1 + ICON.0 / 2 - 1, ICON.1 / 2);
                    if lx < area.right() && ly < area.bottom() {
                        buf.set_string(lx, ly, letter, Style::new().fg(theme.accent).add_modifier(Modifier::BOLD));
                    }
                }
            }
            // the line under it: the focused window, an urgent one, the hovered one
            let mark = if tile.urgent {
                Some(theme.red)
            } else if tile.focused {
                Some(theme.accent)
            } else if ui.hovered(cell) {
                Some(theme.border)
            } else {
                None
            };
            if let Some(color) = mark
                && ICON.1 < area.height
            {
                buf.set_stringn(x + 1, ICON.1, "━".repeat(ICON.0 as usize), area.right().saturating_sub(x + 1) as usize, Style::new().fg(color));
            }
            ui.hit(cell, tile.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::{StateUpdate, Window, Workspace};
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        let window = |id, app: &str, focused| Window { id, title: Some("t".into()), app_id: Some(app.into()), workspace_id: Some(1), is_focused: focused, is_urgent: false, order: (id as usize, 0) };
        StateUpdate::Compositor(Compositor {
            name: "niri".into(),
            workspaces: vec![Workspace { id: 1, idx: 1, name: None, output: None, is_active: true, is_focused: true, is_urgent: false }],
            windows: vec![window(1, "foot", false), window(2, "org.mozilla.firefox", true)],
        })
    }

    fn desktop() -> SurfaceKind {
        SurfaceKind::Desktop { output: None, name: "dock".into() }
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Dock>::new("{}").assert_desktop_any_size();
        Harness::<Dock>::new("{}").state(state()).assert_desktop_any_size();
    }

    #[test]
    fn a_tile_per_window_the_focused_marked() {
        let mut h = Harness::<Dock>::new("{}");
        let empty = h.open(desktop(), (60, 3));
        assert_eq!(h.render(empty).area.width, 0, "no windows, nothing");
        h.state(state());
        let dock = h.open(desktop(), (60, 3));
        let buf = h.render(dock);
        assert_eq!((buf.area.width, buf.area.height), (2 * TILE_WIDTH, HEIGHT));
        let rows = text(&buf);
        // initials while the icons load, then the line under the focused one
        assert!(rows[1].contains('F'), "{rows:?}");
        assert_eq!(rows[2], format!("{}{}", " ".repeat(TILE_WIDTH as usize + 1), "━".repeat(ICON.0 as usize)).to_string() + " ");
        assert_eq!(buf[(TILE_WIDTH + 1, 2)].fg, Theme::default().accent);
    }
}
