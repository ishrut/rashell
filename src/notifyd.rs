//! Notification daemon implementing the freedesktop notification spec.
//!
//! Notifications are shown as a stack of cards in the top right corner.
//! Left click runs the default action and dismisses, right click dismisses,
//! middle click dismisses all of them. Expiry is paused while hovered.
//!
//! Besides `org.freedesktop.Notifications`, the daemon serves
//! `dev.rashell.Notifications`, used by the bar's notification center.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use raclettui::{Anchor, Layer};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Paragraph};
use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

use crate::bus::Bus;
use crate::config::Config;
use crate::services::notifications::{BUS, CENTER, PATH, Wire};
use crate::ui::{self, Click, Hitboxes, Input, Pointer};

const BODY_LINES: usize = 4;

#[derive(Debug, Clone)]
struct Notification {
    id: u32,
    app: String,
    summary: String,
    body: String,
    /// `(key, label)` pairs.
    actions: Vec<(String, String)>,
    urgency: u8,
    time: i64,
    expires: Option<Instant>,
}

struct Store {
    next_id: u32,
    active: Vec<Notification>,
    history: VecDeque<Notification>,
    dnd: bool,
    /// Do not disturb ends at this unix time, when timed.
    dnd_until: Option<i64>,
    history_size: usize,
    timeout: Duration,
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

/// Removes markup tags and decodes the entities allowed by the spec.
fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' if in_tag => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

#[zbus::interface(name = "org.freedesktop.Notifications")]
impl Server {
    fn get_capabilities(&self) -> Vec<&'static str> {
        vec!["body", "body-markup", "actions", "persistence"]
    }

    #[allow(clippy::too_many_arguments)]
    fn notify(
        &self,
        app_name: String,
        replaces_id: u32,
        _app_icon: String,
        summary: String,
        body: String,
        actions: Vec<String>,
        hints: HashMap<String, OwnedValue>,
        expire_timeout: i32,
    ) -> u32 {
        let urgency = hints.get("urgency").and_then(|v| u8::try_from(&**v).ok()).unwrap_or(1);
        let mut store = self.0.lock();
        let timeout = match expire_timeout {
            0 => None,
            t if t < 0 && urgency >= 2 => None,
            t if t < 0 => Some(store.timeout),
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
            summary: strip_markup(&summary),
            body: strip_markup(&body),
            actions: actions.as_chunks::<2>().0.iter().map(|[key, label]| (key.clone(), label.clone())).collect(),
            urgency,
            time: chrono::Local::now().timestamp(),
            expires: timeout.map(|t| Instant::now() + t),
        };

        store.history.retain(|n| n.id != id);
        store.history.push_front(notification.clone());
        let size = store.history_size;
        store.history.truncate(size);
        // do not disturb only lets critical notifications through
        let show = !store.dnd || urgency >= 2;
        match store.active.iter_mut().find(|n| n.id == id) {
            Some(existing) => *existing = notification,
            None if show => store.active.insert(0, notification),
            None => {}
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
}

#[zbus::interface(name = "dev.rashell.Notifications")]
impl CenterServer {
    fn history(&self) -> Vec<Wire> {
        let store = self.0.lock();
        store
            .history
            .iter()
            .map(|n| (n.id, n.app.clone(), n.summary.clone(), n.body.clone(), n.time, n.urgency, n.actions.clone()))
            .collect()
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

    /// Do not disturb for `minutes`.
    fn dnd_for(&self, minutes: u32) {
        let mut store = self.0.lock();
        store.dnd = true;
        store.dnd_until = Some(chrono::Local::now().timestamp() + i64::from(minutes) * 60);
        store.active.retain(|n| n.urgency >= 2);
    }

    /// When timed do not disturb ends (unix time), 0 when not timed.
    fn dnd_until(&self) -> i64 {
        self.0.lock().dnd_until.unwrap_or(0)
    }

    fn dismiss(&self, id: u32) {
        let mut store = self.0.lock();
        store.history.retain(|n| n.id != id);
        store.active.retain(|n| n.id != id);
    }

    fn clear(&self) {
        let mut store = self.0.lock();
        store.history.clear();
        store.active.clear();
    }

    fn dnd(&self) -> bool {
        let mut store = self.0.lock();
        // timed do not disturb ends on its own
        if store.dnd_until.is_some_and(|t| chrono::Local::now().timestamp() >= t) {
            store.dnd = false;
            store.dnd_until = None;
        }
        store.dnd
    }

    fn set_dnd(&self, dnd: bool) {
        let mut store = self.0.lock();
        store.dnd = dnd;
        store.dnd_until = None;
        if dnd {
            store.active.retain(|n| n.urgency >= 2);
        }
    }
}

/// Serves notifications until the daemon stops. Configuration changes
/// apply without restarting, so the bus name and notifications are kept.
pub fn run(bus: &Bus) -> Result<(), String> {
    let config = bus.config().get();
    let handle = Handle(Arc::new(Mutex::new(Store {
        next_id: 0,
        active: Vec::new(),
        history: VecDeque::new(),
        dnd: false,
        dnd_until: None,
        history_size: config.notifications.history_size,
        timeout: Duration::from_millis(config.notifications.timeout_ms),
    })));

    crate::log::debug!("requesting {BUS}");
    let conn = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.serve_at(PATH, Server(handle.clone())))
        .and_then(|b| b.serve_at(PATH, CenterServer(handle.clone())))
        .and_then(|b| b.name(BUS))
        // zbus replaces an owner that allows it by default: never take the
        // name from another notification daemon, and don't give it away
        .map(|b| b.replace_existing_names(false).allow_name_replacements(false))
        .and_then(|b| b.build())
        .map_err(|e| match e {
            zbus::Error::NameTaken => format!("{BUS} is owned by another notification daemon, stop it first"),
            e => format!("could not start the notification daemon: {e}"),
        })?;
    let _ = CENTER;
    crate::log::info!("serving notifications");

    Popups { config, handle, conn, bus: bus.clone() }.run()
}

/// What a click on a card does.
#[derive(Clone)]
enum CardAction {
    Default(u32),
    Invoke(u32, String),
}

struct Popups {
    config: Arc<Config>,
    handle: Handle,
    conn: zbus::blocking::Connection,
    bus: Bus,
}

/// The open window with the `(id, height)` of the cards it was sized for.
type Stack = (ui::Term, raclettui::event::EventReader, Vec<(u32, u16)>);

/// A card laid out for display: its notification and wrapped body.
struct Card {
    notification: Notification,
    body: Vec<String>,
    height: u16,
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

    fn run(mut self) -> Result<(), String> {
        let mut config_version = self.bus.config().version();
        let mut builder = self.builder();
        let (mut cell_w, mut cell_h) = ui::cell_metrics(&builder);

        let mut window: Option<Stack> = None;
        let mut pointer = Pointer::default();
        let mut hitboxes: Hitboxes<CardAction> = Hitboxes::new();

        while !self.bus.stopping() {
            if self.bus.config().version() != config_version {
                let (config, version) = self.bus.config().get_versioned();
                (self.config, config_version) = (config, version);
                {
                    let mut store = self.handle.lock();
                    store.history_size = self.config.notifications.history_size;
                    store.timeout = Duration::from_millis(self.config.notifications.timeout_ms);
                }
                builder = self.builder();
                (cell_w, cell_h) = ui::cell_metrics(&builder);
                window = None;
            }
            let theme = self.config.theme;
            let width = self.config.notifications.width;
            let cols = (width / cell_w.max(1)) as usize;

            // expire, unless the pointer is over the cards
            let hovered = window.is_some() && pointer.pos.is_some();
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

            let cards: Vec<Card> = self
                .handle
                .lock()
                .active
                .iter()
                .take(self.config.notifications.max_visible)
                .map(|n| {
                    let mut body = ui::wrap(&n.body, cols.saturating_sub(4));
                    if body.len() > BODY_LINES {
                        body.truncate(BODY_LINES);
                        if let Some(last) = body.last_mut() {
                            *last = ui::ellipsize(&format!("{last} …"), cols.saturating_sub(4));
                        }
                    }
                    let actions = n.actions.iter().any(|(k, _)| k != "default") as u16;
                    let height = 3 + body.len() as u16 + actions;
                    Card { notification: n.clone(), body, height }
                })
                .collect();

            if cards.is_empty() {
                window = None;
                pointer = Pointer::default();
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }

            // layer surfaces cannot be resized through raclettui, so the
            // window is recreated whenever the stack changes size
            let layout: Vec<(u32, u16)> = cards.iter().map(|c| (c.notification.id, c.height)).collect();
            let heights: Vec<u16> = layout.iter().map(|l| l.1).collect();
            if window.as_ref().is_none_or(|w| w.2.iter().map(|l| l.1).collect::<Vec<_>>() != heights) {
                window = None;
                let rows: u32 = heights.iter().map(|h| *h as u32).sum();
                let builder = builder.clone().set_width(width).set_height(rows * cell_h);
                match ui::open(builder) {
                    Ok((term, events)) => window = Some((term, events, layout.clone())),
                    Err(e) => {
                        crate::log::warn!("could not show notifications: {e}");
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                }
                pointer = Pointer::default();
            }
            let Some((term, events, stored_layout)) = window.as_mut() else { continue };
            *stored_layout = layout;

            hitboxes.clear();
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
                    let block = Block::bordered()
                        .border_type(BorderType::Rounded)
                        .border_style(Style::new().fg(border))
                        .title(Span::styled(format!(" {} ", n.app), Style::new().fg(theme.accent)))
                        .title_top(Line::from(Span::styled(format!(" {age} "), Style::new().fg(theme.dim))).right_aligned())
                        .style(Style::new().bg(theme.bg).fg(theme.fg));
                    let inner = block.inner(area);
                    f.render_widget(Clear, area);
                    f.render_widget(block, area);
                    hitboxes.push(area, CardAction::Default(n.id));

                    let mut lines = vec![Line::from(Span::styled(
                        ui::ellipsize(&n.summary, inner.width as usize),
                        Style::new().fg(theme.fg).add_modifier(Modifier::BOLD),
                    ))];
                    lines.extend(card.body.iter().map(|l| Line::from(Span::styled(l.clone(), Style::new().fg(theme.dim)))));
                    f.render_widget(Paragraph::new(lines), inner);

                    // action buttons on the last line
                    let mut x = inner.x;
                    let row = inner.y + inner.height.saturating_sub(1);
                    for (key, label) in n.actions.iter().filter(|(k, _)| k != "default") {
                        let text = format!("[{label}]");
                        let w = text.chars().count() as u16;
                        if x + w > inner.right() {
                            break;
                        }
                        let rect = Rect::new(x, row, w, 1);
                        let style = if pointer.pos.is_some_and(|p| rect.contains(p)) {
                            Style::new().fg(theme.bg).bg(theme.accent)
                        } else {
                            Style::new().fg(theme.accent)
                        };
                        f.render_widget(Paragraph::new(text).style(style), rect);
                        hitboxes.push(rect, CardAction::Invoke(n.id, key.clone()));
                        x += w + 1;
                    }
                }
            });
            if drawn.is_err() {
                window = None;
                continue;
            }

            for input in pointer.wait(events, Duration::from_millis(100))? {
                match input {
                    Input::Click(Click::Left, pos) => match hitboxes.at(pos).map(|h| h.1) {
                        Some(CardAction::Default(id)) => {
                            let has_default = cards.iter().any(|c| c.notification.id == id && c.notification.actions.iter().any(|(k, _)| k == "default"));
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
                        None => {}
                    },
                    Input::Click(Click::Right, pos) => {
                        if let Some((_, CardAction::Default(id) | CardAction::Invoke(id, _))) = hitboxes.at(pos) {
                            self.close(&[id], 2);
                        }
                    }
                    Input::Click(Click::Middle, _) => {
                        let ids: Vec<u32> = self.handle.lock().active.iter().map(|n| n.id).collect();
                        self.close(&ids, 2);
                    }
                    Input::Closed => window = None,
                    _ => {}
                }
            }
        }
        Ok(())
    }
}
