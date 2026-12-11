//! Session actions: lock, monitors off, suspend, hibernate (when the
//! system can), log out, reboot, shut down. Logging out, rebooting and
//! shutting down count down from 5 first: a second click goes at once, any
//! other click or Esc cancels. In the launcher, typing one of them offers it.

use std::time::Duration;

use crate::widgets::kit::api::{Power as PowerState, Session, ShellAction};
use crate::widgets::kit::launcher::{Item, Query, fuzzy};
use crate::widgets::kit::prelude::*;

use crate::widgets::{LauncherMeta, Meta};

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "power",
    surfaces: &["bar", "popup"],
    launcher: Some(LauncherMeta { prefix: None, global: Some(true) }),
    params: r#"
hibernate = false   # offer hibernation even when logind says it can't
"#,
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    hibernate: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Lock,
    MonitorsOff,
    Suspend,
    Hibernate,
    Logout,
    Reboot,
    Poweroff,
}

impl Entry {
    fn label(self) -> &'static str {
        match self {
            Entry::Lock => "lock",
            Entry::MonitorsOff => "monitors off",
            Entry::Suspend => "suspend",
            Entry::Hibernate => "hibernate",
            Entry::Logout => "log out",
            Entry::Reboot => "reboot",
            Entry::Poweroff => "shut down",
        }
    }

    fn icon(self, icons: &Icons) -> &'static str {
        match self {
            Entry::Lock => icons.lock,
            Entry::MonitorsOff => icons.monitor_off,
            Entry::Suspend => icons.sleep,
            Entry::Hibernate => icons.hibernate,
            Entry::Logout => icons.logout,
            Entry::Reboot => icons.reboot,
            Entry::Poweroff => icons.power,
        }
    }

    /// Asks for confirmation: a second click.
    fn dangerous(self) -> bool {
        matches!(self, Entry::Logout | Entry::Reboot | Entry::Poweroff)
    }

    fn action(self) -> ShellAction {
        match self {
            Entry::Lock => ShellAction::Session(Session::Lock),
            Entry::MonitorsOff => ShellAction::PowerOffMonitors,
            Entry::Suspend => ShellAction::Session(Session::Suspend),
            Entry::Hibernate => ShellAction::Session(Session::Hibernate),
            Entry::Logout => ShellAction::Session(Session::Logout),
            Entry::Reboot => ShellAction::Session(Session::Reboot),
            Entry::Poweroff => ShellAction::Session(Session::Poweroff),
        }
    }
}

/// Seconds before a dangerous entry runs.
const COUNTDOWN: u32 = 5;

pub struct Power {
    entries: Vec<Entry>,
    selected: usize,
    params: Params,
    /// The entry counting down, and the seconds left.
    countdown: Option<(usize, u32)>,
}

impl Power {
    fn entries(params: &Params, can_hibernate: bool) -> Vec<Entry> {
        let mut entries = vec![Entry::Lock, Entry::MonitorsOff, Entry::Suspend];
        if params.hibernate || can_hibernate {
            entries.push(Entry::Hibernate);
        }
        entries.extend([Entry::Logout, Entry::Reboot, Entry::Poweroff]);
        entries
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, index: usize) {
        let Some(&entry) = self.entries.get(index) else { return };
        if entry.dangerous() && self.countdown.map(|(i, _)| i) != Some(index) {
            self.countdown = Some((index, COUNTDOWN));
            return;
        }
        self.countdown = None;
        let popups: Vec<_> = ctx.popups().map(|p| p.id).collect();
        popups.into_iter().for_each(|p| ctx.close_popup(p));
        ctx.act_or_log(entry.action());
    }
}

impl RashellWidget for Power {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<PowerState>();
        ctx.every(Duration::from_secs(1));
        let params: Params = ctx.params().unwrap_or_default();
        Power { entries: Self::entries(&params, false), params, selected: 0, countdown: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Theme => Redraw::Yes,
            Event::State(_) | Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                let can = ctx.state::<PowerState>().is_some_and(|p| p.can_hibernate);
                self.entries = Self::entries(&self.params, can);
                Redraw::Yes
            }
            Event::Timer(_) => {
                let Some((index, left)) = self.countdown else { return Redraw::No };
                if left <= 1 {
                    self.activate(ctx, index);
                } else {
                    self.countdown = Some((index, left - 1));
                }
                Redraw::Yes
            }
            Event::SurfaceOpened(id) if popup(ctx, id) => {
                self.selected = 0;
                self.countdown = None;
                Redraw::Yes
            }
            Event::SurfaceClosed(_) => {
                self.countdown = None;
                Redraw::No
            }
            Event::Click { surface, hit, .. } if popup(ctx, surface) => {
                match hit {
                    Some(i) if self.countdown.is_none_or(|(c, _)| c == i as usize) => {
                        self.selected = i as usize;
                        self.activate(ctx, i as usize);
                    }
                    // anything else cancels a countdown
                    _ => self.countdown = None,
                }
                Redraw::Yes
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => self.selected = self.selected.saturating_sub(1),
                    KeyCode::Down | KeyCode::Char('j') => self.selected = (self.selected + 1).min(self.entries.len() - 1),
                    KeyCode::Enter => self.activate(ctx, self.selected),
                    KeyCode::Esc if self.countdown.is_some() => self.countdown = None,
                    KeyCode::Esc => {
                        let popups: Vec<_> = ctx.popups().map(|p| p.id).collect();
                        popups.into_iter().for_each(|p| ctx.close_popup(p));
                    }
                    _ => return Redraw::No,
                }
                Redraw::Yes
            }
            Event::Click { .. } | Event::Activate { .. } => {
                let mut spec = PopupSpec::new(format!("{} Power", ctx.theme().icons().power), (30, self.entries.len() as u16 + 2));
                // Esc first cancels a countdown
                spec.esc_closes = false;
                ctx.toggle_popup(spec);
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        surface.extent(&[Span::raw(format!(" {} ", ctx.theme().icons().power))])
    }

    fn query(&mut self, _ctx: &mut Ctx<Self>, query: &Query) -> Vec<Item> {
        // only when asked for: no session actions in the empty list
        if query.text.chars().count() < 2 {
            return Vec::new();
        }
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(i, entry)| {
                let label = entry.label();
                let mut title: Vec<char> = label.chars().collect();
                title[0] = title[0].to_ascii_uppercase();
                let score = fuzzy(&query.text, label)?;
                Some(Item::new(i.to_string(), title.into_iter().collect::<String>()).subtitle("session").icon("⏻").score(score))
            })
            .collect()
    }

    fn activate(&mut self, ctx: &mut Ctx<Self>, item: &str, _action: &str) {
        // choosing it in the launcher is confirmation enough
        if let Some(entry) = item.parse::<usize>().ok().and_then(|i| self.entries.get(i)) {
            ctx.act_or_log(entry.action());
        }
    }

    fn render(&mut self, _ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        if !surface.is_popup() {
            ui.segment(buf, 0, 0, &[Span::styled(format!(" {} ", theme.icons().power), Style::new().fg(theme.red))], Some(0));
            return;
        }
        let icons = theme.icons();
        for (i, entry) in self.entries.iter().enumerate() {
            // what can't be undone is red
            let color = if entry.dangerous() { theme.red } else { theme.accent };
            let icon = Span::styled(entry.icon(icons), Style::new().fg(color));
            let detail = match self.countdown.filter(|(c, _)| *c == i) {
                Some((_, left)) => Span::styled(format!("in {left}s"), Style::new().fg(theme.red)),
                None => Span::raw(""),
            };
            ui.item(buf, Rect::new(0, i as u16, buf.area.width, 1), icon, ui.text(entry.label()), detail, i as u64, i == self.selected);
        }
        let hints = if self.countdown.is_some() { [(icons.enter, "now"), ("esc", "cancel")] } else { [(icons.enter, "run"), ("esc", "close")] };
        ui.hints(buf, buf.area.bottom().saturating_sub(1), &hints);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::messages::Input;
    use crate::widgets::kit::testing::{Harness, text};

    #[test]
    fn draws_at_any_size() {
        Harness::<Power>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Power>::new(r#"{"hibernate":true}"#).assert_popup_any_size();
    }

    /// `RASHELL_PREVIEW_DIR=/tmp/out cargo test popup_preview` writes it as a PNG.
    #[test]
    fn popup_preview() {
        let mut h = Harness::<Power>::new(r#"{"hibernate":true}"#);
        h.nerd();
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (30, 9));
        let title = format!("{} Power", h.ctx().theme().icons().power);
        h.preview(popup, &title, "power");
        h.render(popup);
        h.input(popup, Input::Click { x: 1, y: 5, button: Button::Left });
        h.preview(popup, &title, "power-countdown");
    }

    #[test]
    fn dangerous_entries_count_down() {
        let mut h = Harness::<Power>::new("{}");
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (28, 7));
        h.render(popup);
        h.input(popup, Input::Click { x: 1, y: 4, button: Button::Left });
        let rows = text(&h.render(popup));
        assert!(rows[4].contains("reboot") && rows[4].contains("in 5s"), "{rows:?}");
        h.event(Event::Timer(crate::widgets::kit::TimerId(1)));
        assert!(text(&h.render(popup))[4].contains("in 4s"));
        // Esc cancels
        h.input(popup, Input::Key(Key::new(KeyCode::Esc)));
        assert!(!text(&h.render(popup))[4].contains(" in "));
        // hibernation shows when the system can
        h.state(crate::widgets::kit::api::StateUpdate::Power(PowerState { can_hibernate: true, ..Default::default() }));
        assert!(h.widget().entries.contains(&Entry::Hibernate));
    }
}
