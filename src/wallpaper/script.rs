//! Wallpaper scripts: any widget drawing a `desktop` surface can be the
//! wallpaper (`rashell wallpaper set widget:<name>`). It runs in its own
//! process through the widget host (`~/.config/rashell/widgets/`, built
//! like any widget), gets the whole output, and receives clicks and the
//! pointer on the exposed desktop. Scripts never run on the lock screen.

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use crate::widgets::kit::SurfaceKind;
use crate::widgets::kit::messages::{Button, Input};

use super::{Ctx, Scene};
use crate::widgets::{Host, SurfaceHandle};

/// The prefix of wallpaper names that are widgets.
pub const PREFIX: &str = "widget:";

pub struct ScriptScene {
    handle: SurfaceHandle,
    size: (u16, u16),
    pointer: Option<(u16, u16)>,
}

impl ScriptScene {
    pub fn open(host: &Host, widget: &str, output: Option<&str>) -> Self {
        let kind = SurfaceKind::Desktop { output: output.map(String::from), name: format!("wallpaper:{widget}") };
        Self { handle: host.open(widget, kind, (0, 0)), size: (0, 0), pointer: None }
    }
}

impl Scene for ScriptScene {
    fn lock_safe(&self) -> bool {
        false
    }

    fn draw(&mut self, buf: &mut Buffer, area: Rect, cx: &Ctx) {
        if self.size != (area.width, area.height) {
            self.size = (area.width, area.height);
            self.handle.set_max(self.size);
        }
        self.handle.set_cell_size(cx.cell);
        // the desktop's pointer and clicks go to the script
        let local = |(x, y): (u16, u16)| (x.saturating_sub(area.x), y.saturating_sub(area.y));
        if cx.signals.pointer != self.pointer {
            self.pointer = cx.signals.pointer;
            self.handle.input(Input::Hover(self.pointer.map(local)));
        }
        for &click in &cx.signals.clicks {
            let (x, y) = local(click);
            self.handle.input(Input::Click { x, y, button: Button::Left });
        }
        self.handle.frame(|frame| {
            for y in 0..frame.area.height.min(area.height) {
                for x in 0..frame.area.width.min(area.width) {
                    if let (Some(src), Some(dst)) = (frame.cell((x, y)), buf.cell_mut((area.x + x, area.y + y))) {
                        *dst = src.clone();
                    }
                }
            }
        });
    }
}
