//! Fixed text in the bar, for labels and separators. Use it several
//! times with `widget = "text"`; clicks can run commands with `on_click`.
//!
//! ```toml
//! [widgets.hello]
//! widget = "text"
//! text = "hello"
//! color = "accent"
//! ```

use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "text",
    surfaces: &["bar", "desktop"],
    launcher: None,
    params: r#"
text = ""
color = "fg"   # a theme color: fg, dim, accent, red, green, yellow, blue, magenta, cyan
bold = false
"#,
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    text: String,
    color: String,
    bold: bool,
}

pub struct Text {
    params: Params,
}

fn color(theme: &Theme, name: &str) -> Color {
    match name {
        "dim" => theme.dim,
        "accent" => theme.accent,
        "red" => theme.red,
        "green" => theme.green,
        "yellow" => theme.yellow,
        "blue" => theme.blue,
        "magenta" => theme.magenta,
        "cyan" => theme.cyan,
        "border" => theme.border,
        _ => theme.fg,
    }
}

impl Text {
    fn spans(&self, theme: &Theme) -> Vec<Span<'static>> {
        if self.params.text.is_empty() {
            return Vec::new();
        }
        let mut style = Style::new().fg(color(theme, &self.params.color));
        if self.params.bold {
            style = style.add_modifier(Modifier::BOLD);
        }
        vec![Span::styled(format!(" {} ", self.params.text), style)]
    }
}

impl RashellWidget for Text {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        Text { params: ctx.params().unwrap_or_default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&self.spans(ctx.theme()))
    }

    fn render(&mut self, ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        ui.segment(buf, 0, 0, &self.spans(ctx.theme()), Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::sdk::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        Harness::<Text>::new("{}").assert_any_size();
        Harness::<Text>::new(r#"{"text":"hello world","bold":true}"#).assert_any_size().assert_desktop_any_size();
        assert_eq!(text(&Harness::<Text>::new(r#"{"text":"hi"}"#).render_bar((10, 1))), [" hi "]);
    }
}
