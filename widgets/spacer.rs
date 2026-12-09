#!/usr/bin/env -S rashell widget run
//! Empty room in the bar. Use it several times with `widget = "spacer"`.
//!
//! ```rashell
//! name = "spacer"
//! api = 1
//! surfaces = ["bar"]
//! [params]
//! size = 2   # cells along the bar
//! ```

use rashell_widget::prelude::*;

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    size: u16,
}

impl Default for Params {
    fn default() -> Self {
        Self { size: 2 }
    }
}

struct Spacer {
    size: u16,
}

impl RashellWidget for Spacer {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        Spacer { size: ctx.params::<Params>().unwrap_or_default().size }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        if let Event::Params = event {
            self.size = ctx.params::<Params>().unwrap_or_default().size;
            return Redraw::Yes;
        }
        Redraw::No
    }

    fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if self.size == 0 {
            return (0, 0);
        }
        if surface.is_vertical() { (surface.max.0, self.size.min(surface.max.1)) } else { (self.size.min(surface.max.0), 1.min(surface.max.1)) }
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, _buf: &mut Buffer, _ui: &mut Ui) {}
}

fn main() {
    rashell_widget::run::<Spacer>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_any_size() {
        rashell_widget::testing::Harness::<Spacer>::new(r#"{"size":5}"#).assert_any_size();
        assert_eq!(rashell_widget::testing::Harness::<Spacer>::new(r#"{"size":5}"#).render_bar((40, 1)).area.width, 5);
    }
}
