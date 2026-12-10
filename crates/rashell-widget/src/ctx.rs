//! [`Ctx`]: what a widget can ask of the shell.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::Write;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;

use crate::api::{Action, Reply, StateUpdate, Topic, TopicKind};
use crate::proto::{self, HostMsg, Level, WidgetMsg};
use crate::surface::{PopupSpec, SurfaceId, SurfaceInfo};
use crate::theme::Theme;
use crate::widget::RashellWidget;

/// How long [`Ctx::act`] waits for the shell's answer.
const ACTION_TIMEOUT: Duration = Duration::from_secs(10);

/// What the widget's loop receives.
// messages wait in a channel one at a time: their size doesn't matter
#[allow(clippy::large_enum_variant)]
pub(crate) enum Incoming<M> {
    Host(HostMsg),
    Message(M),
    /// The shell closed the connection.
    Closed,
}

/// Identifies a request made with [`Ctx::request`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RequestId(pub u64);

/// Identifies a timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(pub u64);

#[derive(Debug, Clone)]
pub(crate) struct Timer {
    pub id: TimerId,
    pub next: Instant,
    pub every: Option<Duration>,
}

/// Sends [`Event::Message`](crate::Event::Message)s to the widget from
/// other threads. Cheap to clone.
pub struct MessageSender<M>(Sender<Incoming<M>>);

impl<M> Clone for MessageSender<M> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<M: Send + 'static> MessageSender<M> {
    /// Sends a message, `false` once the widget stopped.
    pub fn send(&self, message: M) -> bool {
        self.0.send(Incoming::Message(message)).is_ok()
    }
}

/// The widget's connection to the shell: state, actions, timers, params,
/// theme and surfaces.
pub struct Ctx<W: RashellWidget> {
    name: String,
    params: String,
    theme: Theme,
    state: HashMap<TopicKind, StateUpdate>,
    pub(crate) surfaces: BTreeMap<SurfaceId, SurfaceInfo>,
    out: Option<Box<dyn Write + Send>>,
    tx: Sender<Incoming<W::Message>>,
    rx: Receiver<Incoming<W::Message>>,
    /// Messages received while waiting for a reply, handled next.
    pub(crate) backlog: VecDeque<Incoming<W::Message>>,
    next_request: u64,
    pub(crate) timers: Vec<Timer>,
    next_timer: u64,
    /// The surface whose input is being handled.
    pub(crate) current_surface: Option<SurfaceId>,
    pub(crate) redraw: bool,
    /// Messages sent without a shell, for [`crate::testing`].
    pub(crate) recorded: Vec<WidgetMsg>,
    /// Requests answered with [`Event::Reply`](crate::Event::Reply).
    pub(crate) pending: std::collections::HashSet<u64>,
    /// Runs without a shell (tests): sent messages are recorded.
    pub(crate) offline: bool,
    /// Loaded images by source, with whether they are ready.
    pub(crate) images: HashMap<crate::image::ImageSource, (crate::image::ImageId, Option<bool>)>,
    next_image: u32,
}

impl<W: RashellWidget> Ctx<W> {
    pub(crate) fn new(
        name: String,
        params: String,
        theme: Theme,
        out: Option<Box<dyn Write + Send>>,
        tx: Sender<Incoming<W::Message>>,
        rx: Receiver<Incoming<W::Message>>,
    ) -> Self {
        Self {
            name,
            params,
            theme,
            state: HashMap::new(),
            surfaces: BTreeMap::new(),
            out,
            tx,
            rx,
            backlog: VecDeque::new(),
            next_request: 1,
            timers: Vec::new(),
            next_timer: 1,
            current_surface: None,
            redraw: false,
            recorded: Vec::new(),
            pending: std::collections::HashSet::new(),
            offline: false,
            images: HashMap::new(),
            next_image: 1,
        }
    }

    pub(crate) fn send(&mut self, msg: &WidgetMsg) {
        if self.offline {
            self.recorded.push(msg.clone());
            return;
        }
        if let Some(out) = &mut self.out
            && proto::write(out, msg).is_err()
        {
            // the shell is gone, the read side notices and stops the loop
            self.out = None;
        }
    }

    pub(crate) fn recv_timeout(&mut self, timeout: Duration) -> Option<Incoming<W::Message>> {
        if let Some(incoming) = self.backlog.pop_front() {
            return Some(incoming);
        }
        match self.rx.recv_timeout(timeout) {
            Ok(incoming) => Some(incoming),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => Some(Incoming::Closed),
        }
    }

    pub(crate) fn set_state(&mut self, update: StateUpdate) {
        self.state.insert(update.kind(), update);
    }

    pub(crate) fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub(crate) fn set_params(&mut self, params: String) {
        self.params = params;
    }

    /// The widget's name in the shell's configuration.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The widget's params: the defaults of its `rashell` block, overridden
    /// by `[widgets.<name>]` in the shell's configuration.
    ///
    /// ```no_run
    /// # use rashell_widget::prelude::*;
    /// #[derive(Deserialize)]
    /// struct Params {
    ///     #[serde(default = "default_format")]
    ///     format: String,
    /// }
    /// fn default_format() -> String { "%H:%M".into() }
    /// # fn f<W: RashellWidget>(ctx: &Ctx<W>) {
    /// let params: Params = ctx.params().unwrap_or_else(|_| Params { format: default_format() });
    /// # }
    /// ```
    pub fn params<P: DeserializeOwned>(&self) -> Result<P, String> {
        serde_json::from_str(&self.params).map_err(|e| format!("invalid params for `{}`: {e}", self.name))
    }

    /// The shell's colors and icons.
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// The open surfaces.
    pub fn surfaces(&self) -> impl Iterator<Item = &SurfaceInfo> {
        self.surfaces.values()
    }

    pub fn surface(&self, id: SurfaceId) -> Option<&SurfaceInfo> {
        self.surfaces.get(&id)
    }

    /// The open popups.
    pub fn popups(&self) -> impl Iterator<Item = &SurfaceInfo> {
        self.surfaces.values().filter(|s| s.is_popup())
    }

    /// Opens a popup. It arrives as [`Event::SurfaceOpened`](crate::Event::SurfaceOpened)
    /// of a [`SurfaceKind::Popup`](crate::SurfaceKind::Popup). While handling
    /// input on a bar surface the popup opens under that slot. The shell
    /// shows one popup at a time: opening one closes the others.
    pub fn open_popup(&mut self, spec: PopupSpec) {
        let parent = self.current_surface.filter(|s| self.surfaces.get(s).is_some_and(|i| !i.is_popup()));
        self.send(&WidgetMsg::OpenPopup { parent, spec });
    }

    /// Closes a popup.
    pub fn close_popup(&mut self, popup: SurfaceId) {
        self.send(&WidgetMsg::ClosePopup(popup));
    }

    /// Closes the widget's popups if one is open, otherwise opens `spec`:
    /// what a click on a bar widget usually does.
    pub fn toggle_popup(&mut self, spec: PopupSpec) {
        let open: Vec<SurfaceId> = self.popups().map(|p| p.id).collect();
        if open.is_empty() {
            self.open_popup(spec);
        } else {
            for id in open {
                self.close_popup(id);
            }
        }
    }

    /// Starts receiving a topic, see [`state`](Self::state).
    pub fn subscribe<T: Topic>(&mut self) {
        self.send(&WidgetMsg::Subscribe(T::KIND));
    }

    pub fn unsubscribe<T: Topic>(&mut self) {
        self.state.remove(&T::KIND);
        self.send(&WidgetMsg::Unsubscribe(T::KIND));
    }

    /// The latest value of a subscribed topic, `None` until the shell sent it.
    pub fn state<T: Topic>(&self) -> Option<&T> {
        self.state.get(&T::KIND).and_then(T::from_update)
    }

    /// Asks the shell to do something and waits for the answer.
    pub fn act(&mut self, action: impl Into<Action>) -> Result<Reply, String> {
        if self.out.is_none() {
            return Err("not connected to the shell".into());
        }
        let id = self.next_request;
        self.next_request += 1;
        let surface = self.current_surface;
        self.send(&WidgetMsg::Request { id, surface, action: action.into() });
        let deadline = Instant::now() + ACTION_TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("the shell didn't answer".into());
            }
            match self.rx.recv_timeout(left) {
                Ok(Incoming::Host(HostMsg::Reply { id: reply, result })) if reply == id => return result,
                Ok(other) => self.backlog.push_back(other),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Err("the shell is gone".into()),
            }
        }
    }

    /// Asks the shell to do something without waiting: the answer comes as
    /// [`Event::Reply`](crate::Event::Reply) with the returned id. For
    /// actions that take a while, like connecting to a network.
    pub fn request(&mut self, action: impl Into<Action>) -> RequestId {
        let id = self.next_request;
        self.next_request += 1;
        self.pending.insert(id);
        let surface = self.current_surface;
        self.send(&WidgetMsg::Request { id, surface, action: action.into() });
        RequestId(id)
    }

    /// Loads an image, once per source: the same source gives the same id.
    /// [`Event::ImageLoaded`](crate::Event::ImageLoaded) tells when it can be
    /// shown with [`Ui::image`](crate::Ui::image); until then (and when it
    /// fails) draw something else, see [`image_ready`](Self::image_ready).
    pub fn load_image(&mut self, source: crate::image::ImageSource) -> crate::image::ImageId {
        if let Some((id, _)) = self.images.get(&source) {
            return *id;
        }
        let id = crate::image::ImageId(self.next_image);
        self.next_image = (self.next_image + 1) % 0xFF_FFFF;
        self.images.insert(source.clone(), (id, None));
        self.send(&WidgetMsg::LoadImage { id, source });
        id
    }

    /// `Some(true)` once an image can be shown, `Some(false)` if it failed,
    /// `None` while loading.
    pub fn image_ready(&self, id: crate::image::ImageId) -> Option<bool> {
        self.images.values().find(|(i, _)| *i == id).and_then(|(_, ready)| *ready)
    }

    /// The id of an icon loaded with `ImageSource::Icon` for an app id's
    /// icon, see [`crate::desktop::icon_for_app_id`].
    pub fn images_for(&self, app_id: &str) -> Option<crate::image::ImageId> {
        let source = crate::image::ImageSource::Icon(crate::desktop::icon_for_app_id(app_id));
        self.images.get(&source).map(|(id, _)| *id)
    }

    /// The id of an image loaded from `source`, if it was.
    pub fn images_for_source(&self, source: &crate::image::ImageSource) -> Option<crate::image::ImageId> {
        self.images.get(source).map(|(id, _)| *id)
    }

    /// Frees an image.
    pub fn drop_image(&mut self, id: crate::image::ImageId) {
        self.images.retain(|_, (i, _)| *i != id);
        self.send(&WidgetMsg::DropImage(id));
    }

    pub(crate) fn image_loaded(&mut self, id: crate::image::ImageId, ok: bool) {
        if let Some((_, ready)) = self.images.values_mut().find(|(i, _)| *i == id) {
            *ready = Some(ok);
        }
    }

    /// Launcher providers: sends (more) results for a query after
    /// [`RashellWidget::query`](crate::RashellWidget::query) returned.
    pub fn results(&mut self, query: u64, items: Vec<crate::launcher::Item>) {
        self.send(&WidgetMsg::Results { query, items });
    }

    /// A directory for the widget's own files (history, caches), created
    /// on first use: `$XDG_STATE_HOME/rashell/widgets/<name>`.
    pub fn data_dir(&self) -> std::path::PathBuf {
        let dir = std::env::var_os("RASHELL_WIDGET_DATA").map(std::path::PathBuf::from).unwrap_or_else(|| {
            let base = std::env::var_os("XDG_STATE_HOME")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state"));
            base.join("rashell/widgets").join(&self.name)
        });
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    /// Like [`act`](Self::act), logging a failure instead of returning it.
    pub fn act_or_log(&mut self, action: impl Into<Action>) {
        if let Err(e) = self.act(action) {
            self.log(Level::Warn, e);
        }
    }

    /// A timer firing every `interval`, aligned to the wall clock: a timer
    /// of one second fires when the second changes, one of a minute when
    /// the minute does.
    pub fn every(&mut self, interval: Duration) -> TimerId {
        let interval = interval.max(Duration::from_millis(10));
        let since_epoch = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let into = Duration::from_nanos((since_epoch.as_nanos() % interval.as_nanos()) as u64);
        self.add_timer(Instant::now() + (interval - into), Some(interval))
    }

    /// A timer firing once, after `delay`.
    pub fn after(&mut self, delay: Duration) -> TimerId {
        self.add_timer(Instant::now() + delay, None)
    }

    pub fn cancel(&mut self, timer: TimerId) {
        self.timers.retain(|t| t.id != timer);
    }

    fn add_timer(&mut self, next: Instant, every: Option<Duration>) -> TimerId {
        let id = TimerId(self.next_timer);
        self.next_timer += 1;
        self.timers.push(Timer { id, next, every });
        id
    }

    /// A handle for the widget's own threads to send it messages.
    pub fn sender(&self) -> MessageSender<W::Message> {
        MessageSender(self.tx.clone())
    }

    /// Asks for every surface to be drawn again after this event.
    pub fn redraw(&mut self) {
        self.redraw = true;
    }

    /// Logs a line in the shell's log, tagged with the widget's name.
    /// (Anything printed to stdout or stderr is logged too.)
    pub fn log(&mut self, level: Level, text: impl Into<String>) {
        self.send(&WidgetMsg::Log { level, text: text.into() });
    }
}
