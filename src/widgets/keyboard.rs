//! The keyboard layout (click or scroll for the next one) and the lock keys
//! that are on (caps, num, scroll lock).

use crate::widgets::sdk::api::Keyboard;
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "keyboard",
    surfaces: &["bar"],
    launcher: None,
    params: r#"
layout = true      # show the layout (when there are several)
lock_keys = true   # show caps / num / scroll lock while on
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    layout: bool,
    lock_keys: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self { layout: true, lock_keys: true }
    }
}

pub struct KeyboardWidget {
    params: Params,
}

impl KeyboardWidget {
    fn spans(&self, ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let Some(k) = ctx.state::<Keyboard>() else { return Vec::new() };
        let theme = ctx.theme();
        let icons = theme.icons();
        let mut spans = Vec::new();
        if self.params.lock_keys {
            for (on, icon) in [(k.caps_lock, icons.caps_lock), (k.num_lock, icons.num_lock), (k.scroll_lock, "⇳")] {
                if on {
                    spans.push(Span::styled(format!(" {icon}"), Style::new().fg(theme.yellow)));
                }
            }
        }
        if self.params.layout
            && k.layouts.len() > 1
            && let Some(name) = k.layout()
        {
            spans.push(Span::styled(format!(" {} {}", icons.keyboard, Keyboard::short(name)), theme.text()));
        }
        if !spans.is_empty() {
            spans.push(Span::raw(" "));
        }
        spans
    }
}

impl RashellWidget for KeyboardWidget {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Keyboard>();
        // lock keys are read from LEDs: look again often
        ctx.every(std::time::Duration::from_millis(500));
        KeyboardWidget { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Click { button, .. } => {
                ctx.act_or_log(CompositorAction::SwitchLayout { next: button != Button::Right });
                Redraw::No
            }
            Event::Scroll { steps, .. } => {
                ctx.act_or_log(CompositorAction::SwitchLayout { next: steps > 0 });
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&self.spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &self.spans(ctx), Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::api::StateUpdate;
    use crate::widgets::sdk::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        let state = StateUpdate::Keyboard(Keyboard { layouts: vec!["English (US)".into(), "German".into()], current: 1, caps_lock: true, num_lock: false, scroll_lock: false });
        Harness::<KeyboardWidget>::new("{}").assert_any_size();
        let mut h = Harness::<KeyboardWidget>::new("{}");
        h.state(state).assert_any_size();
        let row = text(&h.render_bar((40, 1)))[0].clone();
        assert!(row.contains("⇪") && row.contains("de"), "{row}");
        assert_eq!(Keyboard::short("English (US)"), "us");
    }
}
