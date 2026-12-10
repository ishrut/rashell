//! The [`RashellWidget`] trait and the events it handles.

use ratatui::buffer::Buffer;
use ratatui::layout::Position;

use crate::widgets::sdk::api::TopicKind;
use crate::widgets::sdk::api::Reply;
use crate::widgets::sdk::ctx::{Ctx, RequestId, TimerId};
use crate::widgets::sdk::launcher::{Item, Query};
use crate::widgets::sdk::messages::{Button, Key};
use crate::widgets::sdk::surface::{SurfaceId, SurfaceInfo};
use crate::widgets::sdk::ui::Ui;

/// A rashell widget.
///
/// It is named `RashellWidget` so it can't be confused with ratatui's
/// `Widget`, which widgets use to draw.
///
/// The SDK calls [`new`](Self::new) once, then [`update`](Self::update) for
/// every [`Event`]. After an update that asked for it, each surface is drawn
/// with [`render`](Self::render), at the size [`size`](Self::size) chose,
/// and only the cells that changed are sent to the shell.
///
/// ```no_run
/// use crate::widgets::sdk::prelude::*;
///
/// struct Hello;
///
/// impl RashellWidget for Hello {
///     type Message = ();
///
///     fn new(_ctx: &mut Ctx<Self>) -> Self {
///         Hello
///     }
///
///     fn update(&mut self, _ctx: &mut Ctx<Self>, _event: Event<()>) -> Redraw {
///         Redraw::No
///     }
///
///     fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
///         (7.min(surface.max.0), 1)
///     }
///
///     fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
///         buf.set_string(0, 0, " hello ", ui.theme().text());
///     }
/// }
///
/// fn main() {
///     crate::widgets::sdk::run::<Hello>();
/// }
/// ```
pub trait RashellWidget: Sized + 'static {
    /// Messages the widget's own threads send with [`Ctx::sender`], e.g.
    /// the result of a network request. Use `()` when there are none.
    type Message: Send + 'static;

    /// Creates the widget. Read params, subscribe to topics and start
    /// timers here.
    fn new(ctx: &mut Ctx<Self>) -> Self;

    /// Handles an event. Return [`Redraw::Yes`] when what is shown changed.
    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Self::Message>) -> Redraw;

    /// Size of a surface in `(columns, rows)`, at most `surface.max`.
    /// A bar widget returns its width here; `(0, 0)` hides it.
    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        let _ = ctx;
        surface.max
    }

    /// Draws a surface. `buf` has the size [`size`](Self::size) returned, at
    /// the origin, and may be empty: drawing must handle any size.
    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui);

    /// Launcher providers: the results for a query (see [`crate::widgets::sdk::launcher`]).
    /// Return what is known now; send more later with [`Ctx::results`].
    fn query(&mut self, ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        let _ = (ctx, query);
        Vec::new()
    }

    /// Launcher providers: the user chose `item` (by its id), `action` is
    /// `"default"` or one of the item's actions.
    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, action: &str) {
        let _ = (ctx, item, action);
    }
}

/// Whether the widget's surfaces must be drawn again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Redraw {
    Yes,
    No,
}

impl From<bool> for Redraw {
    fn from(redraw: bool) -> Self {
        if redraw { Self::Yes } else { Self::No }
    }
}

/// What a widget reacts to.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Event<M> {
    /// A subscribed topic changed, read it with [`Ctx::state`].
    State(TopicKind),
    /// A click on a surface. `hit` is the id of the area under the pointer
    /// registered with [`Ui::hit`] (or a `Ui` helper) in the last render.
    Click { surface: SurfaceId, pos: Position, button: Button, hit: Option<u64> },
    /// The wheel or touchpad scrolled, positive steps scroll down.
    Scroll { surface: SurfaceId, pos: Position, steps: i32, hit: Option<u64> },
    /// The pointer moved over a surface or left it (`None`). The surface is
    /// redrawn after it in any case, so `Ui` hover styles follow.
    Hover { surface: SurfaceId, pos: Option<Position>, hit: Option<u64> },
    /// A key pressed in a popup.
    Key { surface: SurfaceId, key: Key },
    /// The user asked for the widget (`rashell popup <name>`, a keybinding):
    /// open its popup, on `output` (the focused one) when given.
    Activate { output: Option<String> },
    /// A surface appeared, e.g. the bar of a new monitor or a popup.
    SurfaceOpened(SurfaceId),
    /// The room of a surface changed.
    SurfaceChanged(SurfaceId),
    SurfaceClosed(SurfaceId),
    /// An image from [`Ctx::load_image`] can be shown (`ok`), or failed to load.
    ImageLoaded { id: crate::widgets::sdk::image::ImageId, ok: bool },
    /// The answer to [`Ctx::request`].
    Reply { request: RequestId, result: Result<Reply, String> },
    /// A timer from [`Ctx::every`] or [`Ctx::after`] fired.
    Timer(TimerId),
    /// From the widget's own threads, see [`Ctx::sender`].
    Message(M),
    /// From `rashell msg widget send <name> <json>`, the JSON text.
    External(String),
    /// The params changed (configuration reload), read them with [`Ctx::params`].
    Params,
    /// The theme changed, see [`Ctx::theme`].
    Theme,
}
