//! A widget's event loop, on its own thread.
//!
//! [`start`] spawns the thread: it creates the widget, then handles the
//! shell's messages, timers and the widget's own messages, drawing the
//! surfaces that changed after each batch. A panic ends the thread only;
//! the host sees it when joining and restarts the widget.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};

use crate::widgets::kit::cells;
use crate::widgets::kit::ctx::{Ctx, Incoming, Link};
use crate::widgets::kit::messages::{HostMsg, Input, WidgetMsg};
use crate::widgets::kit::surface::{SurfaceId, SurfaceInfo};
use crate::widgets::kit::theme::Theme;
use crate::widgets::kit::ui::Ui;
use crate::widgets::kit::widget::{Event, RashellWidget, Redraw};

/// What a widget starts with.
pub struct Setup {
    pub name: String,
    /// The params as JSON.
    pub params: String,
    pub theme: Theme,
    pub link: Arc<dyn Link>,
}

/// A started widget, as the host sees it.
pub struct Started {
    /// Delivers a message to the widget; `false` once its thread ended.
    pub send: Box<dyn Fn(HostMsg) -> bool + Send + Sync>,
    pub thread: JoinHandle<()>,
    /// When the widget started handling its current event (milliseconds
    /// since the epoch), 0 while it waits: the host's watchdog reads it.
    pub busy: Arc<AtomicU64>,
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(1)
}

/// Starts widget `W` on its own thread.
pub fn start<W: RashellWidget>(setup: Setup) -> Result<Started, String> {
    let (tx, rx) = mpsc::channel::<Incoming<W::Message>>();
    let busy = Arc::new(AtomicU64::new(0));
    let (thread_tx, thread_busy) = (tx.clone(), busy.clone());
    let thread = std::thread::Builder::new()
        .name(format!("widget:{}", setup.name))
        .spawn(move || {
            let mut ctx: Ctx<W> = Ctx::new(setup.name, setup.params, setup.theme, Some(setup.link), thread_tx, rx);
            ctx.send(WidgetMsg::Ready);
            thread_busy.store(now_ms(), Ordering::Relaxed);
            let widget = W::new(&mut ctx);
            thread_busy.store(0, Ordering::Relaxed);
            Runtime { busy: Some(thread_busy), ..Runtime::new(widget) }.run(&mut ctx);
        })
        .map_err(|e| e.to_string())?;
    let send = Box::new(move |msg| tx.send(Incoming::Host(msg)).is_ok());
    Ok(Started { send, thread, busy })
}

/// What the runtime keeps per surface.
#[derive(Default)]
struct SurfaceState {
    /// The last frame sent.
    sent: Option<Buffer>,
    hits: Vec<(Rect, u64)>,
    hover: Option<Position>,
}

/// Images not drawn for this long are released, and loaded again (under
/// the same id) when a frame draws them: old album art, previews of a
/// closed popup and the like don't stay in memory.
const RELEASE_AFTER: Duration = Duration::from_secs(20);

pub(crate) struct Runtime<W: RashellWidget> {
    pub widget: W,
    surfaces: HashMap<SurfaceId, SurfaceState>,
    /// See [`Started::busy`]; `None` in tests.
    busy: Option<Arc<AtomicU64>>,
    /// When each image was last drawn (or loaded), by id.
    image_seen: HashMap<u32, Instant>,
    /// Images released: the shell dropped them, the widget doesn't know.
    released: HashSet<u32>,
    release_after: Duration,
}

impl<W: RashellWidget> Runtime<W> {
    pub fn new(widget: W) -> Self {
        Self { widget, surfaces: HashMap::new(), busy: None, image_seen: HashMap::new(), released: HashSet::new(), release_after: RELEASE_AFTER }
    }

    /// Notes the images a frame draws, and loads those released again.
    fn images_drawn(&mut self, ctx: &mut Ctx<W>, buf: &Buffer) {
        let now = Instant::now();
        for id in drawn(buf) {
            self.image_seen.insert(id, now);
            if self.released.remove(&id)
                && let Some(source) = ctx.images.iter().find(|(_, (i, _))| i.0 == id).map(|(s, _)| s.clone())
            {
                ctx.send(WidgetMsg::LoadImage { id: crate::widgets::kit::image::ImageId(id), source });
            }
        }
    }

    /// Releases the loaded images no frame drew lately; those in the
    /// frames on screen are in use, even when nothing was redrawn.
    fn release_images(&mut self, ctx: &mut Ctx<W>) {
        let now = Instant::now();
        for id in self.surfaces.values().filter_map(|s| s.sent.as_ref()).flat_map(drawn) {
            self.image_seen.insert(id, now);
        }
        let loaded: Vec<u32> = ctx.images.values().filter(|(_, ready)| *ready == Some(true)).map(|(id, _)| id.0).collect();
        // forgotten images (dropped by the widget) leave the bookkeeping
        self.image_seen.retain(|id, _| loaded.contains(id));
        self.released.retain(|id| loaded.contains(id));
        for id in loaded {
            if self.released.contains(&id) {
                continue;
            }
            let seen = *self.image_seen.entry(id).or_insert(now);
            if now.duration_since(seen) >= self.release_after {
                self.released.insert(id);
                ctx.send(WidgetMsg::DropImage(crate::widgets::kit::image::ImageId(id)));
            }
        }
    }

    fn set_busy(&self, busy: bool) {
        if let Some(flag) = &self.busy {
            flag.store(if busy { now_ms() } else { 0 }, Ordering::Relaxed);
        }
    }

    fn run(&mut self, ctx: &mut Ctx<W>) {
        loop {
            let timeout = ctx
                .timers
                .iter()
                .map(|t| t.next)
                .min()
                .map_or(Duration::from_secs(3600), |next| next.saturating_duration_since(Instant::now()));
            // images held: wake up now and then to release the unused ones
            let holding = ctx.images.values().any(|(id, ready)| *ready == Some(true) && !self.released.contains(&id.0));
            let timeout = if holding { timeout.min(self.release_after / 2) } else { timeout };
            let mut dirty = BTreeSet::new();
            let mut incoming = ctx.recv_timeout(timeout);
            self.set_busy(true);
            // handle everything pending before drawing once
            while let Some(next) = incoming {
                match next {
                    Incoming::Closed | Incoming::Host(HostMsg::Shutdown) => return,
                    Incoming::Message(message) => self.update(ctx, Event::Message(message), &mut dirty),
                    Incoming::Host(msg) => self.host(ctx, msg, &mut dirty),
                }
                incoming = ctx.recv_timeout(Duration::ZERO);
            }
            self.fire_timers(ctx, &mut dirty);
            for id in dirty {
                self.render(ctx, id);
            }
            self.release_images(ctx);
            self.set_busy(false);
        }
    }

    fn fire_timers(&mut self, ctx: &mut Ctx<W>, dirty: &mut BTreeSet<SurfaceId>) {
        let now = Instant::now();
        let due: Vec<_> = ctx.timers.iter().filter(|t| t.next <= now).map(|t| t.id).collect();
        for id in due {
            if let Some(timer) = ctx.timers.iter_mut().find(|t| t.id == id) {
                match timer.every {
                    Some(every) => {
                        // skip missed ticks (suspend), stay aligned
                        while timer.next <= now {
                            timer.next += every;
                        }
                    }
                    None => ctx.cancel(id),
                }
            }
            self.update(ctx, Event::Timer(id), dirty);
        }
    }

    /// Handles a message of the shell, collecting the surfaces to draw.
    pub fn host(&mut self, ctx: &mut Ctx<W>, msg: HostMsg, dirty: &mut BTreeSet<SurfaceId>) {
        match msg {
            HostMsg::SurfaceOpened(info) => {
                let id = info.id;
                ctx.surfaces.insert(id, info);
                self.surfaces.insert(id, SurfaceState::default());
                dirty.insert(id);
                self.update(ctx, Event::SurfaceOpened(id), dirty);
            }
            HostMsg::SurfaceChanged(info) => {
                let id = info.id;
                ctx.surfaces.insert(id, info);
                dirty.insert(id);
                self.update(ctx, Event::SurfaceChanged(id), dirty);
            }
            HostMsg::SurfaceClosed(id) => {
                ctx.surfaces.remove(&id);
                self.surfaces.remove(&id);
                dirty.remove(&id);
                self.update(ctx, Event::SurfaceClosed(id), dirty);
            }
            HostMsg::State(update) => {
                let kind = update.kind();
                ctx.set_state(update);
                self.update(ctx, Event::State(kind), dirty);
            }
            HostMsg::Input { surface, input } => self.input(ctx, surface, input, dirty),
            HostMsg::Theme(theme) => {
                ctx.set_theme(theme);
                ctx.redraw = true;
                self.update(ctx, Event::Theme, dirty);
            }
            HostMsg::Params(params) => {
                ctx.set_params(params);
                self.update(ctx, Event::Params, dirty);
            }
            HostMsg::External(text) => self.update(ctx, Event::External(text), dirty),
            HostMsg::Activate { output } => self.update(ctx, Event::Activate { output }, dirty),
            HostMsg::ImageLoaded { id, ok } => {
                ctx.image_loaded(id, ok);
                // a loaded image usually changes what is drawn
                dirty.extend(ctx.surfaces.keys().copied());
                self.update(ctx, Event::ImageLoaded { id, ok }, dirty);
            }
            HostMsg::Query(query) => {
                let items = self.widget.query(ctx, &query);
                ctx.send(WidgetMsg::Results { query: query.id, items });
                if std::mem::take(&mut ctx.redraw) {
                    dirty.extend(ctx.surfaces.keys().copied());
                }
            }
            HostMsg::Choose { item, action } => {
                self.widget.activate(ctx, &item, &action);
                if std::mem::take(&mut ctx.redraw) {
                    dirty.extend(ctx.surfaces.keys().copied());
                }
            }
            HostMsg::Reply { id, result } if ctx.pending.remove(&id) => {
                self.update(ctx, Event::Reply { request: crate::widgets::kit::ctx::RequestId(id), result }, dirty)
            }
            // stray replies
            HostMsg::Reply { .. } | HostMsg::Shutdown => {}
        }
    }

    fn input(&mut self, ctx: &mut Ctx<W>, surface: SurfaceId, input: Input, dirty: &mut BTreeSet<SurfaceId>) {
        let Some(state) = self.surfaces.get_mut(&surface) else { return };
        let hit = |state: &SurfaceState, pos: Position| state.hits.iter().rev().find(|(r, _)| r.contains(pos)).map(|(_, id)| *id);
        let event = match input {
            Input::Click { x, y, button } => {
                let pos = Position::new(x, y);
                Event::Click { surface, pos, button, hit: hit(state, pos) }
            }
            Input::Scroll { x, y, steps } => {
                let pos = Position::new(x, y);
                Event::Scroll { surface, pos, steps, hit: hit(state, pos) }
            }
            Input::Hover(pos) => {
                let pos = pos.map(|(x, y)| Position::new(x, y));
                state.hover = pos;
                // hover styles follow the pointer without the widget's help
                dirty.insert(surface);
                Event::Hover { surface, pos, hit: pos.and_then(|p| hit(state, p)) }
            }
            Input::Key(key) => Event::Key { surface, key },
        };
        ctx.current_surface = Some(surface);
        self.update(ctx, event, dirty);
        ctx.current_surface = None;
    }

    pub fn update(&mut self, ctx: &mut Ctx<W>, event: Event<W::Message>, dirty: &mut BTreeSet<SurfaceId>) {
        let redraw = self.widget.update(ctx, event);
        if redraw == Redraw::Yes || std::mem::take(&mut ctx.redraw) {
            dirty.extend(ctx.surfaces.keys().copied());
        }
    }

    /// Draws a surface and hands it to the shell when it changed.
    pub fn render(&mut self, ctx: &mut Ctx<W>, id: SurfaceId) -> Option<Buffer> {
        let info = ctx.surfaces.get(&id)?.clone();
        let state = self.surfaces.entry(id).or_default();
        let buf = draw(&mut self.widget, ctx, &info, state.hover, &mut state.hits);
        if state.sent.as_ref() != Some(&buf) {
            state.sent = Some(buf.clone());
            ctx.send(WidgetMsg::Frame { surface: id, buffer: buf.clone() });
        }
        self.images_drawn(ctx, &buf);
        Some(buf)
    }
}

/// The ids of the images a frame draws.
fn drawn(buf: &Buffer) -> HashSet<u32> {
    use crate::widgets::kit::image::{decode_block_placeholder, decode_placeholder, placeholder_id};
    buf.content()
        .iter()
        .filter(|cell| decode_placeholder(cell.symbol()).is_some() || decode_block_placeholder(cell.symbol()).is_some())
        .filter_map(|cell| placeholder_id(cell.fg))
        .collect()
}

/// Renders `info` at the size the widget asks for, within the surface's maximum.
pub(crate) fn draw<W: RashellWidget>(
    widget: &mut W,
    ctx: &Ctx<W>,
    info: &SurfaceInfo,
    hover: Option<Position>,
    hits: &mut Vec<(Rect, u64)>,
) -> Buffer {
    // a peeking bar segment shows everything while hovered
    let mut info = info.clone();
    if hover.is_some()
        && let crate::widgets::kit::SurfaceKind::Bar { peek, .. } = &mut info.kind
    {
        *peek = false;
    }
    let info = &info;
    let (w, h) = widget.size(ctx, info);
    let (w, h) = (w.min(info.max.0), h.min(info.max.1));
    let mut buf = cells::empty(w, h);
    let mut ui = Ui::for_surface(*ctx.theme(), hover, info);
    widget.render(ctx, info, &mut buf, &mut ui);
    *hits = ui.into_hits();
    buf
}

/// For [`crate::widgets::kit::testing`]: a runtime without a shell.
#[cfg(test)]
pub(crate) fn offline<W: RashellWidget>(params: &str) -> (Runtime<W>, Ctx<W>) {
    let (tx, rx) = mpsc::channel();
    let mut ctx = Ctx::new("test".into(), params.into(), Default::default(), None, tx, rx);
    ctx.offline = true;
    let widget = W::new(&mut ctx);
    (Runtime::new(widget), ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::image::{ImageId, ImageSource};
    use crate::widgets::kit::prelude::*;

    /// Shows one picture while `show`.
    struct Picture {
        id: ImageId,
        show: bool,
    }

    impl RashellWidget for Picture {
        type Message = ();

        fn new(ctx: &mut Ctx<Self>) -> Self {
            Picture { id: ctx.load_image(ImageSource::File("/a.png".into())), show: true }
        }

        fn update(&mut self, _: &mut Ctx<Self>, _: Event<()>) -> Redraw {
            Redraw::Yes
        }

        fn render(&mut self, ctx: &Ctx<Self>, _: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
            if self.show && ctx.image_ready(self.id) == Some(true) {
                ui.image(buf, buf.area, self.id);
            }
        }
    }

    #[test]
    fn images_not_drawn_are_released_and_come_back() {
        let (mut runtime, mut ctx) = offline::<Picture>("{}");
        runtime.release_after = Duration::from_millis(40);
        let id = runtime.widget.id;
        runtime.host(&mut ctx, HostMsg::ImageLoaded { id, ok: true }, &mut BTreeSet::new());
        runtime.host(&mut ctx, HostMsg::SurfaceOpened(SurfaceInfo { id: SurfaceId(1), kind: SurfaceKind::bar(None), max: (4, 2) }), &mut BTreeSet::new());
        let image_msgs = |ctx: &mut Ctx<Picture>| -> Vec<String> {
            std::mem::take(&mut ctx.recorded).into_iter().filter(|m| matches!(m, WidgetMsg::LoadImage { .. } | WidgetMsg::DropImage(_))).map(|m| format!("{m:?}")).collect()
        };
        runtime.render(&mut ctx, SurfaceId(1));
        image_msgs(&mut ctx);
        // on screen: kept, even without a redraw
        std::thread::sleep(Duration::from_millis(60));
        runtime.release_images(&mut ctx);
        assert!(image_msgs(&mut ctx).is_empty());
        // no longer drawn: released once, the widget none the wiser
        runtime.widget.show = false;
        runtime.render(&mut ctx, SurfaceId(1));
        std::thread::sleep(Duration::from_millis(60));
        runtime.release_images(&mut ctx);
        runtime.release_images(&mut ctx);
        assert_eq!(image_msgs(&mut ctx), [format!("{:?}", WidgetMsg::DropImage(id))]);
        assert_eq!(ctx.image_ready(id), Some(true));
        // drawn again: loaded again under the same id
        runtime.widget.show = true;
        runtime.render(&mut ctx, SurfaceId(1));
        let msgs = image_msgs(&mut ctx);
        assert!(msgs.len() == 1 && msgs[0].starts_with("LoadImage") && msgs[0].contains(&format!("{id:?}")), "{msgs:?}");
    }
}
