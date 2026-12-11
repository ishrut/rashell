//! Runs the widgets and connects them to the shell's surfaces.
//!
//! Each widget instance (by name) runs on its own thread, started when its
//! first surface opens and stopped [`IDLE`] after its last one closed (bars
//! come and go on every configuration reload, the widget survives them). A
//! supervisor thread per widget:
//!
//! - starts the widget's thread ([`runtime::start`]) with its params and the
//!   theme;
//! - pushes the topics it subscribed to as soon as they change (the
//!   services announce changes, see [`crate::services::Shared::wait_change`]),
//!   and new params or theme after a configuration reload;
//! - restarts it when it panics, with the daemon's crash backoff (1, 2, 4,
//!   8 s, given up after 5 failures in a minute until the configuration
//!   changes);
//! - marks it as not responding while it is stuck in its own code for more
//!   than [`HUNG`]: the bar keeps its last frame meanwhile.
//!
//! The widget reaches the shell through a [`Link`]: its messages (frames,
//! popups, images) and actions are handled on the widget's own thread, so
//! a slow one never blocks the bar.

use std::collections::hash_map::Entry as MapEntry;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ratatui::buffer::Buffer;
use serde_json::{Value, json};

use super::kit::api::{Action, Reply, StateUpdate, TopicKind};
use super::kit::launcher::{Item, Query};
use super::kit::messages::{HostMsg, Input, Level, WidgetMsg};
use super::kit::runtime::{self, Setup};
use super::kit::{Link, PopupSpec, SurfaceId, SurfaceInfo, SurfaceKind, Theme, cells};
use super::state::{self, Topics};
use super::{Entry, Source, WIDGETS, params};
use crate::core::bus::Bus;
use crate::core::config::Config;
use crate::core::daemon::{CRASH_LIMIT, Crashes};
use crate::popup::Place;
use crate::services::Services;

/// A widget without surfaces is stopped after this long.
const IDLE: Duration = Duration::from_secs(30);
/// A widget stuck in its own code this long is marked as not responding.
const HUNG: Duration = Duration::from_secs(5);
/// How often the supervisor looks at the widget's thread, the
/// configuration and the watchdog. State is pushed as soon as it changes.
const TICK: Duration = Duration::from_millis(250);
/// State without a change signal (lock key LEDs, the location) is pushed
/// at least this often.
const REFRESH: Duration = Duration::from_secs(1);
/// Lines of log kept per widget for `rashell msg widget log`.
const LOG_LINES: usize = 200;

/// What a widget is doing, shown in its bar slot until it draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Starting,
    Running,
    /// Busy in its own code for more than [`HUNG`]; its last frame stays.
    NotResponding,
    Failed(String),
}

impl Status {
    fn name(&self) -> &'static str {
        match self {
            Status::Starting => "starting",
            Status::Running => "running",
            Status::NotResponding => "not responding",
            Status::Failed(_) => "failed",
        }
    }
}

/// Runs the widgets of the shell (or of a preview). Cheap to clone.
#[derive(Clone)]
pub struct Host(Arc<HostInner>);

struct HostInner {
    bus: Bus,
    topics: Topics,
    /// The widgets it can run: [`WIDGETS`], or a test's.
    registry: &'static [Entry],
    widgets: Mutex<HashMap<String, Arc<Widget>>>,
    next_surface: AtomicU32,
    /// The popup shown, one at a time across widgets.
    popup: Mutex<Option<PopupWindow>>,
    /// Where launcher results go while the launcher is open.
    results: Mutex<Option<Sender<Results>>>,
}

/// Results of a launcher provider: `(provider, query id, items)`.
pub type Results = (String, u64, Vec<Item>);

/// A launcher provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Provider {
    pub name: String,
    pub prefix: Option<String>,
    pub global: bool,
}

/// A popup window showing a widget's popup surface.
struct PopupWindow {
    widget: String,
    surface: SurfaceId,
    close: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
}

/// A running widget, as the host reaches it.
struct Conn {
    send: Box<dyn Fn(HostMsg) -> bool + Send + Sync>,
    /// Set once the widget was created.
    ready: AtomicBool,
}

impl Conn {
    fn send(&self, msg: HostMsg) {
        let _ = (self.send)(msg);
    }
}

struct Widget {
    name: String,
    host: Weak<HostInner>,
    inner: Mutex<WidgetInner>,
}

#[derive(Default)]
struct WidgetInner {
    status: Option<Status>,
    conn: Option<Arc<Conn>>,
    /// The widget it runs (an instance may run another widget).
    runs: Option<&'static str>,
    surfaces: BTreeMap<SurfaceId, Arc<Surface>>,
    subscriptions: BTreeSet<TopicKind>,
    /// Last value of each topic sent to the current process.
    sent: HashMap<TopicKind, StateUpdate>,
    log: VecDeque<String>,
    idle_since: Option<Instant>,
    restart: bool,
    /// Decoded images by the widget's id.
    images: HashMap<u32, Arc<image::DynamicImage>>,
    /// `Activate` waiting for the widget to be ready, with its output.
    pending_activate: Option<Option<String>>,
    /// The latest launcher query, waiting for the widget to be ready.
    pending_query: Option<Query>,
}

impl Widget {
    fn lock(&self) -> MutexGuard<'_, WidgetInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn set_status(&self, status: Status) {
        if let Status::Failed(error) = &status {
            crate::core::log::warn!("widget {}: {}", self.name, error.lines().next().unwrap_or_default());
        }
        self.lock().status = Some(status);
    }

    fn log_line(&self, line: &str) {
        crate::core::log::debug!("widget {}: {line}", self.name);
        let mut inner = self.lock();
        if inner.log.len() >= LOG_LINES {
            inner.log.pop_front();
        }
        inner.log.push_back(line.to_string());
    }
}

/// An image made for some cells, and the color of its placeholders.
type SizedImage = (raclettui::widgets::image::Protocol, ratatui::style::Color);
use crate::images::HalfBlocks;

/// One surface of a widget: what it shows, and where.
struct Surface {
    info: Mutex<SurfaceInfo>,
    /// The cells as the widget sent them.
    raw: Mutex<Buffer>,
    /// The cells to show: `raw` with image placeholders pointing at the
    /// shell's images.
    frame: Mutex<Buffer>,
    /// Physical size of a cell where the surface is shown, for images.
    cell_size: Mutex<(u32, u32)>,
    /// Images sized for this surface: (widget image id, columns, rows) →
    /// the protocol and its placeholder color.
    protocols: Mutex<HashMap<(u32, u16, u16), SizedImage>>,
    /// Images as half-block cells, by id and size in cells.
    blocks: Mutex<HashMap<(u32, u16, u16), HalfBlocks>>,
    /// Where the surface is on screen, for popups opened from it.
    place: Mutex<Option<Place>>,
}

/// A surface opened by a part of the shell (a bar slot). Closing happens on drop.
pub struct SurfaceHandle {
    widget: Arc<Widget>,
    surface: Arc<Surface>,
    id: SurfaceId,
}

impl SurfaceHandle {
    pub fn name(&self) -> &str {
        &self.widget.name
    }

    pub fn status(&self) -> Status {
        self.widget.lock().status.clone().unwrap_or(Status::Starting)
    }

    /// Calls `f` with the widget's latest frame of this surface.
    pub fn frame<R>(&self, f: impl FnOnce(&Buffer) -> R) -> R {
        // an image a new window needed after its pixels were released:
        // made again from the widget's copy
        let lost = self.surface.protocols.lock().unwrap_or_else(|e| e.into_inner()).values().any(|(p, _)| p.is_lost());
        if lost {
            resolve_images(&self.widget, &self.surface);
        }
        f(&self.surface.frame.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Changes the room the surface has.
    pub fn set_max(&self, max: (u16, u16)) {
        let info = {
            let mut info = self.surface.info.lock().unwrap_or_else(|e| e.into_inner());
            if info.max == max {
                return;
            }
            info.max = max;
            info.clone()
        };
        self.send(HostMsg::SurfaceChanged(info));
    }

    /// The physical cell size of the window showing the surface, so images
    /// are scaled to its pixels.
    pub fn set_cell_size(&self, size: (u32, u32)) {
        let changed = {
            let mut current = self.surface.cell_size.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *current, size) != size
        };
        if changed {
            self.surface.protocols.lock().unwrap_or_else(|e| e.into_inner()).clear();
            resolve_images(&self.widget, &self.surface);
        }
    }

    /// Where the surface is on screen, for popups opened from it.
    pub fn set_place(&self, place: Place) {
        *self.surface.place.lock().unwrap_or_else(|e| e.into_inner()) = Some(place);
    }

    pub fn input(&self, input: Input) {
        self.send(HostMsg::Input { surface: self.id, input });
    }

    fn send(&self, msg: HostMsg) {
        let conn = self.widget.lock().conn.clone();
        if let Some(conn) = conn.filter(|c| c.ready.load(Ordering::Acquire)) {
            conn.send(msg);
        }
    }
}

impl Drop for SurfaceHandle {
    fn drop(&mut self) {
        let conn = {
            let mut inner = self.widget.lock();
            inner.surfaces.remove(&self.id);
            if inner.surfaces.is_empty() {
                inner.idle_since = Some(Instant::now());
            }
            inner.conn.clone()
        };
        if let Some(conn) = conn.filter(|c| c.ready.load(Ordering::Acquire)) {
            conn.send(HostMsg::SurfaceClosed(self.id));
        }
    }
}

impl Host {
    pub fn new(bus: Bus, services: Services) -> Self {
        Self::with_registry(bus, services, WIDGETS)
    }

    /// A host running the widgets of `registry` instead of [`WIDGETS`].
    pub fn with_registry(bus: Bus, services: Services, registry: &'static [Entry]) -> Self {
        Self(Arc::new(HostInner {
            topics: Topics::new(bus.clone(), services),
            bus,
            registry,
            widgets: Mutex::new(HashMap::new()),
            next_surface: AtomicU32::new(1),
            popup: Mutex::new(None),
            results: Mutex::new(None),
        }))
    }

    /// The launcher providers of the configuration, in order, with their
    /// `[launcher]` metadata. Names that aren't providers are skipped.
    pub fn providers(&self, config: &Config) -> Vec<Provider> {
        config
            .launcher
            .providers
            .iter()
            .filter_map(|name| {
                let source = self.0.source(name, config)?;
                let meta = source.entry.meta.launcher.as_ref()?;
                // `prefix` and `global` in `[widgets.<name>]` override the widget's
                let params = config.widgets.get(name).map(|w| &w.params);
                let prefix = match params.and_then(|p| p.get("prefix")) {
                    Some(toml::Value::String(p)) => Some(p.clone()).filter(|p| !p.is_empty()),
                    _ => meta.prefix.map(String::from),
                };
                let global = params.and_then(|p| p.get("global")).and_then(toml::Value::as_bool).or(meta.global).unwrap_or(prefix.is_none());
                Some(Provider { name: name.clone(), prefix, global })
            })
            .collect()
    }

    /// Sends launcher results to `tx` from now on (`None` to stop).
    pub fn set_results(&self, tx: Option<Sender<Results>>) {
        *self.0.results.lock().unwrap_or_else(|e| e.into_inner()) = tx;
    }

    /// Asks a provider for results, starting it if needed.
    pub fn query(&self, name: &str, id: u64, text: &str) {
        let widget = self.0.widget_or_start(name);
        let query = Query { id, text: text.to_string() };
        let conn = {
            let mut inner = widget.lock();
            // a provider stays alive while it is asked
            if inner.surfaces.is_empty() {
                inner.idle_since = Some(Instant::now());
            }
            let conn = inner.conn.clone().filter(|c| c.ready.load(Ordering::Acquire));
            if conn.is_none() {
                inner.pending_query = Some(query.clone());
            }
            conn
        };
        if let Some(conn) = conn {
            conn.send(HostMsg::Query(query));
        }
    }

    /// Runs an item of a provider.
    pub fn choose(&self, name: &str, item: &str, action: &str) {
        let conn = self.widget(name).ok().and_then(|w| w.lock().conn.clone());
        if let Some(conn) = conn.filter(|c| c.ready.load(Ordering::Acquire)) {
            conn.send(HostMsg::Choose { item: item.to_string(), action: action.to_string() });
        }
    }

    pub fn services(&self) -> &Services {
        self.0.topics.services()
    }

    /// Asks widget `name` to open its popup (`rashell popup <name>`),
    /// starting it if needed. A second request while its popup is open
    /// closes it, so a key binding toggles.
    pub fn activate(&self, name: &str, output: Option<String>) -> Result<(), String> {
        let config = self.0.bus.config().get();
        if self.0.source(name, &config).is_none() {
            return Err(format!("no widget named `{name}`"));
        }
        if let Some(open) = self.0.popup.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && open.widget == name
            && !open.done.load(Ordering::Acquire)
        {
            open.close.store(true, Ordering::Release);
            return Ok(());
        }
        let widget = self.0.widget_or_start(name);
        let conn = {
            let mut inner = widget.lock();
            let conn = inner.conn.clone().filter(|c| c.ready.load(Ordering::Acquire));
            if conn.is_none() {
                inner.pending_activate = Some(output.clone());
            }
            conn
        };
        if let Some(conn) = conn {
            conn.send(HostMsg::Activate { output });
        }
        Ok(())
    }

    /// Whether a popup is open.
    pub fn popup_open(&self) -> bool {
        self.0.popup.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|p| !p.done.load(Ordering::Acquire))
    }

    /// Closes the open popup.
    pub fn close_popup(&self) {
        if let Some(popup) = self.0.popup.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            popup.close.store(true, Ordering::Release);
        }
    }

    /// Whether `name` is a widget or an instance of one.
    pub fn exists(&self, name: &str, config: &Config) -> bool {
        self.0.source(name, config).is_some()
    }

    /// Opens a surface of widget `name`, starting the widget if needed.
    pub fn open(&self, name: &str, kind: SurfaceKind, max: (u16, u16)) -> SurfaceHandle {
        let id = SurfaceId(self.0.next_surface.fetch_add(1, Ordering::Relaxed));
        let info = SurfaceInfo { id, kind, max };
        let surface = Arc::new(Surface {
            info: Mutex::new(info.clone()),
            raw: Mutex::new(cells::empty(0, 0)),
            frame: Mutex::new(cells::empty(0, 0)),
            cell_size: Mutex::new((8, 16)),
            protocols: Mutex::new(HashMap::new()),
            blocks: Mutex::new(HashMap::new()),
            place: Mutex::new(None),
        });
        // under the map's lock, so an idle widget can't be removed in between
        let (widget, conn) = {
            let mut widgets = self.0.widgets.lock().unwrap_or_else(|e| e.into_inner());
            let widget = self.0.widget_locked(&mut widgets, name);
            let mut inner = widget.lock();
            inner.surfaces.insert(id, surface.clone());
            inner.idle_since = None;
            let conn = inner.conn.clone();
            drop(inner);
            (widget, conn)
        };
        if let Some(conn) = conn.filter(|c| c.ready.load(Ordering::Acquire)) {
            conn.send(HostMsg::SurfaceOpened(info));
        }
        SurfaceHandle { widget, surface, id }
    }

    fn widget(&self, name: &str) -> Result<Arc<Widget>, String> {
        self.0
            .widgets
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
            .ok_or_else(|| format!("widget `{name}` is not running"))
    }

    /// Restarts a widget.
    pub fn restart(&self, name: &str) -> Result<(), String> {
        let widget = self.widget(name)?;
        widget.lock().restart = true;
        Ok(())
    }

    /// Delivers `json` to a widget as `Event::External`.
    pub fn send_external(&self, name: &str, json: &str) -> Result<(), String> {
        serde_json::from_str::<Value>(json).map_err(|e| format!("invalid JSON: {e}"))?;
        let conn = self.widget(name)?.lock().conn.clone();
        match conn.filter(|c| c.ready.load(Ordering::Acquire)) {
            Some(conn) => {
                conn.send(HostMsg::External(json.to_string()));
                Ok(())
            }
            None => Err(format!("widget `{name}` is not running")),
        }
    }

    /// The last lines a widget logged, and its error.
    pub fn log(&self, name: &str) -> Result<Vec<String>, String> {
        let widget = self.widget(name)?;
        let inner = widget.lock();
        let mut lines: Vec<String> = inner.log.iter().cloned().collect();
        if let Some(Status::Failed(error)) = &inner.status {
            lines.extend(error.lines().map(String::from));
        }
        Ok(lines)
    }

    /// `rashell msg widget list`.
    pub fn status_json(&self) -> Value {
        let widgets = self.0.widgets.lock().unwrap_or_else(|e| e.into_inner());
        let mut list: Vec<_> = widgets.values().collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list.iter()
            .map(|w| {
                let inner = w.lock();
                let status = inner.status.clone().unwrap_or(Status::Starting);
                let mut value = json!({
                    "name": w.name,
                    "widget": inner.runs,
                    "status": status.name(),
                    "surfaces": inner.surfaces.len(),
                });
                if let Status::Failed(error) = status {
                    value["error"] = error.lines().next().unwrap_or_default().into();
                }
                value
            })
            .collect()
    }
}

impl HostInner {
    /// The widget `name`, started if it doesn't run. Without surfaces it
    /// stops after [`IDLE`].
    fn widget_or_start(self: &Arc<Self>, name: &str) -> Arc<Widget> {
        let mut widgets = self.widgets.lock().unwrap_or_else(|e| e.into_inner());
        let widget = self.widget_locked(&mut widgets, name);
        let mut inner = widget.lock();
        if inner.surfaces.is_empty() {
            inner.idle_since = Some(Instant::now());
        }
        drop(inner);
        widget
    }

    fn widget_locked(self: &Arc<Self>, widgets: &mut HashMap<String, Arc<Widget>>, name: &str) -> Arc<Widget> {
        match widgets.get(name) {
            Some(widget) => widget.clone(),
            None => {
                let widget = Arc::new(Widget { name: name.to_string(), host: Arc::downgrade(self), inner: Mutex::default() });
                widgets.insert(name.to_string(), widget.clone());
                let supervised = widget.clone();
                crate::services::spawn(&format!("widget:{name}"), move || supervise(supervised));
                widget
            }
        }
    }

    /// Opens a popup window for a widget, closing the one shown.
    fn open_popup(self: &Arc<Self>, widget: &Arc<Widget>, parent: Option<SurfaceId>, spec: PopupSpec) {
        let place = parent
            .and_then(|p| widget.lock().surfaces.get(&p).cloned())
            .and_then(|s| s.place.lock().unwrap_or_else(|e| e.into_inner()).clone());
        let output = place.as_ref().and_then(|p| p.output.clone()).or_else(|| {
            let state = self.topics.services().shared.lock();
            state.compositor.workspaces.iter().find(|w| w.is_focused).and_then(|w| w.output.clone())
        });
        let host = Host(self.clone());
        let size = (spec.size.0.max(1), spec.size.1.max(1));
        let handle = host.open(&widget.name, SurfaceKind::Popup { parent, output: output.clone() }, size);
        let (close, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        {
            let mut popup = self.popup.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(old) = popup.take() {
                old.close.store(true, Ordering::Release);
            }
            *popup = Some(PopupWindow { widget: widget.name.clone(), surface: handle.id, close: close.clone(), done: done.clone() });
        }
        let config = self.bus.config().get();
        crate::services::spawn(&format!("popup:{}", widget.name), move || {
            let place = place.map(|p| crate::popup::Place { output: output.clone(), ..p }).or(output.map(|o| crate::popup::Place { x: u32::MAX, bar_width: 0, output: Some(o) }));
            if let Err(e) = crate::popup::show(&handle, &spec, place, &config, &close) {
                crate::core::log::warn!("popup of {}: {e}", handle.name());
            }
            done.store(true, Ordering::Release);
        });
    }

    fn close_popup(&self, widget: &str, surface: SurfaceId) {
        if let Some(popup) = self.popup.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && popup.widget == widget
            && popup.surface == surface
        {
            popup.close.store(true, Ordering::Release);
        }
    }

    /// The widget instance `name` of this host's registry.
    fn source(&self, name: &str, config: &Config) -> Option<Source> {
        let base = config.widgets.get(name).and_then(|e| e.widget.as_deref()).unwrap_or(name);
        let entry = self.registry.iter().find(|e| e.meta.name == base)?;
        Some(Source { name: name.into(), entry })
    }
}

/// The widget theme of the shell's configuration.
pub fn theme(config: &Config) -> Theme {
    let t = &config.theme;
    Theme {
        bg: t.bg,
        surface: t.surface,
        fg: t.fg,
        dim: t.dim,
        border: t.border,
        accent: t.accent,
        red: t.red,
        green: t.green,
        yellow: t.yellow,
        blue: t.blue,
        magenta: t.magenta,
        cyan: t.cyan,
        icon_set: config.icons,
    }
}

/// Why a widget stopped.
enum Ended {
    /// It panicked: a failure.
    Crashed(String),
    /// A restart was asked for, or the instance now runs another widget.
    Changed,
    /// The shell stops or nothing shows the widget anymore.
    Done,
}

/// Whether the widget should stop for good: the shell stops, or it has had
/// no surface for [`IDLE`]. An idle widget is removed from the host here.
fn finished(widget: &Arc<Widget>, host: &HostInner) -> bool {
    if host.bus.stopping() {
        return true;
    }
    let mut widgets = host.widgets.lock().unwrap_or_else(|e| e.into_inner());
    let idle = widget.lock().idle_since.is_some_and(|t| t.elapsed() >= IDLE);
    if idle {
        widgets.remove(&widget.name);
    }
    idle
}

/// Keeps a widget running until it is no longer needed.
fn supervise(widget: Arc<Widget>) {
    let mut crashes = Crashes::default();
    loop {
        let Some(host) = widget.host.upgrade() else { return };
        if finished(&widget, &host) {
            break;
        }
        let (config, config_version) = host.bus.config().get_versioned();
        let Some(source) = host.source(&widget.name, &config) else {
            widget.set_status(Status::Failed(format!("no widget named `{}`", widget.name)));
            wait_for_change(&widget, &host, config_version);
            continue;
        };
        widget.lock().runs = Some(source.entry.meta.name);
        let ended = match start(&widget, &host, &source, &config) {
            Ok(running) => run(&widget, &host, running, &source),
            Err(error) => {
                widget.set_status(Status::Failed(error));
                wait_for_change(&widget, &host, config_version);
                continue;
            }
        };
        match ended {
            Ended::Done => break,
            Ended::Changed => {
                widget.set_status(Status::Starting);
                continue;
            }
            Ended::Crashed(error) => {
                crate::core::log::warn!("widget {}: {error}", widget.name);
                widget.log_line(&error);
                match crashes.record(Instant::now()) {
                    Some(delay) => {
                        widget.set_status(Status::Starting);
                        let until = Instant::now() + delay;
                        while Instant::now() < until && !host.bus.stopping() {
                            std::thread::sleep(TICK);
                        }
                    }
                    None => {
                        widget.set_status(Status::Failed(format!("{error} ({CRASH_LIMIT} times within a minute, given up)")));
                        crashes.clear();
                        wait_for_change(&widget, &host, config_version);
                    }
                }
            }
        }
    }
    let mut inner = widget.lock();
    inner.conn = None;
}

/// Waits until the configuration changes, a restart is asked for, or the
/// widget is finished.
fn wait_for_change(widget: &Arc<Widget>, host: &HostInner, config_version: u64) {
    loop {
        std::thread::sleep(Duration::from_millis(500));
        if finished(widget, host) || host.bus.config().version() != config_version || std::mem::take(&mut widget.lock().restart) {
            return;
        }
    }
}

/// How a widget reaches the shell: its messages and actions, handled on
/// the widget's own thread.
struct WidgetLink {
    widget: Arc<Widget>,
    conn: Mutex<Option<Arc<Conn>>>,
    bus: Bus,
}

impl Link for WidgetLink {
    fn send(&self, msg: WidgetMsg) {
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(conn) = conn {
            handle(&self.widget, &conn, &self.bus, msg);
        }
    }

    fn act(&self, _surface: Option<SurfaceId>, action: Action) -> Result<Reply, String> {
        let host = self.widget.host.upgrade().ok_or("the shell is stopping")?;
        let output = self.widget.lock().surfaces.values().find_map(|s| s.info.lock().unwrap_or_else(|e| e.into_inner()).output().map(String::from));
        let host = Host(host);
        let activate = |name: &str| host.activate(name, output.clone());
        let ctx = state::ActCtx { bus: &self.bus, services: host.services(), activate: &activate };
        state::act(&ctx, action)
    }
}

/// A started widget: its thread, its busy flag and the host's side of it.
struct Running {
    thread: std::thread::JoinHandle<()>,
    busy: Arc<AtomicU64>,
    conn: Arc<Conn>,
}

/// Starts the widget's thread with its params and the theme.
fn start(widget: &Arc<Widget>, host: &HostInner, source: &Source, config: &Config) -> Result<Running, String> {
    let link = Arc::new(WidgetLink { widget: widget.clone(), conn: Mutex::new(None), bus: host.bus.clone() });
    let setup = Setup { name: widget.name.clone(), params: params(&widget.name, &source.entry.meta, config), theme: theme(config), link: link.clone() };
    {
        let mut inner = widget.lock();
        inner.sent.clear();
        inner.subscriptions.clear();
    }
    // held until the connection is in place: the widget's first message
    // (`Ready`) waits for it instead of being lost
    let mut slot = link.conn.lock().unwrap_or_else(|e| e.into_inner());
    let runtime::Started { send, thread, busy } = (source.entry.start)(setup)?;
    let conn = Arc::new(Conn { send, ready: AtomicBool::new(false) });
    *slot = Some(conn.clone());
    widget.lock().conn = Some(conn.clone());
    drop(slot);
    Ok(Running { thread, busy, conn })
}

/// Handles a message of a widget, on the widget's thread.
fn handle(widget: &Arc<Widget>, conn: &Arc<Conn>, bus: &Bus, msg: WidgetMsg) {
    match msg {
        WidgetMsg::Ready => {
            let (surfaces, activate, query) = {
                let mut inner = widget.lock();
                inner.status = Some(Status::Running);
                let surfaces: Vec<SurfaceInfo> = inner.surfaces.values().map(|s| s.info.lock().unwrap_or_else(|e| e.into_inner()).clone()).collect();
                (surfaces, inner.pending_activate.take(), inner.pending_query.take())
            };
            conn.ready.store(true, Ordering::Release);
            for info in surfaces {
                conn.send(HostMsg::SurfaceOpened(info));
            }
            if let Some(output) = activate {
                conn.send(HostMsg::Activate { output });
            }
            if let Some(query) = query {
                conn.send(HostMsg::Query(query));
            }
        }
        WidgetMsg::Subscribe(kind) => {
            widget.lock().subscriptions.insert(kind);
            // wakes the supervisor, which sends it at once
            if let Some(host) = widget.host.upgrade() {
                host.topics.services().shared.touch();
            }
        }
        WidgetMsg::Unsubscribe(kind) => {
            let mut inner = widget.lock();
            inner.subscriptions.remove(&kind);
            inner.sent.remove(&kind);
        }
        WidgetMsg::Frame { surface, buffer } => {
            let target = widget.lock().surfaces.get(&surface).cloned();
            if let Some(target) = target {
                *target.raw.lock().unwrap_or_else(|e| e.into_inner()) = buffer;
                resolve_images(widget, &target);
            }
        }
        WidgetMsg::OpenPopup { parent, spec } => {
            if let Some(host) = widget.host.upgrade() {
                host.open_popup(widget, parent, spec);
            }
        }
        WidgetMsg::Results { query, items } => {
            if let Some(host) = widget.host.upgrade()
                && let Some(tx) = host.results.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            {
                let _ = tx.send((widget.name.clone(), query, items));
            }
        }
        WidgetMsg::LoadImage { id, source } => {
            let (widget, conn) = (widget.clone(), conn.clone());
            let theme = crate::images::theme_name(&bus.config().get());
            std::thread::spawn(move || {
                // widgets show pictures at most this big: a folder of
                // photos would take tens of megabytes each otherwise
                let result = crate::images::load(&source, &theme).map(|image| if image.width().max(image.height()) > 640 { image.thumbnail(640, 640) } else { image });
                if let Err(e) = &result {
                    crate::core::log::debug!("widget {}: image: {e}", widget.name);
                }
                let ok = result.is_ok();
                let surfaces: Vec<Arc<Surface>> = {
                    let mut inner = widget.lock();
                    if let Ok(image) = result {
                        inner.images.insert(id.0, Arc::new(image));
                    }
                    inner.surfaces.values().cloned().collect()
                };
                // frames already received may show it now
                for surface in surfaces {
                    resolve_images(&widget, &surface);
                }
                conn.send(HostMsg::ImageLoaded { id, ok });
            });
        }
        WidgetMsg::DropImage(id) => {
            widget.lock().images.remove(&id.0);
        }
        WidgetMsg::ClosePopup(surface) => {
            if let Some(host) = widget.host.upgrade() {
                host.close_popup(&widget.name, surface);
            }
        }
        WidgetMsg::Log { level, text } => {
            let name = &widget.name;
            match level {
                Level::Error => crate::core::log::error!("widget {name}: {text}"),
                Level::Warn => crate::core::log::warn!("widget {name}: {text}"),
                Level::Info => crate::core::log::info!("widget {name}: {text}"),
                Level::Debug => crate::core::log::debug!("widget {name}: {text}"),
            }
            widget.log_line(&text);
        }
    }
}

/// Builds what a surface shows from the cells the widget sent: image
/// placeholders get the id of an image the shell made for exactly the
/// cells they cover.
fn resolve_images(widget: &Widget, surface: &Surface) {
    use crate::widgets::kit::image::{decode_placeholder, placeholder_id};
    let mut raw = surface.raw.lock().unwrap_or_else(|e| e.into_inner()).clone();
    resolve_blocks(widget, surface, &mut raw);
    // the cells each image covers: (columns, rows)
    let mut sizes: HashMap<u32, (u16, u16)> = HashMap::new();
    for cell in raw.content() {
        if let (Some((row, col)), Some(id)) = (decode_placeholder(cell.symbol()), placeholder_id(cell.fg)) {
            let size = sizes.entry(id).or_default();
            *size = (size.0.max(col as u16 + 1), size.1.max(row as u16 + 1));
        }
    }
    if sizes.is_empty() {
        *surface.frame.lock().unwrap_or_else(|e| e.into_inner()) = raw;
        return;
    }
    let images = widget.lock().images.clone();
    let cell = *surface.cell_size.lock().unwrap_or_else(|e| e.into_inner());
    let mut protocols = surface.protocols.lock().unwrap_or_else(|e| e.into_inner());
    protocols.retain(|(id, w, h), (protocol, _)| sizes.get(id) == Some(&(*w, *h)) && !protocol.is_lost());
    let mut colors: HashMap<u32, ratatui::style::Color> = HashMap::new();
    for (&id, &(w, h)) in &sizes {
        if let Some((_, color)) = protocols.get(&(id, w, h)) {
            colors.insert(id, *color);
            continue;
        }
        let Some(image) = images.get(&id) else { continue };
        use raclettui::widgets::image::{FontSize, Image, Picker, Resize};
        use ratatui::widgets::Widget as _;
        let mut picker = Picker::from_fontsize(FontSize::from(cell));
        // the window keeps the tiles; the widget's copy makes it again
        picker.set_release_after_upload(true);
        let Ok(protocol) = picker.new_protocol((**image).clone(), ratatui::layout::Size::new(w, h), Resize::Scale(None)) else { continue };
        // the shell's placeholder color, read from a rendering of it
        let mut probe = cells::empty(w, h);
        Image::new(&protocol).allow_clipping(true).render(probe.area, &mut probe);
        let color = probe.cell((0, 0)).map(|c| c.fg).unwrap_or_default();
        colors.insert(id, color);
        protocols.insert((id, w, h), (protocol, color));
    }
    drop(protocols);
    let mut frame = raw;
    for cell in frame.content.iter_mut() {
        if decode_placeholder(cell.symbol()).is_some()
            && let Some(id) = placeholder_id(cell.fg)
        {
            match colors.get(&id) {
                Some(color) => cell.fg = *color,
                // not loaded (yet): an empty cell
                None => {
                    cell.reset();
                }
            }
        }
    }
    *surface.frame.lock().unwrap_or_else(|e| e.into_inner()) = frame;
}

/// Replaces half-block placeholders with `▀` cells colored from the image.
fn resolve_blocks(widget: &Widget, surface: &Surface, raw: &mut Buffer) {
    use crate::widgets::kit::image::{decode_block_placeholder, placeholder_id};
    let mut sizes: HashMap<u32, (u16, u16)> = HashMap::new();
    for cell in raw.content() {
        if let (Some((row, col)), Some(id)) = (decode_block_placeholder(cell.symbol()), placeholder_id(cell.fg)) {
            let size = sizes.entry(id).or_default();
            *size = (size.0.max(col as u16 + 1), size.1.max(row as u16 + 1));
        }
    }
    let mut blocks = surface.blocks.lock().unwrap_or_else(|e| e.into_inner());
    blocks.retain(|(id, w, h), _| sizes.get(id) == Some(&(*w, *h)));
    if sizes.is_empty() {
        return;
    }
    let images = widget.lock().images.clone();
    for (&id, &(w, h)) in &sizes {
        if let (MapEntry::Vacant(slot), Some(image)) = (blocks.entry((id, w, h)), images.get(&id)) {
            slot.insert(crate::images::half_blocks(image, w, h));
        }
    }
    let rgb = |c: [u8; 3]| ratatui::style::Color::Rgb(c[0], c[1], c[2]);
    for cell in raw.content.iter_mut() {
        let (Some((row, col)), Some(id)) = (decode_block_placeholder(cell.symbol()), placeholder_id(cell.fg)) else { continue };
        let (w, h) = sizes[&id];
        let pixels = blocks.get(&(id, w, h)).and_then(|cells| cells.get(row as usize * w as usize + col as usize)).copied();
        cell.reset();
        // not loaded yet, or transparent: an empty cell
        match pixels {
            Some((Some(top), Some(bottom))) => {
                cell.set_symbol("▀");
                cell.fg = rgb(top);
                cell.bg = rgb(bottom);
            }
            Some((Some(top), None)) => {
                cell.set_symbol("▀");
                cell.fg = rgb(top);
            }
            Some((None, Some(bottom))) => {
                cell.set_symbol("▄");
                cell.fg = rgb(bottom);
            }
            _ => {}
        }
    }
}

/// The message of a panic.
fn panic_message(panic: Box<dyn std::any::Any + Send>) -> String {
    panic.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown panic".into())
}

/// Milliseconds since the epoch, as the busy flag counts them.
fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Serves a running widget until it ends or must be restarted: pushes state,
/// params and theme, and watches its thread.
fn run(widget: &Arc<Widget>, host: &HostInner, running: Running, source: &Source) -> Ended {
    let Running { thread, busy, conn } = running;
    let mut config_version = host.bus.config().version();
    let mut sent_params = params(&widget.name, &source.entry.meta, &host.bus.config().get());
    let mut sent_theme = theme(&host.bus.config().get());
    let shared = host.topics.services().shared.clone();
    let mut seen = shared.version();
    // the outputs and the wallpaper: topics follow them too
    let bus_versions = || (host.bus.outputs().version(), host.bus.wallpaper_version());
    let mut seen_bus = bus_versions();
    let mut published: Option<Instant> = None;
    let ended = loop {
        let state = shared.wait_change(seen, TICK);
        if thread.is_finished() {
            return match thread.join() {
                Err(panic) => Ended::Crashed(format!("panicked: {}", panic_message(panic))),
                Ok(()) => Ended::Crashed("stopped".into()),
            };
        }
        // stuck in its own code: its last frame stays, marked
        let since = busy.load(Ordering::Relaxed);
        let hung = since != 0 && now_ms().saturating_sub(since) > HUNG.as_millis() as u64;
        {
            let mut inner = widget.lock();
            match (&inner.status, hung) {
                (Some(Status::Running), true) => {
                    crate::core::log::warn!("widget {} is not responding", widget.name);
                    inner.status = Some(Status::NotResponding);
                }
                (Some(Status::NotResponding), false) => inner.status = Some(Status::Running),
                _ => {}
            }
        }
        if finished(widget, host) {
            break Ended::Done;
        }
        if std::mem::take(&mut widget.lock().restart) {
            break Ended::Changed;
        }
        let version = host.bus.config().version();
        if version != config_version {
            config_version = version;
            let config = host.bus.config().get();
            if host.source(&widget.name, &config).as_ref() != Some(source) {
                break Ended::Changed;
            }
            let new_params = params(&widget.name, &source.entry.meta, &config);
            if new_params != sent_params {
                conn.send(HostMsg::Params(new_params.clone()));
                sent_params = new_params;
            }
            let new_theme = theme(&config);
            if new_theme != sent_theme {
                conn.send(HostMsg::Theme(new_theme));
                sent_theme = new_theme;
            }
        }
        let due = state != seen || bus_versions() != seen_bus || published.is_none_or(|t| t.elapsed() >= REFRESH);
        if due && conn.ready.load(Ordering::Acquire) {
            publish(widget, host, &conn);
            (seen, seen_bus, published) = (state, bus_versions(), Some(Instant::now()));
        }
    };
    conn.send(HostMsg::Shutdown);
    // a moment to finish; a thread can't be killed, one stuck in its own
    // code is left behind
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline && !thread.is_finished() {
        std::thread::sleep(Duration::from_millis(10));
    }
    if !thread.is_finished() {
        crate::core::log::warn!("widget {} didn't stop, leaving its thread behind", widget.name);
    }
    widget.lock().conn = None;
    ended
}

/// Sends the subscribed topics that changed since they were last sent.
fn publish(widget: &Arc<Widget>, host: &HostInner, conn: &Conn) {
    let subscriptions: Vec<TopicKind> = widget.lock().subscriptions.iter().copied().collect();
    for kind in subscriptions {
        let value = host.topics.get(kind);
        let mut inner = widget.lock();
        if inner.sent.get(&kind) != Some(&value) {
            inner.sent.insert(kind, value.clone());
            drop(inner);
            conn.send(HostMsg::State(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Meta;
    use crate::widgets::kit::prelude::*;

    /// A widget to test the host with: shows " hello ", counts clicks, and
    /// on `rashell msg widget send` panics (`"crash"`) or blocks (`"hang"`).
    struct Probe {
        clicks: u32,
    }

    impl RashellWidget for Probe {
        type Message = ();

        fn new(_ctx: &mut Ctx<Self>) -> Self {
            Probe { clicks: 0 }
        }

        fn update(&mut self, _ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
            match event {
                Event::Click { .. } => {
                    self.clicks += 1;
                    Redraw::Yes
                }
                Event::External(text) if text.contains("crash") => panic!("asked to crash"),
                Event::External(text) if text.contains("hang") => {
                    std::thread::sleep(Duration::from_secs(6));
                    Redraw::No
                }
                _ => Redraw::No,
            }
        }

        fn size(&self, _ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
            (self.text().chars().count() as u16, 1).min(surface.max)
        }

        fn render(&mut self, _ctx: &Ctx<Self>, _surface: &SurfaceInfo, buf: &mut Buffer, _ui: &mut Ui) {
            buf.set_stringn(0, 0, self.text(), buf.area.width as usize, Style::new());
        }
    }

    impl Probe {
        fn text(&self) -> String {
            if self.clicks == 0 { " hello ".into() } else { format!(" hello ×{} ", self.clicks) }
        }
    }

    static PROBE: &[Entry] = &[Entry { meta: Meta { name: "probe", surfaces: &["bar"], launcher: None, params: "" }, start: runtime::start::<Probe> }];

    fn text(handle: &SurfaceHandle) -> String {
        handle.frame(|f| crate::widgets::kit::testing::text(f).concat())
    }

    fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn widgets_run_crash_and_hang_on_their_own_threads() {
        let (bus, _commands) = Bus::new(Config::default());
        let host = Host::with_registry(bus.clone(), Services::start(&bus), PROBE);
        let handle = host.open("probe", SurfaceKind::bar(None), (40, 1));

        wait_for("the first frame", || handle.status() == Status::Running && text(&handle) == " hello ");
        handle.input(Input::Click { x: 1, y: 0, button: crate::widgets::kit::Button::Left });
        wait_for("the click", || text(&handle) == " hello ×1 ");
        assert!(host.send_external("probe", "not json").is_err());

        // a panic restarts it with a fresh state; the shell goes on
        host.send_external("probe", "\"crash\"").unwrap();
        wait_for("the restart", || handle.status() == Status::Running && text(&handle) == " hello ");
        assert!(host.log("probe").unwrap().iter().any(|l| l.contains("asked to crash")));

        // stuck in its code: marked, its last frame kept, back when done
        handle.input(Input::Click { x: 1, y: 0, button: crate::widgets::kit::Button::Left });
        wait_for("the click", || text(&handle) == " hello ×1 ");
        host.send_external("probe", "\"hang\"").unwrap();
        wait_for("the watchdog", || handle.status() == Status::NotResponding);
        assert_eq!(text(&handle), " hello ×1 ");
        wait_for("the recovery", || handle.status() == Status::Running);

        // a second surface of the same widget
        let second = host.open("probe", SurfaceKind::bar(Some("X".into())), (3, 1));
        wait_for("the second surface", || text(&second) == " he");
        assert_eq!(host.status_json()[0]["surfaces"], 2);
        drop(second);
        drop(handle);
        bus.stop();
    }

    #[test]
    fn unknown_widgets_fail_without_crashing_the_shell() {
        let (bus, _commands) = Bus::new(Config::default());
        let host = Host::new(bus.clone(), Services::start(&bus));
        let handle = host.open("no-such-widget", SurfaceKind::bar(None), (40, 1));
        wait_for("the failure", || matches!(handle.status(), Status::Failed(_)));
        assert!(host.log("no-such-widget").unwrap().iter().any(|l| l.contains("no widget named")));
        bus.stop();
    }
}
