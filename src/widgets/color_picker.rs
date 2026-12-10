//! Color picker: click, then click a pixel anywhere; its `#rrggbb` is
//! copied and shown with a swatch.

use crate::widgets::sdk::RequestId;
use crate::widgets::sdk::api::{Reply, ShellAction};
use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "color-picker",
    surfaces: &["bar"],
    launcher: None,
    params: r#"

"#,
};

pub struct ColorPicker {
    picking: Option<RequestId>,
    last: Option<String>,
}

fn parse_hex(hex: &str) -> Option<Color> {
    let hex = hex.strip_prefix('#')?;
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    Some(Color::Rgb(byte(0)?, byte(2)?, byte(4)?))
}

impl ColorPicker {
    fn spans(&self, ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        let mut spans = vec![Span::styled(format!(" {}", theme.icons().picker), Style::new().fg(if self.picking.is_some() { theme.accent } else { theme.fg }))];
        if let Some(hex) = &self.last {
            if let Some(color) = parse_hex(hex) {
                spans.push(Span::raw(" "));
                spans.push(Span::styled("██", Style::new().fg(color)));
            }
            spans.push(Span::styled(format!(" {hex}"), theme.dimmed()));
        }
        spans.push(Span::raw(" "));
        spans
    }
}

impl RashellWidget for ColorPicker {
    type Message = ();

    fn new(_ctx: &mut Ctx<Self>) -> Self {
        ColorPicker { picking: None, last: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Click { button: Button::Right, .. } => {
                self.last = None;
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } if self.picking.is_none() => {
                self.picking = Some(ctx.request(ShellAction::PickColor));
                Redraw::Yes
            }
            Event::Reply { request, result } if Some(request) == self.picking => {
                self.picking = None;
                if let Ok(Reply::Message(hex)) = result {
                    self.last = Some(hex);
                }
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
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

    #[test]
    fn draws_at_any_size() {
        let mut h = crate::widgets::sdk::testing::Harness::<ColorPicker>::new("{}");
        h.assert_any_size();
        assert_eq!(parse_hex("#ff8000"), Some(Color::Rgb(255, 128, 0)));
    }
}
