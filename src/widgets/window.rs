//! The focused window of the bar's monitor: its application icon and title.

use crate::widgets::sdk::api::Compositor;
use crate::widgets::sdk::desktop::icon_for_app_id;
use crate::widgets::sdk::prelude::*;
use crate::widgets::sdk::ui::ellipsize;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "window",
    surfaces: &["bar"],
    launcher: None,
    params: r#"
max_chars = 50
icon = true
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    max_chars: usize,
    icon: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { max_chars: 50, icon: true }
    }
}

pub struct Window {
    params: Params,
}

impl Window {
    /// The focused window on the surface's output: (app id, title).
    fn focused(ctx: &Ctx<Self>, surface: &SurfaceInfo) -> Option<(String, String)> {
        let state = ctx.state::<Compositor>()?;
        let window = state.workspace_windows(surface.output()).into_iter().find(|w| w.is_focused)?;
        Some((window.app_id.clone().unwrap_or_default(), window.title.clone().unwrap_or_default()))
    }

    fn icon(&self, ctx: &mut Ctx<Self>, app_id: &str) -> Option<ImageId> {
        if !self.params.icon || app_id.is_empty() {
            return None;
        }
        let id = ctx.load_image(ImageSource::Icon(icon_for_app_id(app_id)));
        Some(id)
    }
}

impl RashellWidget for Window {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Compositor>();
        Window { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) => {
                // load the icons of what will be drawn
                let apps: Vec<String> = ctx.surfaces().filter_map(|s| Self::focused(ctx, s)).map(|(app, _)| app).collect();
                for app in apps {
                    self.icon(ctx, &app);
                }
                Redraw::Yes
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        let Some((_, title)) = Self::focused(ctx, surface) else { return (0, 0) };
        if surface.is_vertical() {
            // only the icon
            return (surface.max.0, 1.min(surface.max.1));
        }
        let width = ellipsize(&title, self.params.max_chars).chars().count() as u16 + 2 + if self.params.icon { 3 } else { 0 };
        (width.min(surface.max.0), 1.min(surface.max.1))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let area = buf.area;
        let Some((app, title)) = Self::focused(ctx, surface) else { return };
        if area.is_empty() {
            return;
        }
        let icon_x = if surface.is_vertical() { area.width.saturating_sub(2) / 2 } else { 1 };
        let mut x = 0;
        if self.params.icon || surface.is_vertical() {
            match ctx.images_for(&app).filter(|id| ctx.image_ready(*id) == Some(true)) {
                Some(id) => ui.image(buf, Rect::new(icon_x, 0, 2, 1), id),
                None => {
                    let letter = app.rsplit('.').next().and_then(|a| a.chars().next()).unwrap_or('?').to_uppercase().to_string();
                    buf.set_stringn(icon_x.min(area.width - 1), 0, format!("{letter} "), (area.width - icon_x.min(area.width - 1)) as usize, Style::new().fg(ui.theme().accent));
                }
            }
            x = 3;
        }
        if !surface.is_vertical() {
            let text = format!(" {} ", ellipsize(&title, self.params.max_chars));
            ui.segment(buf, x, 0, &[ui.text(text)], None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::{StateUpdate, Window as W, Workspace};
    use crate::widgets::sdk::testing::{Harness, text};

    fn state() -> StateUpdate {
        StateUpdate::Compositor(Compositor {
            name: "niri".into(),
            workspaces: vec![Workspace { id: 1, idx: 1, name: None, output: None, is_active: true, is_focused: true, is_urgent: false }],
            windows: vec![W { id: 1, title: Some("hello world".into()), app_id: Some("foot".into()), workspace_id: Some(1), is_focused: true, is_urgent: false, order: (0, 0) }],
        })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Window>::new("{}").assert_any_size();
        Harness::<Window>::new("{}").state(state()).assert_any_size();
    }

    #[test]
    fn title_with_a_fallback_icon() {
        let mut h = Harness::<Window>::new("{}");
        h.state(state());
        assert_eq!(text(&h.render_bar((40, 1))), [" F  hello world "]);
    }
}
