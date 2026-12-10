//! Testing widgets without the shell.
//!
//! [`Harness`] runs a widget offline: feed it state and events, render its
//! surfaces into buffers. Actions fail with "not connected". Every widget
//! should check it draws at any size:
//!
//! ```no_run
//! # use crate::widgets::kit::prelude::*;
//! # struct Clock;
//! # impl RashellWidget for Clock {
//! #     type Message = ();
//! #     fn new(_: &mut Ctx<Self>) -> Self { Clock }
//! #     fn update(&mut self, _: &mut Ctx<Self>, _: Event<()>) -> Redraw { Redraw::No }
//! #     fn render(&mut self, _: &Ctx<Self>, _: &SurfaceInfo, _: &mut Buffer, _: &mut Ui) {}
//! # }
//! #[test]
//! fn draws_at_any_size() {
//!     crate::widgets::kit::testing::Harness::<Clock>::new("{}").assert_any_size();
//! }
//! ```

use std::collections::BTreeSet;

use ratatui::buffer::Buffer;

use crate::widgets::kit::api::StateUpdate;
use crate::widgets::kit::ctx::Ctx;
use crate::widgets::kit::messages::{HostMsg, Input, WidgetMsg};
use crate::widgets::kit::runtime::{self, Runtime};
use crate::widgets::kit::surface::{SurfaceId, SurfaceInfo, SurfaceKind};
use crate::widgets::kit::widget::{Event, RashellWidget};

/// Sizes [`Harness::assert_any_size`] renders at, `(columns, rows)`.
pub const SIZES: [(u16, u16); 9] = [(0, 0), (1, 0), (0, 1), (1, 1), (2, 1), (5, 1), (40, 1), (300, 1), (40, 12)];

/// A widget running without the shell.
pub struct Harness<W: RashellWidget> {
    runtime: Runtime<W>,
    ctx: Ctx<W>,
    next_surface: u32,
}

impl<W: RashellWidget> Harness<W> {
    /// Creates the widget with `params` (JSON).
    pub fn new(params: &str) -> Self {
        let (runtime, ctx) = runtime::offline(params);
        Self { runtime, ctx, next_surface: 1 }
    }

    pub fn widget(&self) -> &W {
        &self.runtime.widget
    }

    /// The widget, to set up a test.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.runtime.widget
    }

    pub fn ctx(&mut self) -> &mut Ctx<W> {
        &mut self.ctx
    }

    /// Delivers a new value of a topic.
    pub fn state(&mut self, update: StateUpdate) -> &mut Self {
        self.runtime.host(&mut self.ctx, HostMsg::State(update), &mut BTreeSet::new());
        self
    }

    /// Delivers an event.
    pub fn event(&mut self, event: Event<W::Message>) -> &mut Self {
        self.runtime.update(&mut self.ctx, event, &mut BTreeSet::new());
        self
    }

    /// Asks a launcher provider for results.
    pub fn query(&mut self, text: &str) -> Vec<crate::widgets::kit::launcher::Item> {
        let query = crate::widgets::kit::launcher::Query { id: 1, text: text.into() };
        self.runtime.widget.query(&mut self.ctx, &query)
    }

    /// Chooses an item of a launcher provider.
    pub fn choose(&mut self, item: &str, action: &str) -> &mut Self {
        self.runtime.widget.activate(&mut self.ctx, item, action);
        self
    }

    /// Opens a surface.
    pub fn open(&mut self, kind: SurfaceKind, max: (u16, u16)) -> SurfaceId {
        let id = SurfaceId(self.next_surface);
        self.next_surface += 1;
        self.runtime.host(&mut self.ctx, HostMsg::SurfaceOpened(SurfaceInfo { id, kind, max }), &mut BTreeSet::new());
        id
    }

    /// Delivers input on a surface (after rendering it, so hits are known).
    pub fn input(&mut self, surface: SurfaceId, input: Input) -> &mut Self {
        self.runtime.host(&mut self.ctx, HostMsg::Input { surface, input }, &mut BTreeSet::new());
        self
    }

    /// Renders a surface.
    pub fn render(&mut self, surface: SurfaceId) -> Buffer {
        self.runtime.render(&mut self.ctx, surface).expect("no such surface")
    }

    /// Opens a bar surface with room for `max` and renders it.
    pub fn render_bar(&mut self, max: (u16, u16)) -> Buffer {
        let id = self.open(SurfaceKind::bar(None), max);
        let buf = self.render(id);
        assert!(buf.area.width <= max.0 && buf.area.height <= max.1, "{:?} is larger than {max:?}", buf.area);
        buf
    }

    /// What the widget sent since the last call: subscriptions, popups it
    /// opened, logs (actions fail offline and are not recorded).
    pub fn take_sent(&mut self) -> Vec<WidgetMsg> {
        std::mem::take(&mut self.ctx.recorded)
    }

    /// Opens the popups the widget asked for (as the shell would), returns their ids.
    pub fn open_requested_popups(&mut self) -> Vec<SurfaceId> {
        let requested: Vec<_> = self
            .take_sent()
            .into_iter()
            .filter_map(|m| match m {
                WidgetMsg::OpenPopup { parent, spec } => Some((parent, spec)),
                _ => None,
            })
            .collect();
        requested.into_iter().map(|(parent, spec)| self.open(SurfaceKind::Popup { parent, output: None }, spec.size)).collect()
    }

    /// Renders a popup surface at many sizes; panics if drawing does.
    pub fn assert_popup_any_size(&mut self) -> &mut Self {
        for max in [(0, 0), (1, 1), (3, 2), (10, 4), (24, 11), (60, 24), (120, 40)] {
            let id = self.open(SurfaceKind::Popup { parent: None, output: None }, max);
            let buf = self.render(id);
            assert!(buf.area.width <= max.0 && buf.area.height <= max.1, "{:?} is larger than {max:?}", buf.area);
        }
        self
    }

    /// Renders a desktop surface at many sizes; panics if drawing does.
    pub fn assert_desktop_any_size(&mut self) -> &mut Self {
        for max in [(0, 0), (1, 1), (4, 2), (20, 6), (40, 12), (120, 40)] {
            let id = self.open(SurfaceKind::Desktop { output: None, name: "test".into() }, max);
            let buf = self.render(id);
            assert!(buf.area.width <= max.0 && buf.area.height <= max.1, "{:?} is larger than {max:?}", buf.area);
        }
        self
    }

    /// Renders a bar surface at every size in [`SIZES`], in vertical bars
    /// and peeking too; panics if drawing does.
    pub fn assert_any_size(&mut self) -> &mut Self {
        for max in SIZES {
            self.render_bar(max);
            for (vertical, peek, max) in [(true, false, (max.1.max(3), max.0)), (false, true, max), (true, true, (4, max.0))] {
                let id = self.open(SurfaceKind::Bar { output: None, vertical, peek }, max);
                let buf = self.render(id);
                assert!(buf.area.width <= max.0 && buf.area.height <= max.1, "{:?} is larger than {max:?}", buf.area);
            }
        }
        self
    }
}

/// The text of a buffer's rows, to assert on.
pub fn text(buf: &Buffer) -> Vec<String> {
    let area = buf.area;
    (area.top()..area.bottom()).map(|y| (area.left()..area.right()).map(|x| buf[(x, y)].symbol()).collect()).collect()
}
