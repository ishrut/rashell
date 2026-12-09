//! The widget's event loop.

use std::collections::{BTreeSet, HashMap};
use std::os::fd::FromRawFd;
use std::os::unix::net::UnixStream;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};

use crate::api::API_VERSION;
use crate::cells;
use crate::ctx::{Ctx, Incoming};
use crate::proto::{self, HostMsg, Input, WidgetMsg};
use crate::surface::{SurfaceId, SurfaceInfo};
use crate::ui::Ui;
use crate::widget::{Event, RashellWidget, Redraw};

/// Runs a widget until the shell closes it. Call it from `main`:
///
/// ```no_run
/// # use rashell_widget::prelude::*;
/// # struct MyWidget;
/// # impl RashellWidget for MyWidget {
/// #     type Message = ();
/// #     fn new(_: &mut Ctx<Self>) -> Self { MyWidget }
/// #     fn update(&mut self, _: &mut Ctx<Self>, _: Event<()>) -> Redraw { Redraw::No }
/// #     fn render(&mut self, _: &Ctx<Self>, _: &SurfaceInfo, _: &mut Buffer, _: &mut Ui) {}
/// # }
/// fn main() {
///     rashell_widget::run::<MyWidget>();
/// }
/// ```
///
/// The process exits with an error when it wasn't started by the shell. Try
/// a widget with `rashell widget run <file>`.
pub fn run<W: RashellWidget>() {
    if let Err(e) = try_run::<W>() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn try_run<W: RashellWidget>() -> Result<(), String> {
    let fd: i32 = std::env::var(proto::FD_ENV)
        .ok()
        .and_then(|v| v.parse().ok())
        .ok_or("this is a rashell widget, start it with `rashell widget run <file>`")?;
    // SAFETY: the shell passes us this socket and nothing else owns it
    let stream = unsafe { UnixStream::from_raw_fd(fd) };
    let mut reader = stream.try_clone().map_err(|e| e.to_string())?;

    let (tx, rx) = mpsc::channel();
    let reader_tx = tx.clone();
    std::thread::Builder::new()
        .name("rashell-reader".into())
        .spawn(move || {
            loop {
                match proto::read_frame(&mut reader) {
                    Ok(Some(bytes)) => match proto::decode::<HostMsg>(&bytes) {
                        Ok(msg) => {
                            if reader_tx.send(Incoming::Host(msg)).is_err() {
                                return;
                            }
                        }
                        // newer shell: a message this SDK doesn't know
                        Err(_) => continue,
                    },
                    Ok(None) | Err(_) => {
                        let _ = reader_tx.send(Incoming::Closed);
                        return;
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let (name, params, theme) = match rx.recv() {
        Ok(Incoming::Host(HostMsg::Hello { api, name, params, theme })) => {
            if api != API_VERSION {
                return Err(format!("the shell speaks widget API {api}, this widget was built for {API_VERSION}"));
            }
            (name, params, theme)
        }
        _ => return Err("the shell didn't say hello".into()),
    };
    let mut ctx: Ctx<W> = Ctx::new(name, params, theme, Some(Box::new(stream)), tx, rx);
    ctx.send(&WidgetMsg::Ready { api: API_VERSION });
    let widget = W::new(&mut ctx);
    Runtime { widget, surfaces: HashMap::new() }.run(&mut ctx);
    Ok(())
}

/// What the runtime keeps per surface.
#[derive(Default)]
struct SurfaceState {
    /// The last frame sent.
    sent: Option<Buffer>,
    hits: Vec<(Rect, u64)>,
    hover: Option<Position>,
}

pub(crate) struct Runtime<W: RashellWidget> {
    pub widget: W,
    surfaces: HashMap<SurfaceId, SurfaceState>,
}

impl<W: RashellWidget> Runtime<W> {
    pub fn new(widget: W) -> Self {
        Self { widget, surfaces: HashMap::new() }
    }

    fn run(&mut self, ctx: &mut Ctx<W>) {
        loop {
            let timeout = ctx
                .timers
                .iter()
                .map(|t| t.next)
                .min()
                .map_or(Duration::from_secs(3600), |next| next.saturating_duration_since(Instant::now()));
            let mut dirty = BTreeSet::new();
            let mut incoming = ctx.recv_timeout(timeout);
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
                ctx.send(&WidgetMsg::Results { query: query.id, items });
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
                self.update(ctx, Event::Reply { request: crate::ctx::RequestId(id), result }, dirty)
            }
            // stray replies (timed out requests) and repeated hellos
            HostMsg::Reply { .. } | HostMsg::Hello { .. } | HostMsg::Shutdown => {}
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

    /// Draws a surface and sends the cells that changed.
    pub fn render(&mut self, ctx: &mut Ctx<W>, id: SurfaceId) -> Option<Buffer> {
        let info = ctx.surfaces.get(&id)?.clone();
        let state = self.surfaces.entry(id).or_default();
        let buf = draw(&mut self.widget, ctx, &info, state.hover, &mut state.hits);
        let resized = state.sent.as_ref().is_none_or(|sent| sent.area != buf.area);
        let runs = cells::diff(state.sent.as_ref(), &buf);
        if resized || !runs.is_empty() {
            let (width, height) = (buf.area.width, buf.area.height);
            ctx.send(&WidgetMsg::Frame { surface: id, width, height, runs });
        }
        state.sent = Some(buf.clone());
        Some(buf)
    }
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
        && let crate::SurfaceKind::Bar { peek, .. } = &mut info.kind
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

/// For [`crate::testing`]: a runtime without a shell.
pub(crate) fn offline<W: RashellWidget>(params: &str) -> (Runtime<W>, Ctx<W>) {
    let (tx, rx) = mpsc::channel();
    let mut ctx = Ctx::new("test".into(), params.into(), Default::default(), None, tx, rx);
    ctx.offline = true;
    let widget = W::new(&mut ctx);
    (Runtime::new(widget), ctx)
}
