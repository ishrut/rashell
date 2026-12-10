//! Shows when an application uses the microphone, a camera or captures the
//! screen. Hidden otherwise. Click to see which applications.

use crate::widgets::sdk::api::Audio;
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "privacy",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"

"#,
};

pub struct Privacy;

impl Privacy {
    /// (glyph, what, applications) for what is in use.
    fn uses(ctx: &Ctx<Self>) -> Vec<(&'static str, &'static str, Vec<String>)> {
        let Some(audio) = ctx.state::<Audio>() else { return Vec::new() };
        let icons = ctx.theme().icons();
        let mut uses = Vec::new();
        let mic: Vec<String> = audio.mic_users().into_iter().map(String::from).collect();
        if !mic.is_empty() {
            uses.push((icons.mic, "microphone", mic));
        }
        if !audio.camera_users.is_empty() {
            uses.push((icons.camera, "camera", audio.camera_users.clone()));
        }
        if !audio.screen_users.is_empty() {
            uses.push((icons.screen, "screen", audio.screen_users.clone()));
        }
        uses
    }

    fn spans(ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let uses = Self::uses(ctx);
        if uses.is_empty() {
            return Vec::new();
        }
        let red = ctx.theme().red;
        let mut spans: Vec<Span<'static>> = uses.iter().map(|(glyph, ..)| Span::styled(format!(" {glyph}"), Style::new().fg(red))).collect();
        spans.push(Span::raw(" "));
        spans
    }
}

impl RashellWidget for Privacy {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Audio>();
        Privacy
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Click { surface, .. } if ctx.surface(surface).is_some_and(SurfaceInfo::is_bar) => {
                let rows = Self::uses(ctx).iter().map(|(_, _, apps)| apps.len() + 1).sum::<usize>().max(1);
                ctx.toggle_popup(PopupSpec::new("privacy", (40, rows as u16)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() { surface.max } else { surface.extent(&Self::spans(ctx)) }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if !surface.is_popup() {
            ui.segment(buf, 0, 0, &Self::spans(ctx), Some(0));
            return;
        }
        let theme = *ui.theme();
        let mut y = 0;
        for (glyph, what, apps) in Self::uses(ctx) {
            for line in std::iter::once(Line::from(Span::styled(format!("{glyph} {what}"), Style::new().fg(theme.red)))).chain(apps.into_iter().map(|a| Line::from(ui.text(format!("  {a}"))))) {
                if y >= buf.area.height {
                    return;
                }
                buf.set_line(0, y, &line, buf.area.width);
                y += 1;
            }
        }
        if y == 0 && buf.area.height > 0 {
            buf.set_stringn(0, 0, "nothing records", buf.area.width as usize, theme.dimmed());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::audio::{Direction, Stream};
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::Harness;

    #[test]
    fn draws_at_any_size() {
        Harness::<Privacy>::new("{}").assert_any_size().assert_popup_any_size();
        let stream = Stream { id: 1, direction: Direction::Record, app: "Firefox".into(), title: "meeting".into(), volume: 1.0, muted: false, active: true, device: None };
        let audio = Audio { available: true, streams: vec![stream], screen_users: vec!["obs".into()], ..Default::default() };
        let mut h = Harness::<Privacy>::new("{}");
        h.state(StateUpdate::Audio(audio)).assert_any_size().assert_popup_any_size();
        assert!(h.render_bar((20, 1)).area.width > 0);
    }
}
