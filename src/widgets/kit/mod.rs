//! The toolkit widgets are written with: the [`RashellWidget`] trait and
//! its [`Event`]s, the [`Ctx`] to reach the shell (state topics in [`api`],
//! actions, timers, popups, images), [`Ui`] helpers to draw, and a
//! [`testing::Harness`] to test drawing at any size.
//!
//! A widget is a module of `src/widgets/`, listed in its registry
//! (`crate::widgets::WIDGETS`). The shell runs each widget instance on its
//! own thread ([`runtime`]): a panic restarts that widget only.
//!
//! ```ignore
//! use crate::widgets::kit::prelude::*;
//!
//! struct Clock {
//!     now: String,
//! }
//!
//! impl RashellWidget for Clock {
//!     type Message = ();
//!
//!     fn new(ctx: &mut Ctx<Self>) -> Self {
//!         ctx.every(std::time::Duration::from_secs(1));
//!         Clock { now: String::new() }
//!     }
//!
//!     fn update(&mut self, _ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
//!         // ... format the time on `Event::Timer`
//!         Redraw::Yes
//!     }
//!
//!     fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
//!         (self.now.chars().count() as u16 + 2, 1)
//!     }
//!
//!     fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
//!         let spans = [ui.text(format!(" {} ", self.now))];
//!         ui.segment(buf, 0, 0, &spans, Some(0));
//!     }
//! }
//! ```

// a toolkit: not every helper is used by the built-in widgets
#![allow(dead_code)]

pub mod api;
pub mod cells;
pub mod ctx;
pub mod desktop;
pub mod icons;
pub mod image;
pub mod launcher;
pub mod messages;
pub mod runtime;
pub mod sun;
pub mod surface;
#[cfg(test)]
pub mod testing;
pub mod theme;
pub mod ui;
pub mod weather;
mod widget;

#[allow(unused_imports)]
pub use ctx::{Ctx, Link, MessageSender, RequestId, TimerId};
pub use messages::{Button, Key, KeyCode, Level};
pub use surface::{PopupSpec, Side, SurfaceId, SurfaceInfo, SurfaceKind};
pub use theme::Theme;
pub use ui::Ui;
pub use widget::{Event, RashellWidget, Redraw};

/// Everything a widget usually needs.
#[allow(unused_imports)]
pub mod prelude {
    pub use super::api::{self, Action, CompositorAction, ShellAction, Topic};
    pub use super::icons::Icons;
    pub use super::image::{ImageId, ImageSource};
    pub use super::launcher::{Item, Query, fuzzy};
    pub use super::{Button, Ctx, Event, Key, KeyCode, Level, PopupSpec, RashellWidget, Redraw, SurfaceId, SurfaceInfo, SurfaceKind, Theme, Ui};
    pub use ratatui::buffer::Buffer;
    pub use ratatui::layout::{Position, Rect};
    pub use ratatui::style::{Color, Modifier, Style, Stylize};
    pub use ratatui::text::{Line, Span};
    pub use serde::Deserialize;
}
