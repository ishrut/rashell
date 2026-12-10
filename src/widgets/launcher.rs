//! A button opening the launcher.

use crate::widgets::sdk::prelude::*;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "launcher",
    surfaces: &["bar"],
    launcher: None,
    params: r#"

"#,
};

pub struct Launcher;

impl Launcher {
    fn label(theme: &Theme) -> String {
        format!(" {} ", theme.icons().launcher)
    }
}

impl RashellWidget for Launcher {
    type Message = ();

    fn new(_ctx: &mut Ctx<Self>) -> Self {
        Launcher
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        match event {
            Event::Click { .. } => {
                ctx.act_or_log(ShellAction::Launcher(None));
                Redraw::No
            }
            Event::Theme => Redraw::Yes,
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        surface.extent(&[Span::raw(Self::label(ctx.theme()))])
    }

    fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let span = Span::styled(Self::label(&theme), Style::new().fg(theme.accent));
        ui.segment(buf, 0, 0, &[span], Some(0));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_at_any_size() {
        crate::widgets::sdk::testing::Harness::<Launcher>::new("{}").assert_any_size();
    }
}
