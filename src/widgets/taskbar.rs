//! A taskbar: pinned applications, then the windows of the bar's monitor,
//! grouped by workspace, as icons. A click focuses a window, or starts a
//! pinned application that isn't running.

use crate::widgets::kit::api::{Compositor, Window};
use crate::widgets::kit::desktop::{for_app_id, icon_for_app_id};
use crate::widgets::kit::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "taskbar",
    surfaces: &["bar"],
    launcher: None,
    params: r#"
pinned = []           # app ids or desktop file ids, e.g. ["firefox", "foot"]
all_workspaces = true # windows of every workspace of the monitor, not only the shown one
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    pinned: Vec<String>,
    all_workspaces: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { pinned: Vec::new(), all_workspaces: true }
    }
}

/// One icon of the taskbar.
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    /// A pinned app without a window.
    Pinned(String),
    Window { id: u64, app: String, title: String, focused: bool, urgent: bool },
    /// The gap between workspaces.
    Gap,
}

pub struct Taskbar {
    params: Params,
}

impl Taskbar {
    fn entries(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> Vec<Entry> {
        let state = ctx.state::<Compositor>();
        let windows: Vec<&Window> = match state {
            Some(state) if self.params.all_workspaces => {
                let workspaces = state.output_workspaces(surface.output());
                let mut list = Vec::new();
                for ws in workspaces {
                    let mut on: Vec<&Window> = state.windows.iter().filter(|w| w.workspace_id == Some(ws.id)).collect();
                    on.sort_by_key(|w| w.order);
                    list.extend(on);
                }
                list
            }
            Some(state) => state.workspace_windows(surface.output()),
            None => Vec::new(),
        };
        let mut entries: Vec<Entry> = self
            .params
            .pinned
            .iter()
            .filter(|p| !windows.iter().any(|w| w.app_id.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(p))))
            .map(|p| Entry::Pinned(p.clone()))
            .collect();
        let mut last_ws = None;
        for w in windows {
            if last_ws.is_some() && last_ws != w.workspace_id {
                entries.push(Entry::Gap);
            }
            last_ws = w.workspace_id;
            entries.push(Entry::Window {
                id: w.id,
                app: w.app_id.clone().unwrap_or_default(),
                title: w.title.clone().unwrap_or_default(),
                focused: w.is_focused,
                urgent: w.is_urgent,
            });
        }
        entries
    }

    fn app(entry: &Entry) -> Option<&str> {
        match entry {
            Entry::Pinned(app) | Entry::Window { app, .. } => Some(app),
            Entry::Gap => None,
        }
    }
}

impl RashellWidget for Taskbar {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Taskbar { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                let apps: Vec<String> = ctx.surfaces().flat_map(|s| self.entries(ctx, s)).filter_map(|e| Self::app(&e).map(String::from)).collect();
                for app in apps {
                    ctx.load_image(ImageSource::Icon(icon_for_app_id(&app)));
                }
                Redraw::Yes
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Click { surface, hit: Some(i), .. } => {
                let Some(info) = ctx.surface(surface).cloned() else { return Redraw::No };
                match self.entries(ctx, &info).get(i as usize) {
                    Some(Entry::Window { id, .. }) => ctx.act_or_log(CompositorAction::FocusWindow(*id)),
                    Some(Entry::Pinned(app)) => {
                        let exec = for_app_id(app).and_then(|e| e.exec).map(|e| e.split_whitespace().filter(|w| !w.starts_with('%')).collect::<Vec<_>>().join(" "));
                        ctx.act_or_log(CompositorAction::SpawnShell(exec.unwrap_or_else(|| app.clone())));
                    }
                    _ => {}
                }
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        let entries = self.entries(ctx, surface);
        if entries.is_empty() {
            return (0, 0);
        }
        let along: u16 = entries.iter().map(|e| if matches!(e, Entry::Gap) { 2 } else { 3 }).sum::<u16>() + 1;
        if surface.is_vertical() { (surface.max.0, (entries.len() as u16).min(surface.max.1)) } else { (along.min(surface.max.0), 1.min(surface.max.1)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let mut offset = 1u16;
        for (i, entry) in self.entries(ctx, surface).iter().enumerate() {
            if matches!(entry, Entry::Gap) {
                if !surface.is_vertical() && offset < area.width {
                    buf.set_string(offset, 0, "·", Style::new().fg(theme.border));
                }
                offset += 2;
                continue;
            }
            let rect = if surface.is_vertical() { Rect::new(area.width.saturating_sub(2) / 2, i as u16, 2, 1) } else { Rect::new(offset, 0, 2, 1) }.intersection(area);
            offset += 3;
            if rect.is_empty() {
                continue;
            }
            let app = Self::app(entry).unwrap_or_default();
            match ctx.images_for(app).filter(|id| ctx.image_ready(*id) == Some(true)) {
                Some(id) => ui.image(buf, rect, id),
                None => {
                    let letter = app.rsplit('.').next().and_then(|a| a.chars().next()).unwrap_or('?').to_uppercase().to_string();
                    buf.set_stringn(rect.x, rect.y, letter, rect.width as usize, Style::new().fg(theme.accent));
                }
            }
            if let Entry::Window { focused, urgent, .. } = entry {
                // a mark under the focused or urgent window's icon: its background
                if *focused || *urgent {
                    let color = if *urgent { theme.red } else { theme.surface };
                    for x in rect.left()..rect.right() {
                        if let Some(cell) = buf.cell_mut((x, rect.y)) {
                            cell.bg = color;
                        }
                    }
                }
            }
            if matches!(entry, Entry::Pinned(_)) {
                for x in rect.left()..rect.right() {
                    if let Some(cell) = buf.cell_mut((x, rect.y)) {
                        cell.modifier |= Modifier::DIM;
                    }
                }
            }
            ui.hit(rect, i as u64);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::{StateUpdate, Workspace};
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        let ws = |id, idx, active| Workspace { id, idx, name: None, output: None, is_active: active, is_focused: active, is_urgent: false };
        let w = |id, app: &str, ws, focused| Window { id, title: Some(format!("{app} window")), app_id: Some(app.into()), workspace_id: Some(ws), is_focused: focused, is_urgent: false, order: (id as usize, 0) };
        StateUpdate::Compositor(Compositor { name: "niri".into(), workspaces: vec![ws(1, 1, true), ws(2, 2, false)], windows: vec![w(1, "foot", 1, true), w(2, "zzz", 1, false), w(3, "mpv", 2, false)] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Taskbar>::new("{}").assert_any_size();
        Harness::<Taskbar>::new(r#"{"pinned":["firefox","foot"]}"#).state(state()).assert_any_size();
    }

    #[test]
    fn groups_by_workspace_and_pins() {
        let mut h = Harness::<Taskbar>::new(r#"{"pinned":["firefox","foot"]}"#);
        h.state(state());
        // firefox pinned (foot runs), then foot zzz · mpv
        assert_eq!(text(&h.render_bar((40, 1)))[0], " F  F  Z  · M  ");
    }
}
