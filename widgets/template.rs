#!/usr/bin/env -S rashell widget run
//! A starting point for a rashell widget: shows a greeting and counts clicks.
//!
//! Dependencies go in a cargo block, like with rust-script:
//!
//! ```cargo
//! [dependencies]
//! ```
//!
//! The rashell block names the widget and gives its params defaults, which
//! `[widgets.<name>]` in the shell's configuration overrides:
//!
//! ```rashell
//! name = "template"
//! api = 1
//! surfaces = ["bar"]
//! [params]
//! greeting = "hello"
//! ```
//!
//! Try it with `rashell widget run <this file>`, then add its name to `left`,
//! `center` or `right` under `[bar]`.

use rashell_widget::prelude::*;

#[derive(Deserialize)]
struct Params {
    #[serde(default = "default_greeting")]
    greeting: String,
}

fn default_greeting() -> String {
    "hello".into()
}

struct Template {
    params: Params,
    clicks: u32,
}

impl RashellWidget for Template {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let params = ctx.params().unwrap_or(Params { greeting: default_greeting() });
        Template { params, clicks: 0 }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Click { button: Button::Left, .. } => {
                self.clicks += 1;
                Redraw::Yes
            }
            Event::Click { button: Button::Right, .. } => {
                self.clicks = 0;
                Redraw::Yes
            }
            Event::Params => {
                if let Ok(params) = ctx.params() {
                    self.params = params;
                }
                Redraw::Yes
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        (ui_width(&self.spans()).min(surface.max.0), 1)
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let spans: Vec<Span> = self.spans().into_iter().map(|s| s.style(theme.text())).collect();
        ui.segment(buf, 0, 0, &spans, Some(0));
    }
}

impl Template {
    fn spans(&self) -> Vec<Span<'static>> {
        let mut text = format!(" {} ", self.params.greeting);
        if self.clicks > 0 {
            text.push_str(&format!("×{} ", self.clicks));
        }
        vec![Span::raw(text)]
    }
}

fn ui_width(spans: &[Span]) -> u16 {
    rashell_widget::ui::width(spans)
}

fn main() {
    rashell_widget::run::<Template>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::proto::Input;
    use rashell_widget::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        Harness::<Template>::new("{}").assert_any_size();
    }

    #[test]
    fn counts_clicks() {
        let mut h = Harness::<Template>::new(r#"{"greeting":"hi"}"#);
        let bar = h.open(SurfaceKind::Bar { output: None }, (40, 1));
        assert_eq!(text(&h.render(bar)), [" hi "]);
        h.input(bar, Input::Click { x: 1, y: 0, button: Button::Left });
        assert_eq!(text(&h.render(bar)), [" hi ×1 "]);
    }
}
