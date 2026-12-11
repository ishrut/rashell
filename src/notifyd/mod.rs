//! Notification daemon implementing the freedesktop notification spec.
//!
//! Notifications are shown as a stack of cards in the top right corner,
//! one per application when `group` is on. Left click runs the default
//! action and dismisses, right click dismisses, middle click dismisses all
//! of them. Expiry is paused while hovered. Bodies may use markup (bold,
//! italic, underline, links); pictures (`image-data`, `image-path`, the app
//! icon) show beside the text. Notifications offering `inline-reply` get a
//! reply field. Sounds come from the freedesktop sound theme.
//!
//! `[[notifications.rules]]` mute applications or change their urgency,
//! timeout and sound; `quiet_hours` turns do not disturb on and off. The
//! history is kept across restarts in the state directory.
//!
//! Besides `org.freedesktop.Notifications`, the daemon serves
//! `dev.rashell.Notifications`, used by the bar's notification center.

pub mod markup;
pub mod sound;

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use image::DynamicImage;
use raclettui::event::KeyCode;
use raclettui::widgets::image::{FontSize, Image, Picker, Protocol, Resize};
use raclettui::{Anchor, KeyboardInteractivity, Layer};
use crate::widgets::kit::image::ImageSource;
use ratatui::layout::{Rect, Size};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Widget};
use serde::{Deserialize, Serialize};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

use crate::core::bus::Bus;
use crate::core::config::{Config, Theme};
use crate::services::notifications::{BUS, CENTER, PATH, Wire};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

const BODY_LINES: usize = 4;
/// Columns and rows of a notification's picture.
const IMAGE: (u16, u16) = (4, 2);

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Notification {
    id: u32,
    app: String,
    /// Plain text.
    summary: String,
    /// With markup.
    body: String,
    /// `(key, label)` pairs.
    actions: Vec<(String, String)>,
    urgency: u8,
    time: i64,
    /// The picture's icon name or path, when it has one (not raw pixels).
    icon: Option<String>,
    #[serde(skip)]
    image: Option<Arc<DynamicImage>>,
    #[serde(skip)]
    expires: Option<Instant>,
}

impl Notification {
    fn wire(&self) -> Wire {
        (self.id, self.app.clone(), self.summary.clone(), markup::plain(&self.body), self.time, self.urgency, self.actions.clone(), self.icon.clone().unwrap_or_default())
    }

    fn can_reply(&self) -> bool {
        self.actions.iter().any(|(k, _)| k == "inline-reply")
    }
}

struct Store {
    next_id: u32,
    active: Vec<Notification>,
    history: VecDeque<Notification>,
    dnd: bool,
    /// Do not disturb ends at this unix time, when timed.
    dnd_until: Option<i64>,
    config: Arc<Config>,
    /// The history changed since it was saved.
    dirty: bool,
}

impl Store {
    fn dnd(&mut self) -> bool {
        // timed do not disturb ends on its own
        if self.dnd_until.is_some_and(|t| chrono::Local::now().timestamp() >= t) {
            self.dnd = false;
            self.dnd_until = None;
        }
        self.dnd
    }

    fn set_dnd(&mut self, dnd: bool, until: Option<i64>) {
        self.dnd = dnd;
        self.dnd_until = until;
        if dnd {
            self.active.retain(|n| n.urgency >= 2);
        }
    }

    fn remove(&mut self, ids: &[u32]) {
        self.history.retain(|n| !ids.contains(&n.id));
        self.active.retain(|n| !ids.contains(&n.id));
        self.dirty = true;
    }
}

#[derive(Clone)]
struct Handle(Arc<Mutex<Store>>);

impl Handle {
    fn lock(&self) -> MutexGuard<'_, Store> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct Server(Handle);
struct CenterServer(Handle);

/// The picture of a notification: `image-data` pixels, then `image-path`,
/// then the app icon. Returns the source and, unless it is raw pixels,
/// its name or path.
fn picture(app_icon: &str, hints: &HashMap<String, OwnedValue>) -> Option<(ImageSource, Option<String>)> {
    let hint = |names: &[&str]| names.iter().find_map(|n| hints.get(*n));
    if let Some(value) = hint(&["image-data", "image_data", "icon_data"])
        && let Some(source) = pixels(value)
    {
        return Some((source, None));
    }
    let path = hint(&["image-path", "image_path"]).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).filter(|p| !p.is_empty());
    let name = path.unwrap_or_else(|| app_icon.to_string());
    if name.is_empty() {
        return None;
    }
    let name = match name.strip_prefix("file://") {
        // a URI: maybe `localhost`, and escaped (`%20` for a space)
        Some(rest) => percent_decode(rest.strip_prefix("localhost").unwrap_or(rest)),
        None => name,
    };
    let source = if name.starts_with('/') { ImageSource::File(name.clone()) } else { ImageSource::Icon(name.clone()) };
    Some((source, Some(name)))
}

/// Decodes `%XX` escapes, as in the path of a `file://` URI. Invalid
/// escapes stay as they are.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        if bytes[i] == b'%'
            && let (Some(h), Some(l)) = (bytes.get(i + 1).and_then(|b| hex(*b)), bytes.get(i + 2).and_then(|b| hex(*b)))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `image-data`: `(width, height, rowstride, has_alpha, bits, channels, data)`.
fn pixels(value: &OwnedValue) -> Option<ImageSource> {
    type Pixels = (i32, i32, i32, bool, i32, i32, Vec<u8>);
    let (width, height, stride, _alpha, _bits, channels, data) = <Pixels>::try_from(value.try_clone().ok()?).ok()?;
    let (width, height, stride, channels) = (usize::try_from(width).ok()?, usize::try_from(height).ok()?, usize::try_from(stride).ok()?, usize::try_from(channels).ok()?);
    if !(3..=4).contains(&channels) || width == 0 || height == 0 || data.len() < stride * (height - 1) + width * channels {
        return None;
    }
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &data[y * stride..];
        for x in 0..width {
            let p = &row[x * channels..x * channels + channels];
            rgba.extend_from_slice(&[p[0], p[1], p[2], if channels == 4 { p[3] } else { 255 }]);
        }
    }
    Some(ImageSource::Rgba { width: width as u32, height: height as u32, data: rgba })
}

/// The sound to play for a notification, if any.
fn sound_for(config: &Config, rule_sound: Option<bool>, urgency: u8, hints: &HashMap<String, OwnedValue>) -> Option<PathBuf> {
    let text = |name: &str| hints.get(name).and_then(|v| String::try_from(v.try_clone().ok()?).ok()).filter(|s| !s.is_empty());
    let suppressed = hints.get("suppress-sound").and_then(|v| bool::try_from(&**v).ok()).unwrap_or(false);
    if suppressed || rule_sound == Some(false) {
        return None;
    }
    if let Some(file) = text("sound-file") {
        return Some(PathBuf::from(file.strip_prefix("file://").unwrap_or(&file)));
    }
    if !config.notifications.sounds && rule_sound != Some(true) {
        return None;
    }
    let name = text("sound-name").unwrap_or_else(|| if urgency >= 2 { "dialog-warning".into() } else { "message-new-instant".into() });
    sound::find(&config.notifications.sound_theme, &name)
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["body", "body-markup", "body-hyperlinks", "body-images", "icon-static", "actions", "persistence", "sound", "inline-reply"]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let config = self.0.lock().config.clone();
        let summary = markup::plain(&summary);
        let rule = config.notifications.rules.iter().find(|r| r.matches(&app_name, &summary)).cloned().unwrap_or_default();
        let urgency = rule.urgency.unwrap_or_else(|| hints.get("urgency").and_then(|v| u8::try_from(&**v).ok()).unwrap_or(1)).min(2);
        // decoded before taking the lock: icons may be SVG
        let (image, icon) = match picture(&app_icon, &hints) {
            Some((source, icon)) if config.notifications.images => (crate::images::load(&source, &crate::images::theme_name(&config)).ok().map(Arc::new), icon),
            Some((_, icon)) => (None, icon),
            None => (None, None),
        };
        let mut store = self.0.lock();
        let default_timeout = Duration::from_millis(rule.timeout_ms.unwrap_or(config.notifications.timeout_ms));
        let timeout = match expire_timeout {
            _ if rule.timeout_ms.is_some() => Some(default_timeout),
            0 => None,
            t if t < 0 && urgency >= 2 => None,
            t if t < 0 => Some(default_timeout),
            t => Some(Duration::from_millis(t as u64)),
        };
        let id = if replaces_id != 0 && store.active.iter().chain(&store.history).any(|n| n.id == replaces_id) {
            replaces_id
        } else {
            store.next_id += 1;
            store.next_id
        };
        let notification = Notification {
            id,
            app: app_name,
            summary,
            body,
            actions: actions.as_chunks::<2>().0.iter().map(|[key, label]| (key.clone(), label.clone())).collect(),
            urgency,
            time: chrono::Local::now().timestamp(),
            icon,
            image,
            expires: timeout.map(|t| Instant::now() + t),
        };

        store.history.retain(|n| n.id != id);
        store.history.push_front(notification.clone());
        store.history.truncate(config.notifications.history_size);
        store.dirty = true;
        // do not disturb only lets critical notifications through
        let show = !rule.mute && (!store.dnd() || urgency >= 2);
        let replaced = match store.active.iter_mut().find(|n| n.id == id) {
            Some(existing) => {
                *existing = notification;
                true
            }
            None if show => {
                store.active.insert(0, notification);
                false
            }
            None => false,
        };
        drop(store);
        // updates of a notification stay quiet
        if show
            && !replaced
            && let Some(path) = sound_for(&config, rule.sound, urgency, &hints)
        {
            sound::play_file(path);
        }
        id
    }

    async fn close_notification(&self, id: u32, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let found = {
            let mut store = self.0.lock();
            let before = store.active.len();
            store.active.retain(|n| n.id != id);
            before != store.active.len()
        };
        if found {
            // 3: closed by a call to CloseNotification
            let _ = Self::notification_closed(&emitter, id, 3).await;
        }
    }

    fn get_server_information(&self) -> (String, String, String, String) {
        ("rashell".into(), "rashell".into(), env!("CARGO_PKG_VERSION").into(), "1.2".into())
    }

    #[zbus(signal)]
    async fn notification_closed(emitter: &SignalEmitter<'_>, id: u32, reason: u32) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn action_invoked(emitter: &SignalEmitter<'_>, id: u32, action_key: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn notification_replied(emitter: &SignalEmitter<'_>, id: u32, text: &str) -> zbus::Result<()>;
}

#[zbus::interface(name = "dev.rashell.Notifications")]
impl CenterServer {
    fn history(&self) -> Vec<Wire> {
        self.0.lock().history.iter().map(Notification::wire).collect()
    }

    /// Runs an action of a notification, as a click on its card would.
    async fn invoke(&self, id: u32, key: String, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) {
        let known = {
            let mut store = self.0.lock();
            let known = store.history.iter().any(|n| n.id == id);
            store.active.retain(|n| n.id != id);
            known
        };
        if known {
            let _ = Server::action_invoked(&emitter, id, &key).await;
            // 2: dismissed by the user
            let _ = Server::notification_closed(&emitter, id, 2).await;
        }
    }

    /// Runs an action (`default` when empty) of the latest notification,
    /// returns its id, 0 when there is none.
    async fn invoke_last(&self, key: String, #[zbus(signal_emitter)] emitter: SignalEmitter<'_>) -> u32 {
        let latest = self.0.lock().history.front().map(|n| n.id);
        let Some(id) = latest else { return 0 };
        let key = if key.is_empty() { "default".to_string() } else { key };
        self.invoke(id, key, emitter).await;
        id
    }

    /// Dismisses the latest notification, returns its id, 0 when there is none.
    fn dismiss_last(&self) -> u32 {
        let mut store = self.0.lock();
        let Some(id) = store.active.first().or(store.history.front()).map(|n| n.id) else { return 0 };
        store.remove(&[id]);
        id
    }

    /// Do not disturb for `minutes`.
    fn dnd_for(&self, minutes: u32) {
        let until = chrono::Local::now().timestamp() + i64::from(minutes) * 60;
        self.0.lock().set_dnd(true, Some(until));
    }

    /// When timed do not disturb ends (unix time), 0 when not timed.
    fn dnd_until(&self) -> i64 {
        self.0.lock().dnd_until.unwrap_or(0)
    }

    fn dismiss(&self, id: u32) {
        self.0.lock().remove(&[id]);
    }

    fn clear(&self) {
        let mut store = self.0.lock();
        store.history.clear();
        store.active.clear();
        store.dirty = true;
    }

    fn dnd(&self) -> bool {
        self.0.lock().dnd()
    }

    fn set_dnd(&self, dnd: bool) {
        self.0.lock().set_dnd(dnd, None);
    }
}

fn history_path() -> PathBuf {
    crate::core::config::state_dir().join("notifications.json")
}

/// The history saved by the last run.
fn load_history() -> Vec<Notification> {
    std::fs::read_to_string(history_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

fn save_history(history: &VecDeque<Notification>) {
    let path = history_path();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    match serde_json::to_string(history) {
        // replaced whole, so a crash never leaves half a file
        Ok(text) => {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path)).is_err() {
                crate::core::log::warn!("could not save the notification history to {}", path.display());
            }
        }
        Err(e) => crate::core::log::warn!("notification history: {e}"),
    }
}

/// Minutes since midnight of `HH:MM`.
fn minutes(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// Whether `quiet_hours` covers the time of day `now` (minutes); `None`
/// when they aren't set.
fn quiet(hours: &[String], now: u32) -> Option<bool> {
    let [from, to] = hours else { return None };
    let (from, to) = (minutes(from)?, minutes(to)?);
    Some(if from <= to { now >= from && now < to } else { now >= from || now < to })
}

/// Minutes from now until the next `hour:minute`.
pub fn minutes_until(hour: u32, minute: u32) -> u32 {
    let now = chrono::Local::now();
    let now_minutes = now.format("%H").to_string().parse::<u32>().unwrap_or(0) * 60 + now.format("%M").to_string().parse::<u32>().unwrap_or(0);
    let target = (hour.min(23) * 60 + minute.min(59)) % 1440;
    (target + 1440 - now_minutes) % 1440
}

/// Serves notifications until the daemon stops. Configuration changes
/// apply without restarting, so the bus name and notifications are kept.
pub fn run(bus: &Bus) -> Result<(), String> {
    let config = bus.config().get();
    let history: VecDeque<Notification> = if config.notifications.persist { load_history().into() } else { VecDeque::new() };
    let handle = Handle(Arc::new(Mutex::new(Store {
        next_id: history.iter().map(|n| n.id).max().unwrap_or(0),
        active: Vec::new(),
        history,
        dnd: false,
        dnd_until: None,
        config: config.clone(),
        dirty: false,
    })));

    crate::core::log::debug!("requesting {BUS}");
    // on the shared session connection; served only while this runs, as
    // the daemon restarts with every configuration change
    let conn = crate::core::dbus::session().map_err(|e| format!("could not start the notification daemon: {e}"))?;
    let _served = Served(conn.clone());
    let server = conn.object_server();
    server.at(PATH, Server(handle.clone())).and_then(|_| server.at(PATH, CenterServer(handle.clone()))).map_err(|e| format!("could not start the notification daemon: {e}"))?;
    drop(server);
    // never take the name from another notification daemon, and don't
    // give it away
    match conn.request_name_with_flags(BUS, zbus::fdo::RequestNameFlags::DoNotQueue.into()) {
        Ok(zbus::fdo::RequestNameReply::PrimaryOwner | zbus::fdo::RequestNameReply::AlreadyOwner) => {}
        Ok(_) => return Err(format!("{BUS} is owned by another notification daemon, stop it first")),
        Err(e) => return Err(format!("could not start the notification daemon: {e}")),
    }
    let _ = CENTER;
    crate::core::log::info!("serving notifications");

    Popups { config, handle, conn, bus: bus.clone(), protocols: HashMap::new() }.run()
}

/// Gives up the name and the objects when the daemon stops: the shared
/// connection stays.
struct Served(zbus::blocking::Connection);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.release_name(BUS);
        let server = self.0.object_server();
        let _ = server.remove::<Server, _>(PATH);
        let _ = server.remove::<CenterServer, _>(PATH);
    }
}

/// What a click on a card does.
#[derive(Clone, Debug, PartialEq)]
enum CardAction {
    /// The card of these notifications (a group), the first is shown.
    Default(Vec<u32>),
    Invoke(u32, String),
    Reply(u32),
}

struct Popups {
    config: Arc<Config>,
    handle: Handle,
    conn: zbus::blocking::Connection,
    bus: Bus,
    /// Pictures scaled for their cells, by notification id and size.
    protocols: HashMap<(u32, u16, u16), Protocol>,
}

/// The open window with what it was sized for: card heights and whether
/// it takes the keyboard.
type Stack = (ui::Term, raclettui::event::EventReader, (Vec<u16>, bool));

/// A card laid out for display: the notification shown, the others of its
/// group, and the wrapped body.
struct Card {
    notification: Notification,
    ids: Vec<u32>,
    body: Vec<Vec<markup::Run>>,
    height: u16,
}

/// Cards for the active notifications: one per application when grouping.
fn cards(active: &[Notification], group: bool, max: usize, cols: usize, replying: Option<u32>) -> Vec<Card> {
    let mut groups: Vec<Vec<&Notification>> = Vec::new();
    for n in active {
        match groups.iter_mut().find(|g| group && g[0].app == n.app) {
            Some(g) => g.push(n),
            None => groups.push(vec![n]),
        }
    }
    groups
        .into_iter()
        .take(max)
        .map(|g| {
            let n = g[0];
            let text_cols = cols.saturating_sub(4) - if n.image.is_some() { IMAGE.0 as usize + 1 } else { 0 }.min(cols.saturating_sub(4));
            let mut body = markup::wrap(&markup::parse(&n.body), text_cols.max(1));
            if body.iter().all(|l| l.iter().all(|(t, _)| t.is_empty())) {
                body.clear();
            }
            if body.len() > BODY_LINES {
                body.truncate(BODY_LINES);
                if let Some(last) = body.last_mut() {
                    last.push((" …".into(), markup::Flags::default()));
                }
            }
            let buttons = (n.actions.iter().any(|(k, _)| k != "default" && k != "inline-reply") || n.can_reply()) as u16;
            let more = (g.len() > 1) as u16;
            let reply = (replying == Some(n.id)) as u16;
            let picture = if n.image.is_some() { IMAGE.1 } else { 0 };
            let height = 2 + (1 + body.len() as u16).max(picture) + buttons + more + reply;
            Card { notification: n.clone(), ids: g.iter().map(|n| n.id).collect(), body, height }
        })
        .collect()
}

fn style_of(flags: markup::Flags, theme: &Theme) -> Style {
    let mut style = Style::new().fg(if flags.link { theme.blue } else { theme.dim });
    if flags.bold {
        style = style.fg(theme.fg).add_modifier(Modifier::BOLD);
    }
    if flags.italic {
        style = style.add_modifier(Modifier::ITALIC);
    }
    if flags.underline || flags.link {
        style = style.add_modifier(Modifier::UNDERLINED);
    }
    style
}

impl Popups {
    fn emit(&self, signal: &str, body: &(impl serde::Serialize + zbus::zvariant::DynamicType)) {
        let _ = self.conn.emit_signal(None::<&str>, PATH, BUS, signal, body);
    }

    fn close(&self, ids: &[u32], reason: u32) {
        self.handle.lock().active.retain(|n| !ids.contains(&n.id));
        for id in ids {
            self.emit("NotificationClosed", &(*id, reason));
        }
    }

    fn builder(&self) -> raclettui::WindowBuilder {
        ui::builder(&self.config, "rashell-notifications", self.config.font_size)
            .set_layer(Layer::Overlay)
            .set_anchor(Anchor::Top)
            .set_anchor(Anchor::Right)
            .set_margin(8, 8, 8, 8)
            .set_bg_alpha(self.config.notifications.bg_alpha)
    }

    /// Draws a notification's picture, scaled once per size.
    fn picture(&mut self, n: &Notification, rect: Rect, cell: (u32, u32), buf: &mut ratatui::buffer::Buffer) {
        let Some(image) = &n.image else { return };
        if rect.is_empty() {
            return;
        }
        let key = (n.id, rect.width, rect.height);
        // a new window needed it after its pixels were released
        if self.protocols.get(&key).is_some_and(Protocol::is_lost) {
            self.protocols.remove(&key);
        }
        let protocol = match self.protocols.entry(key) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let mut picker = Picker::from_fontsize(FontSize::from(cell));
                picker.set_release_after_upload(true);
                let Ok(protocol) = picker.new_protocol((**image).clone(), Size::new(rect.width, rect.height), Resize::Scale(None)) else { return };
                e.insert(protocol)
            }
        };
        Image::new(protocol).allow_clipping(true).render(rect, buf);
    }

    fn run(mut self) -> Result<(), String> {
        let mut config_version = self.bus.config().version();
        let mut builder = self.builder();
        let (mut cell_w, mut cell_h) = ui::cell_metrics(&builder);

        let mut window: Option<Stack> = None;
        let mut pointer = Pointer::default();
        let mut hitboxes: Hitboxes<CardAction> = Hitboxes::new();
        // the notification being replied to, and the text so far
        let mut replying: Option<(u32, String)> = None;
        let mut saved = Instant::now();
        let mut was_quiet: Option<bool> = None;

        while !self.bus.stopping() {
            if self.bus.config().version() != config_version {
                let (config, version) = self.bus.config().get_versioned();
                (self.config, config_version) = (config, version);
                self.handle.lock().config = self.config.clone();
                builder = self.builder();
                (cell_w, cell_h) = ui::cell_metrics(&builder);
                window = None;
                was_quiet = None;
            }
            // quiet hours turn do not disturb on and off as they start and end
            let now = chrono::Local::now();
            let now_minutes = now.format("%H").to_string().parse::<u32>().unwrap_or(0) * 60 + now.format("%M").to_string().parse::<u32>().unwrap_or(0);
            let is_quiet = quiet(&self.config.notifications.quiet_hours, now_minutes);
            if is_quiet != was_quiet {
                if let Some(on) = is_quiet {
                    self.handle.lock().set_dnd(on, None);
                }
                was_quiet = is_quiet;
            }
            // the history is saved a moment after it changes
            if saved.elapsed() > Duration::from_secs(2) {
                let mut store = self.handle.lock();
                if store.dirty && self.config.notifications.persist {
                    store.dirty = false;
                    let history = store.history.clone();
                    drop(store);
                    save_history(&history);
                }
                saved = Instant::now();
            }

            let theme = self.config.theme;
            let width = self.config.notifications.width;
            let cols = (width / cell_w.max(1)) as usize;

            // expire, unless the pointer is over the cards or one is being replied to
            let hovered = window.is_some() && (pointer.pos.is_some() || replying.is_some());
            let expired: Vec<u32> = if hovered {
                Vec::new()
            } else {
                let now = Instant::now();
                self.handle.lock().active.iter().filter(|n| n.expires.is_some_and(|e| e <= now)).map(|n| n.id).collect()
            };
            // 1: expired
            self.close(&expired, 1);
            if hovered {
                // give the user time to read after moving the pointer away
                let soon = Instant::now() + Duration::from_secs(2);
                for n in &mut self.handle.lock().active {
                    if let Some(e) = &mut n.expires {
                        *e = (*e).max(soon);
                    }
                }
            }

            let active = self.handle.lock().active.clone();
            if replying.as_ref().is_some_and(|(id, _)| !active.iter().any(|n| n.id == *id)) {
                replying = None;
            }
            let cards = cards(&active, self.config.notifications.group, self.config.notifications.max_visible, cols, replying.as_ref().map(|r| r.0));
            self.protocols.retain(|(id, _, _), _| active.iter().any(|n| n.id == *id));

            if cards.is_empty() {
                window = None;
                pointer = Pointer::default();
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }

            // layer surfaces cannot be resized through raclettui, so the
            // window is recreated whenever the stack changes size
            let heights: Vec<u16> = cards.iter().map(|c| c.height).collect();
            let shape = (heights.clone(), replying.is_some());
            if window.as_ref().is_none_or(|w| w.2 != shape) {
                window = None;
                let rows: u32 = heights.iter().map(|h| *h as u32).sum();
                let keyboard = if replying.is_some() { KeyboardInteractivity::Exclusive } else { KeyboardInteractivity::None };
                let builder = builder.clone().set_width(width).set_height(rows * cell_h).set_keyboard_interactivity(keyboard);
                match ui::open(builder) {
                    Ok((term, events)) => window = Some((term, events, shape)),
                    Err(e) => {
                        crate::core::log::warn!("could not show notifications: {e}");
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                }
                pointer = Pointer::default();
            }
            let Some((term, events, _)) = window.as_mut() else { continue };
            let cell = term.backend().cell_size();

            hitboxes.clear();
            let mut pictures: Vec<(Notification, Rect)> = Vec::new();
            let drawn = term.draw(|f| {
                let mut y = 0;
                for card in &cards {
                    let n = &card.notification;
                    let area = Rect::new(0, y, f.area().width, card.height).intersection(f.area());
                    y += card.height;
                    let hovered = pointer.pos.is_some_and(|p| area.contains(p));
                    let border = match n.urgency {
                        0 => theme.dim,
                        2 => theme.red,
                        _ if hovered => theme.accent,
                        _ => theme.border,
                    };
                    let age = chrono::Local::now().timestamp() - n.time;
                    let age = if age < 60 { "now".to_string() } else { format!("{}m", age / 60) };
                    let title = if card.ids.len() > 1 { format!(" {} ({}) ", n.app, card.ids.len()) } else { format!(" {} ", n.app) };
                    let block = theme
                        .block()
                        .border_style(Style::new().fg(border))
                        .title(Span::styled(title, Style::new().fg(theme.accent)))
                        .title_top(Line::from(Span::styled(format!(" {age} "), Style::new().fg(theme.dim))).right_aligned())
                        .style(Style::new().bg(theme.bg).fg(theme.fg));
                    let inner = block.inner(area);
                    f.render_widget(Clear, area);
                    f.render_widget(block, area);
                    hitboxes.push(area, CardAction::Default(card.ids.clone()));

                    // the picture on the left, the text beside it
                    let text_x = if n.image.is_some() {
                        pictures.push((n.clone(), Rect::new(inner.x, inner.y, IMAGE.0, IMAGE.1).intersection(inner)));
                        inner.x + IMAGE.0 + 1
                    } else {
                        inner.x
                    };
                    let text_w = inner.right().saturating_sub(text_x);
                    let buf = f.buffer_mut();
                    if inner.height > 0 {
                        buf.set_stringn(text_x, inner.y, ui::ellipsize(&n.summary, text_w as usize), text_w as usize, Style::new().fg(theme.fg).add_modifier(Modifier::BOLD));
                    }
                    let mut row = inner.y + 1;
                    for line in &card.body {
                        if row >= inner.bottom() {
                            break;
                        }
                        let spans: Vec<Span> = line.iter().map(|(t, flags)| Span::styled(t.clone(), style_of(*flags, &theme))).collect();
                        buf.set_line(text_x, row, &Line::from(spans), text_w);
                        row += 1;
                    }
                    row = row.max(inner.y + if n.image.is_some() { IMAGE.1 } else { 0 });
                    if card.ids.len() > 1 && row < inner.bottom() {
                        buf.set_stringn(text_x, row, format!("+{} more", card.ids.len() - 1), text_w as usize, Style::new().fg(theme.dim));
                        row += 1;
                    }

                    // action buttons, then the reply field
                    let mut x = inner.x;
                    let mut buttons: Vec<(String, CardAction)> =
                        n.actions.iter().filter(|(k, _)| k != "default" && k != "inline-reply").map(|(k, label)| (label.clone(), CardAction::Invoke(n.id, k.clone()))).collect();
                    if n.can_reply() {
                        let label = n.actions.iter().find(|(k, _)| k == "inline-reply").map(|(_, l)| l.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "reply".into());
                        buttons.push((label, CardAction::Reply(n.id)));
                    }
                    if !buttons.is_empty() && row < inner.bottom() {
                        let rounded = self.config.icons == crate::widgets::kit::icons::IconSet::Nerd;
                        for (label, action) in buttons {
                            let w = label.chars().count() as u16 + 2;
                            if x + w > inner.right() {
                                break;
                            }
                            let hovered = pointer.pos.is_some_and(|p| Rect::new(x, row, w, 1).contains(p));
                            let style = if hovered { ui::ChipStyle { fg: theme.bg, bg: theme.accent, bold: true } } else { ui::ChipStyle { fg: theme.fg, bg: theme.surface, bold: false } };
                            let rect = ui::chip(buf, x, row, &label, style, rounded);
                            hitboxes.push(rect, action);
                            x += w + 1;
                        }
                        row += 1;
                    }
                    if let Some((id, text)) = &replying
                        && *id == n.id
                        && row < inner.bottom()
                    {
                        let shown = ui::ellipsize(text, inner.width.saturating_sub(4) as usize);
                        let line = Line::from(vec![Span::styled("› ", Style::new().fg(theme.accent)), Span::styled(shown, Style::new().fg(theme.fg)), Span::styled("▏", Style::new().fg(theme.accent))]);
                        buf.set_line(inner.x, row, &line, inner.width);
                    }
                }
                for (n, rect) in &pictures {
                    self.picture(n, *rect, cell, f.buffer_mut());
                }
            });
            if drawn.is_err() {
                window = None;
                continue;
            }

            let newest = |ids: &[u32]| ids.first().copied();
            for input in pointer.wait(events, Duration::from_millis(100))? {
                match input {
                    Input::Key(key) if key.is_press() && replying.is_some() => {
                        let Some((id, text)) = replying.as_mut() else { continue };
                        match key.code {
                            KeyCode::Esc => replying = None,
                            KeyCode::Enter => {
                                let (id, text) = (*id, std::mem::take(text));
                                if !text.is_empty() {
                                    self.emit("NotificationReplied", &(id, text.as_str()));
                                }
                                replying = None;
                                self.close(&[id], 2);
                            }
                            KeyCode::Backspace => {
                                text.pop();
                            }
                            KeyCode::Char('u') if ui::ctrl(&key) => text.clear(),
                            KeyCode::Char(c) if !ui::ctrl(&key) => text.push(c),
                            _ => {}
                        }
                    }
                    Input::Click(Click::Left, pos) => match hitboxes.at(pos).map(|h| h.1) {
                        Some(CardAction::Default(ids)) => {
                            let Some(id) = newest(&ids) else { continue };
                            let has_default = active.iter().any(|n| n.id == id && n.actions.iter().any(|(k, _)| k == "default"));
                            if has_default {
                                self.emit("ActionInvoked", &(id, "default"));
                            }
                            // 2: dismissed by the user
                            self.close(&[id], 2);
                        }
                        Some(CardAction::Invoke(id, key)) => {
                            self.emit("ActionInvoked", &(id, key.as_str()));
                            self.close(&[id], 2);
                        }
                        Some(CardAction::Reply(id)) => replying = Some((id, String::new())),
                        None => {}
                    },
                    Input::Click(Click::Right, pos) => {
                        // the whole group goes
                        match hitboxes.at(pos).map(|h| h.1) {
                            Some(CardAction::Default(ids)) => self.close(&ids, 2),
                            Some(CardAction::Invoke(id, _) | CardAction::Reply(id)) => self.close(&[id], 2),
                            None => {}
                        }
                    }
                    Input::Click(Click::Middle, _) => {
                        let ids: Vec<u32> = self.handle.lock().active.iter().map(|n| n.id).collect();
                        replying = None;
                        self.close(&ids, 2);
                    }
                    Input::Closed => window = None,
                    _ => {}
                }
            }
        }
        // the last changes
        let store = self.handle.lock();
        if store.dirty && self.config.notifications.persist {
            save_history(&store.history);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, app: &str, body: &str) -> Notification {
        Notification { id, app: app.into(), summary: format!("s{id}"), body: body.into(), actions: Vec::new(), urgency: 1, time: 0, icon: None, image: None, expires: None }
    }

    #[test]
    fn groups_cards_by_app() {
        let active = [note(3, "mail", "new"), note(2, "chat", "hi <b>there</b>"), note(1, "mail", "old")];
        let grouped = cards(&active, true, 5, 40, None);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].ids, [3, 1]);
        // border, summary, body, "+1 more"
        assert_eq!(grouped[0].height, 2 + 1 + 1 + 1);
        assert_eq!(cards(&active, false, 5, 40, None).len(), 3);
        assert_eq!(cards(&active, false, 2, 40, None).len(), 2);
        let mut reply = note(4, "chat", "");
        reply.actions.push(("inline-reply".into(), "Reply".into()));
        let card = &cards(&[reply], true, 5, 40, Some(4))[0];
        // border, summary, buttons, the reply field
        assert_eq!(card.height, 2 + 1 + 1 + 1);
        // narrow cards still lay out
        assert!(!cards(&active, true, 5, 0, None).is_empty());
    }

    #[test]
    fn quiet_hours_and_rules() {
        let hours = ["22:00".to_string(), "07:00".to_string()];
        assert_eq!(quiet(&hours, 23 * 60), Some(true));
        assert_eq!(quiet(&hours, 6 * 60), Some(true));
        assert_eq!(quiet(&hours, 12 * 60), Some(false));
        assert_eq!(quiet(&[], 0), None);
        assert!(minutes_until(7, 0) < 1440);
        let rule = crate::core::config::NotificationRule { app: "slack*".into(), summary: Some("standup".into()), ..Default::default() };
        assert!(rule.matches("Slack Desktop", "Daily STANDUP"));
        assert!(!rule.matches("Slack", "lunch"));
        assert!(crate::core::config::glob("*fox", "firefox") && crate::core::config::glob("a*c*e", "abcde") && !crate::core::config::glob("a*c", "ab"));
    }

    #[test]
    fn image_data_becomes_rgba() {
        let value = OwnedValue::try_from(zbus::zvariant::Value::from((1i32, 2i32, 4i32, false, 8i32, 3i32, vec![1u8, 2, 3, 0, 4, 5, 6]))).unwrap();
        assert_eq!(pixels(&value), Some(ImageSource::Rgba { width: 1, height: 2, data: vec![1, 2, 3, 255, 4, 5, 6, 255] }));
        let mut hints = HashMap::new();
        hints.insert("image-path".to_string(), OwnedValue::try_from(zbus::zvariant::Value::from("file:///tmp/x.png")).unwrap());
        assert_eq!(picture("firefox", &hints), Some((ImageSource::File("/tmp/x.png".into()), Some("/tmp/x.png".into()))));
        assert_eq!(picture("firefox", &HashMap::new()), Some((ImageSource::Icon("firefox".into()), Some("firefox".into()))));
        // niri's screenshots: an escaped file URI
        let mut shot = HashMap::new();
        shot.insert("image-path".to_string(), OwnedValue::try_from(zbus::zvariant::Value::from("file:///home/a/Screenshot%20from%2012-30.png")).unwrap());
        assert_eq!(picture("", &shot), Some((ImageSource::File("/home/a/Screenshot from 12-30.png".into()), Some("/home/a/Screenshot from 12-30.png".into()))));
        assert_eq!(percent_decode("a%2"), "a%2");
        assert_eq!(percent_decode("%C3%A9t%C3%A9"), "été");
        assert_eq!(picture("", &HashMap::new()), None);
    }

    #[test]
    fn history_round_trips() {
        let mut n = note(7, "app", "<b>x</b>");
        n.icon = Some("firefox".into());
        let text = serde_json::to_string(&vec![n.clone()]).unwrap();
        let back: Vec<Notification> = serde_json::from_str(&text).unwrap();
        assert_eq!((back[0].id, back[0].body.as_str(), back[0].icon.as_deref()), (7, "<b>x</b>", Some("firefox")));
        assert_eq!(n.wire().3, "x");
    }
}
