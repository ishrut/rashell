#!/usr/bin/env -S rashell widget run
//! Notifications: the count, and do not disturb. Right click toggles do
//! not disturb. Click for the notification center: `j`/`k` or the wheel
//! move, Enter runs a notification's default action, `x` or a right click
//! dismisses it, `d` toggles do not disturb, `h` silences for an hour, `c`
//! clears all.
//!
//! ```rashell
//! name = "notifications"
//! api = 1
//! surfaces = ["bar", "popup"]
//! ```

use rashell_widget::api::notifications::{NotificationAction, Notifications};
use rashell_widget::prelude::*;
use rashell_widget::ui::ellipsize;

const DND: u64 = u64::MAX;
const HOUR: u64 = u64::MAX - 1;
const CLEAR: u64 = u64::MAX - 2;
/// Hits of entries are `id`, their dismiss buttons `id | DISMISS`.
const DISMISS: u64 = 1 << 40;
/// Rows used by one entry: header, summary, body, spacing.
const ENTRY_ROWS: u16 = 4;

#[derive(Default)]
struct Center {
    selected: usize,
    offset: usize,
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

    fn selected_id(&self, ctx: &Ctx<Self>) -> Option<u32> {
        ctx.state::<Notifications>()?.history.get(self.selected).map(|n| n.id)
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let Some(center) = ctx.state::<Notifications>().filter(|n| n.available) else {
            buf.set_stringn(0, 0, "the notification daemon is not running", area.width as usize, theme.text());
            if area.height > 1 {
                buf.set_stringn(0, 1, "start it with `rashell notifyd`", area.width as usize, theme.dimmed());
            }
            return;
        };
        let now = now();
        let dnd = match center.dnd_until.filter(|_| center.dnd) {
            Some(until) => format!("silent for {}m", ((until - now).max(0) + 59) / 60),
            None if center.dnd => "do not disturb: on".into(),
            None => "do not disturb: off".into(),
        };
        let mut x = ui.button(buf, 0, 0, &dnd, DND, center.dnd) + 1;
        x += ui.button(buf, x, 0, "1h", HOUR, false);
        let _ = x;
        if !center.history.is_empty() {
            ui.button(buf, area.width.saturating_sub(11), 0, "clear all", CLEAR, false);
        }
        let visible = (area.height.saturating_sub(2) / ENTRY_ROWS).max(1) as usize;
        self.selected = self.selected.min(center.history.len().saturating_sub(1));
        rashell_widget::ui::scroll_offset(&mut self.offset, self.selected, visible);
        let w = area.width as usize;
        for (row, (i, entry)) in center.history.iter().enumerate().skip(self.offset).take(visible).enumerate() {
            let y = 2 + row as u16 * ENTRY_ROWS;
            if y >= area.height {
                break;
            }
            let color = if entry.urgency >= 2 { theme.red } else { theme.accent };
            let when = age(entry.time, now);
            let header = Line::from(vec![Span::styled(ellipsize(&entry.app, w.saturating_sub(when.len() + 5)), Style::new().fg(color)), ui.dim(format!(" · {when}"))]);
            let rect = Rect::new(0, y, area.width.saturating_sub(3), 3.min(area.height - y));
            let body = entry.body.split_whitespace().collect::<Vec<_>>().join(" ");
            if i == self.selected {
                buf.set_style(rect, theme.hover());
            }
            buf.set_line(0, y, &header, area.width);
            ui.button(buf, area.width.saturating_sub(3), y, "×", u64::from(entry.id) | DISMISS, false);
            if y + 1 < area.height {
                buf.set_stringn(0, y + 1, ellipsize(&entry.summary, w), w, theme.text().add_modifier(Modifier::BOLD));
            }
            if y + 2 < area.height {
                buf.set_stringn(0, y + 2, ellipsize(&body, w), w, theme.dimmed());
            }
            ui.hit(rect, u64::from(entry.id));
        }
        if center.history.is_empty() && area.height > 2 {
            buf.set_stringn(0, 2, "no notifications", w, theme.dimmed());
        }
    }
}

impl RashellWidget for Center {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Notifications>();
        Center::default()
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        let dnd = ctx.state::<Notifications>().is_some_and(|n| n.dnd);
        match event {
            Event::State(_) | Event::Theme | Event::Timer(_) => Redraw::Yes,
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                self.selected = 0;
                Redraw::Yes
            }
            Event::Click { surface, hit: Some(hit), button, .. } if popup(ctx, surface) => {
                match hit {
                    DND => ctx.act_or_log(NotificationAction::SetDnd(!dnd)),
                    HOUR => ctx.act_or_log(NotificationAction::DndFor(60)),
                    CLEAR => ctx.act_or_log(NotificationAction::Clear),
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
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected += 1,
                    KeyCode::Enter => {
                        if let Some(id) = self.selected_id(ctx) {
                            ctx.act_or_log(NotificationAction::Invoke(id, "default".into()));
                        }
                    }
                    KeyCode::Char('x') | KeyCode::Delete => {
                        if let Some(id) = self.selected_id(ctx) {
                            ctx.act_or_log(NotificationAction::Dismiss(id));
                        }
                    }
                    KeyCode::Char('d') => ctx.act_or_log(NotificationAction::SetDnd(!dnd)),
                    KeyCode::Char('h') => ctx.act_or_log(NotificationAction::DndFor(60)),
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
                ctx.toggle_popup(PopupSpec::new("notifications", (54, 22)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        ((Span::raw(Self::label(ctx).0).width() as u16).min(surface.max.0), 1)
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

fn main() {
    rashell_widget::run::<Center>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::notifications::Notification;
    use rashell_widget::api::StateUpdate;
    use rashell_widget::testing::{Harness, text};

    fn state() -> StateUpdate {
        let n = |id, app: &str| Notification { id, app: app.into(), summary: format!("from {app}"), body: "body text".into(), time: now() - 120, urgency: 1, actions: vec![] };
        StateUpdate::Notifications(Notifications { available: true, dnd: false, dnd_until: None, history: vec![n(2, "mail"), n(1, "chat")] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Center>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Center>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn lists_notifications() {
        let mut h = Harness::<Center>::new("{}");
        h.state(state());
        assert!(text(&h.render_bar((20, 1)))[0].contains('2'));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (54, 22));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("mail · 2m ago") && shown.contains("from chat"), "{shown}");
        assert_eq!(age(100, 100 + 7200), "2h ago");
    }
}
