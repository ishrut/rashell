//! The SDK for [rashell](https://github.com/ishrut/rashell) widgets.
//!
//! A widget is a Rust script: one `.rs` file with its cargo manifest in its
//! doc comment, which rashell compiles, caches and runs as its own process.
//! It implements [`RashellWidget`], reads the shell's state ([`api`] topics),
//! asks it to do things ([`api::Action`]s) and draws ratatui cells into the
//! surfaces the shell gives it: bar slots, for a start.
//!
//! ```no_run
//! //! A clock for the bar.
//! //!
//! //! ```rashell
//! //! name = "my-clock"
//! //! [params]
//! //! format = "%H:%M:%S"
//! //! ```
//! use rashell_widget::prelude::*;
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
//!
//! fn main() {
//!     rashell_widget::run::<Clock>();
//! }
//! ```
//!
//! Use the ratatui re-exported here ([`ratatui`]) rather than your own
//! dependency, so the types match.

pub mod api;
pub mod cells;
pub mod desktop;
mod ctx;
pub mod icons;
pub mod image;
pub mod launcher;
pub mod proto;
mod runtime;
pub mod surface;
pub mod testing;
pub mod theme;
pub mod sun;
pub mod ui;
pub mod weather;
mod widget;

pub use ratatui;
pub use serde;
pub use serde_json;

pub use ctx::{Ctx, MessageSender, RequestId, TimerId};
pub use proto::{Button, Key, KeyCode, Level};
pub use runtime::run;
pub use surface::{PopupSpec, Side, SurfaceId, SurfaceInfo, SurfaceKind};
pub use theme::Theme;
pub use ui::Ui;
pub use widget::{Event, RashellWidget, Redraw};

/// Everything a widget usually needs.
pub mod prelude {
    pub use crate::api::{self, Action, ShellAction, CompositorAction, Topic};
    pub use crate::image::{ImageId, ImageSource};
    pub use crate::launcher::{Item, Query, fuzzy};
    pub use crate::{Button, Ctx, Event, Key, KeyCode, Level, PopupSpec, RashellWidget, Redraw, SurfaceId, SurfaceInfo, SurfaceKind, Theme, Ui};
    pub use ratatui::buffer::Buffer;
    pub use ratatui::layout::{Position, Rect};
    pub use ratatui::style::{Color, Modifier, Style, Stylize};
    pub use ratatui::text::{Line, Span};
    pub use serde::Deserialize;
}
