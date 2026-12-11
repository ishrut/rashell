//! Notifications: the count, and do not disturb. Right click toggles do
//! not disturb. Click for the notification center, grouped by
//! application:
//!
//! - `j`/`k`, the arrows or the wheel move;
//! - Enter runs a notification's default action, or folds a group;
//! - Space folds the group under the cursor;
//! - `x` or Delete dismisses a notification, or a whole group;
//! - `d` toggles do not disturb, `h` silences for an hour, `m` until
//!   morning, `c` clears all.

use std::collections::HashSet;

use crate::widgets::kit::api::notifications::{Notification, NotificationAction, Notifications};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::ellipsize;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "notifications",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
morning = "07:00"   # when "until morning" ends
"#,
};

const DND: u64 = u64::MAX;
const HOUR: u64 = u64::MAX - 1;
const CLEAR: u64 = u64::MAX - 2;
const MORNING: u64 = u64::MAX - 3;
/// Hits of notifications are their id, their dismiss buttons `id | DISMISS`,
/// group headers `index | GROUP`.
const DISMISS: u64 = 1 << 40;
const GROUP: u64 = 1 << 41;
/// Rows of a notification: summary, body, spacing.
const NOTE_ROWS: u16 = 3;
/// Rows of the preview of a notification's picture file (a screenshot).
const PREVIEW_ROWS: u16 = 8;

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    morning: String,
}

impl Default for Params {
    fn default() -> Self {
        Self { morning: "07:00".into() }
    }
}

/// A row of the center.
#[derive(Debug, Clone, PartialEq)]
enum Row {
    /// An application's header: its name, how many, folded.
    Group { app: String, count: usize, folded: bool },
    Note(Notification),
}

impl Row {
    /// Rows it takes: a notification with a loaded preview takes more.
    fn height(&self, ctx: &Ctx<Center>) -> u16 {
        match self {
            Row::Group { .. } => 1,
            Row::Note(n) => NOTE_ROWS + if preview(ctx, n).is_some() { PREVIEW_ROWS } else { 0 },
        }
    }
}

/// Whether a notification's picture is an image file, like a screenshot,
/// rather than an application icon.
fn is_picture_file(icon: &str) -> bool {
    let lower = icon.to_ascii_lowercase();
    icon.starts_with('/') && [".png", ".jpg", ".jpeg"].iter().any(|e| lower.ends_with(e))
}

/// The loaded picture file of a notification, shown as a preview.
fn preview(ctx: &Ctx<Center>, n: &Notification) -> Option<ImageId> {
    let icon = n.icon.as_deref().filter(|i| is_picture_file(i))?;
    ctx.images_for_source(&source(icon)).filter(|id| ctx.image_ready(*id) == Some(true))
}

/// The rows: applications in the order of their latest notification.
fn rows(history: &[Notification], folded: &HashSet<String>) -> Vec<Row> {
    let mut apps: Vec<&str> = Vec::new();
    for n in history {
        if !apps.contains(&n.app.as_str()) {
            apps.push(&n.app);
        }
    }
    let mut rows = Vec::new();
    for app in apps {
        let notes: Vec<&Notification> = history.iter().filter(|n| n.app == app).collect();
        let is_folded = folded.contains(app);
        rows.push(Row::Group { app: app.to_string(), count: notes.len(), folded: is_folded });
        if !is_folded {
            rows.extend(notes.into_iter().map(|n| Row::Note(n.clone())));
        }
    }
    rows
}

#[derive(Default)]
pub struct Center {
    params: Params,
    selected: usize,
    /// First row shown.
    offset: usize,
    folded: HashSet<String>,
}

fn age(time: i64, now: i64) -> String {
    let secs = (now - time).max(0);
    match secs {
        0..60 => "now".into(),
        60..3600 => format!("{}m ago", secs / 60),
        3600..86400 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86400),
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The picture of a notification.
fn source(icon: &str) -> ImageSource {
    if icon.starts_with('/') { ImageSource::File(icon.to_string()) } else { ImageSource::Icon(icon.to_string()) }
}

impl Center {
    fn label(ctx: &Ctx<Self>) -> (String, Color) {
        let theme = ctx.theme();
        let icons = theme.icons();
        match ctx.state::<Notifications>().filter(|n| n.available) {
            None => (format!(" {} ", icons.bell), theme.border),
            Some(n) => {
                let (icon, color) = if n.dnd { (icons.dnd, theme.dim) } else { (icons.bell, theme.cyan) };
                let count = n.history.len();
                (if count > 0 { format!(" {icon} {count} ") } else { format!(" {icon} ") }, color)
            }
        }
    }

    fn rows(&self, ctx: &Ctx<Self>) -> Vec<Row> {
        ctx.state::<Notifications>().map(|n| rows(&n.history, &self.folded)).unwrap_or_default()
    }

    fn fold(&mut self, app: &str) {
        if !self.folded.remove(app) {
            self.folded.insert(app.to_string());
        }
    }

    fn morning(&self) -> NotificationAction {
        let (hour, minute) = self.params.morning.split_once(':').and_then(|(h, m)| Some((h.parse().ok()?, m.parse().ok()?))).unwrap_or((7, 0));
        NotificationAction::DndUntil { hour, minute }
    }

    /// Enter, or a click, on a row.
    fn open(&mut self, ctx: &mut Ctx<Self>, row: Option<Row>) {
        match row {
            Some(Row::Group { app, .. }) => self.fold(&app),
            Some(Row::Note(n)) => ctx.act_or_log(NotificationAction::Invoke(n.id, "default".into())),
            None => {}
        }
    }

    /// Dismisses a notification, or a whole group.
    fn dismiss(&mut self, ctx: &mut Ctx<Self>, row: Option<Row>) {
        match row {
            Some(Row::Group { app, .. }) => {
                let ids: Vec<u32> = ctx.state::<Notifications>().map(|n| n.history.iter().filter(|n| n.app == app).map(|n| n.id).collect()).unwrap_or_default();
                for id in ids {
                    ctx.act_or_log(NotificationAction::Dismiss(id));
                }
            }
            Some(Row::Note(n)) => ctx.act_or_log(NotificationAction::Dismiss(n.id)),
            None => {}
        }
    }

    fn load_icons(&self, ctx: &mut Ctx<Self>) {
        let icons: Vec<String> = ctx.state::<Notifications>().map(|n| n.history.iter().filter_map(|n| n.icon.clone()).collect()).unwrap_or_default();
        for icon in icons {
            ctx.load_image(source(&icon));
        }
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let icons = theme.icons();
        let Some(center) = ctx.state::<Notifications>().filter(|n| n.available) else {
            ui.empty(buf, area, icons.dnd, "The notification daemon is not running");
            return;
        };
        let now = now();
        let dnd = match center.dnd_until.filter(|_| center.dnd) {
            Some(until) => {
                let left = (until - now).max(0);
                if left > 3600 { format!("silent for {}h", (left + 1799) / 3600) } else { format!("silent for {}m", (left + 59) / 60) }
            }
            None if center.dnd => "silent".into(),
            None => "notify".into(),
        };
        let bell = if center.dnd { icons.dnd } else { icons.bell };
        let mut x = 1 + ui.button(buf, 1, 0, &format!("{bell} {dnd}"), DND, center.dnd) + 1;
        x += ui.button(buf, x, 0, &format!("{} 1h", icons.clock), HOUR, false) + 1;
        ui.button(buf, x, 0, &format!("{} morning", icons.sun), MORNING, false);
        if !center.history.is_empty() {
            let clear = format!("{} clear", icons.trash);
            ui.button(buf, area.width.saturating_sub(clear.chars().count() as u16 + 3), 0, &clear, CLEAR, false);
        }

        let rows = rows(&center.history, &self.folded);
        self.selected = self.selected.min(rows.len().saturating_sub(1));
        // rows above the selection scroll out of view
        let room = area.height.saturating_sub(4);
        if self.selected < self.offset {
            self.offset = self.selected;
        }
        while self.offset < self.selected && rows[self.offset..=self.selected].iter().map(|r| r.height(ctx)).sum::<u16>() > room {
            self.offset += 1;
        }
        let w = area.width as usize;
        let mut y = 2;
        let list_end = area.height.saturating_sub(2);
        for (i, row) in rows.iter().enumerate().skip(self.offset) {
            if y >= list_end {
                break;
            }
            let selected = i == self.selected;
            match row {
                Row::Group { app, count, folded } => {
                    let arrow = if *folded { "▸" } else { "▾" };
                    let line = Line::from(vec![Span::styled(format!("{arrow} {app}"), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)), ui.dim(format!("  {count}"))]);
                    ui.row(buf, Rect::new(0, y, area.width.saturating_sub(3), 1), line, i as u64 | GROUP, selected);
                    ui.button(buf, area.width.saturating_sub(3), y, theme.icons().close, i as u64 | GROUP | DISMISS, false);
                }
                Row::Note(n) => {
                    let rect = Rect::new(0, y, area.width.saturating_sub(3), 2.min(area.height - y));
                    if selected {
                        buf.set_style(rect, theme.hover());
                    }
                    // the picture, when there is one: a preview below for
                    // picture files, an icon beside the text otherwise
                    let preview = preview(ctx, n);
                    let picture = n
                        .icon
                        .as_ref()
                        .filter(|_| preview.is_none())
                        .and_then(|i| ctx.images_for_source(&source(i)))
                        .filter(|id| ctx.image_ready(*id) == Some(true));
                    let text_x = match picture {
                        Some(id) => {
                            ui.image(buf, Rect::new(2, y, 4, 2).intersection(area), id);
                            7
                        }
                        // no picture: a bell, red when urgent
                        None => {
                            let color = if n.urgency >= 2 { theme.red } else { theme.accent };
                            buf.set_stringn(2, y, icons.bell, area.width.saturating_sub(2) as usize, Style::new().fg(color));
                            5
                        }
                    };
                    let text_w = w.saturating_sub(text_x as usize + 3);
                    let when = age(n.time, now);
                    let color = if n.urgency >= 2 { theme.red } else { theme.fg };
                    let summary = ellipsize(&n.summary, text_w.saturating_sub(when.len() + 2));
                    buf.set_line(text_x, y, &Line::from(vec![Span::styled(summary, Style::new().fg(color).add_modifier(Modifier::BOLD)), ui.dim(format!("  {when}"))]), text_w as u16);
                    ui.button(buf, area.width.saturating_sub(3), y, theme.icons().close, u64::from(n.id) | DISMISS, false);
                    if y + 1 < area.height {
                        let body = n.body.split_whitespace().collect::<Vec<_>>().join(" ");
                        buf.set_stringn(text_x, y + 1, ellipsize(&body, text_w), text_w, theme.dimmed());
                    }
                    if let Some(id) = preview {
                        let shown = Rect::new(2, y + 2, area.width.saturating_sub(5), PREVIEW_ROWS).intersection(area);
                        if !shown.is_empty() {
                            ui.image(buf, shown, id);
                        }
                    }
                    ui.hit(rect, u64::from(n.id));
                }
            }
            y += row.height(ctx);
        }
        if center.history.is_empty() {
            ui.empty(buf, Rect::new(0, 2, area.width, list_end.saturating_sub(2)), icons.bell, "No notifications");
        }
        ui.hints(buf, area.bottom().saturating_sub(1), &[(icons.enter, "open"), ("x", "dismiss"), ("space", "fold"), ("d", "silence")]);
    }
}

impl RashellWidget for Center {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Notifications>();
        Center { params: ctx.params().unwrap_or_default(), ..Center::default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        let dnd = ctx.state::<Notifications>().is_some_and(|n| n.dnd);
        match event {
            Event::State(_) => {
                self.load_icons(ctx);
                Redraw::Yes
            }
            Event::Theme | Event::Timer(_) | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                Redraw::No
            }
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                self.selected = 0;
                self.offset = 0;
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(hit), button, .. } if popup(ctx, surface) => {
                let rows = self.rows(ctx);
                match hit {
                    DND => ctx.act_or_log(NotificationAction::SetDnd(!dnd)),
                    HOUR => ctx.act_or_log(NotificationAction::DndFor(60)),
                    MORNING => ctx.act_or_log(self.morning()),
                    CLEAR => ctx.act_or_log(NotificationAction::Clear),
                    hit if hit & GROUP != 0 => {
                        let row = rows.get((hit & !(GROUP | DISMISS)) as usize).cloned();
                        if hit & DISMISS != 0 || button == Button::Right { self.dismiss(ctx, row) } else { self.open(ctx, row) }
                    }
                    id if id & DISMISS != 0 => ctx.act_or_log(NotificationAction::Dismiss((id & !DISMISS) as u32)),
                    id if button == Button::Left => ctx.act_or_log(NotificationAction::Invoke(id as u32, "default".into())),
                    id => ctx.act_or_log(NotificationAction::Dismiss(id as u32)),
                }
                Redraw::Yes
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                self.selected = (self.selected as i32 + steps).max(0) as usize;
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                let rows = self.rows(ctx);
                let current = rows.get(self.selected).cloned();
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(rows.len().saturating_sub(1)),
                    KeyCode::Home | KeyCode::Char('g') => self.selected = 0,
                    KeyCode::End | KeyCode::Char('G') => self.selected = rows.len().saturating_sub(1),
                    KeyCode::Enter => self.open(ctx, current),
                    KeyCode::Char(' ') => {
                        // the group of the row under the cursor
                        let app = match &current {
                            Some(Row::Group { app, .. }) => Some(app.clone()),
                            Some(Row::Note(n)) => Some(n.app.clone()),
                            None => None,
                        };
                        if let Some(app) = app {
                            self.fold(&app);
                            self.selected = self.rows(ctx).iter().position(|r| matches!(r, Row::Group { app: a, .. } if *a == app)).unwrap_or(0);
                        }
                    }
                    KeyCode::Char('x') | KeyCode::Delete => self.dismiss(ctx, current),
                    KeyCode::Char('d') => ctx.act_or_log(NotificationAction::SetDnd(!dnd)),
                    KeyCode::Char('h') => ctx.act_or_log(NotificationAction::DndFor(60)),
                    KeyCode::Char('m') => ctx.act_or_log(self.morning()),
                    KeyCode::Char('c') => ctx.act_or_log(NotificationAction::Clear),
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Click { button: Button::Right, .. } => {
                ctx.act_or_log(NotificationAction::SetDnd(!dnd));
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                ctx.toggle_popup(PopupSpec::new(format!("{} Notifications", ctx.theme().icons().bell), (56, 25)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        surface.extent(&[Span::raw(Self::label(ctx).0)])
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.popup(ctx, buf, ui);
        } else {
            let (label, color) = Self::label(ctx);
            ui.segment(buf, 0, 0, &[Span::styled(label, Style::new().fg(color))], Some(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::messages::Input;
    use crate::widgets::kit::testing::{Harness, text};

    fn note(id: u32, app: &str) -> Notification {
        Notification { id, app: app.into(), summary: format!("from {app} {id}"), body: "body text".into(), time: now() - 120, urgency: 1, actions: vec![], icon: None }
    }

    fn state() -> StateUpdate {
        StateUpdate::Notifications(Notifications { available: true, dnd: false, dnd_until: None, history: vec![note(3, "mail"), note(2, "chat"), note(1, "mail")] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Center>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Center>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn picture_files_get_a_preview() {
        assert!(is_picture_file("/home/a/Screenshot from 12-30.png"));
        assert!(is_picture_file("/tmp/x.JPG"));
        assert!(!is_picture_file("firefox"));
        assert!(!is_picture_file("/usr/share/icons/x.svg"));
        // a preview that isn't loaded takes no room, and drawing works at any size
        let shot = Notification { icon: Some("/nonexistent/shot.png".into()), ..note(9, "niri") };
        let mut h = Harness::<Center>::new("{}");
        h.state(StateUpdate::Notifications(Notifications { available: true, dnd: false, dnd_until: None, history: vec![shot] }));
        h.assert_popup_any_size();
    }

    #[test]
    fn groups_by_app() {
        let history = vec![note(3, "mail"), note(2, "chat"), note(1, "mail")];
        let shown: Vec<String> = rows(&history, &HashSet::new())
            .iter()
            .map(|r| match r {
                Row::Group { app, count, .. } => format!("{app}:{count}"),
                Row::Note(n) => n.id.to_string(),
            })
            .collect();
        assert_eq!(shown, ["mail:2", "3", "1", "chat:1", "2"]);
        let folded = HashSet::from(["mail".to_string()]);
        assert_eq!(rows(&history, &folded).len(), 3);
    }

    #[test]
    fn lists_and_folds_with_keys() {
        let mut h = Harness::<Center>::new("{}");
        h.state(state());
        assert!(text(&h.render_bar((20, 1)))[0].contains('3'));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (56, 25));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("▾ mail") && shown.contains("from chat 2") && shown.contains("2m ago"), "{shown}");
        h.nerd();
        let title = format!("{} Notifications", h.ctx().theme().icons().bell);
        h.preview(popup, &title, "notifications");
        // space on the first group folds it
        h.input(popup, Input::Key(Key::new(KeyCode::Char(' '))));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("▸ mail") && !shown.contains("from mail 3"), "{shown}");
        assert_eq!(age(100, 100 + 7200), "2h ago");
    }
}
