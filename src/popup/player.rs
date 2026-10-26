use std::time::Duration;

use raclettui::events::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Content, Ctx, Draw, Flow, clock, gauge};
use crate::services::mpris;
use crate::ui::{self, Click};

pub struct Player;

#[derive(Clone)]
pub enum Action {
    Control(&'static str),
    /// Seek to a fraction of the track.
    SeekTo(f32),
    Cycle,
}

impl Player {
    fn act(&self, ctx: &Ctx, action: Action) {
        let s = &ctx.services;
        let (bus, position, length) = {
            let status = s.shared.lock();
            let Some(p) = status.player.current() else { return };
            (p.bus.clone(), p.position, p.length)
        };
        match action {
            Action::Control(method) => s.act(&s.player, move || mpris::control(&bus, method)),
            Action::SeekTo(fraction) => {
                let (Some(length), position) = (length, position.unwrap_or_default()) else { return };
                let target = length.mul_f32(fraction);
                let offset = target.as_secs() as i64 - position.as_secs() as i64;
                s.act(&s.player, move || mpris::seek(&bus, offset));
            }
            Action::Cycle => {
                s.shared.lock().player.cycle();
            }
        }
    }
}

impl Content for Player {
    type Action = Action;

    fn title(&self) -> String {
        "player".into()
    }

    fn size(&self) -> (u16, u16) {
        (48, 10)
    }

    fn draw(&mut self, f: &mut Frame, area: Rect, d: &mut Draw<Action>) {
        let theme = *d.theme;
        let players = &d.status.player;
        let Some(p) = players.current() else {
            f.render_widget(Paragraph::new("nothing is playing").centered().style(Style::new().fg(theme.dim)), area);
            return;
        };
        let w = area.width as usize;
        let index = players.list.iter().position(|x| x.bus == p.bus).unwrap_or(0) + 1;
        let lines = vec![
            Line::from(vec![
                d.colored(format!("{} ", d.icons.music), theme.magenta),
                d.dim(format!("{} ({index}/{})", p.identity, players.list.len())),
            ]),
            Line::from(Span::styled(
                ui::ellipsize(if p.title.is_empty() { "unknown title" } else { &p.title }, w),
                Style::new().fg(theme.fg).add_modifier(Modifier::BOLD),
            )),
            Line::from(d.colored(ui::ellipsize(&p.artist, w), theme.accent)),
            Line::from(d.dim(ui::ellipsize(&p.album, w))),
        ];
        f.render_widget(Paragraph::new(lines), area);

        // progress
        let y = area.y + 5;
        if let Some(length) = p.length {
            let position = p.position.unwrap_or(Duration::ZERO).min(length);
            let (start, end) = (clock(position), clock(length));
            let bar_w = area.width.saturating_sub(start.len() as u16 + end.len() as u16 + 2);
            let fraction = position.as_secs_f32() / length.as_secs_f32().max(1.0);
            let mut spans = vec![d.dim(format!("{start} "))];
            spans.extend(gauge(bar_w, fraction, theme.accent, theme.border));
            spans.push(d.dim(format!(" {end}")));
            f.render_widget(Paragraph::new(Line::from(spans)), Rect::new(area.x, y, area.width, 1));
            // one hitbox per cell to seek by clicking the bar
            let bar_x = area.x + start.len() as u16 + 1;
            for i in 0..bar_w {
                d.hits.push(Rect::new(bar_x + i, y, 1, 1), Action::SeekTo(i as f32 / bar_w.max(1) as f32));
            }
        }

        // controls
        let icons = d.icons;
        let state = if p.playing() { icons.pause } else { icons.play };
        let width = 3 * 5 + 2;
        let mut x = area.x + area.width.saturating_sub(width) / 2;
        let y = area.y + 7;
        x += d.button(f, x, y, &format!(" {} ", icons.prev), Action::Control("Previous"), false) + 1;
        x += d.button(f, x, y, &format!(" {state} "), Action::Control("PlayPause"), true) + 1;
        d.button(f, x, y, &format!(" {} ", icons.next), Action::Control("Next"), false);
        if players.list.len() > 1 {
            d.button(f, area.right().saturating_sub(5), y, "tab", Action::Cycle, false);
        }
    }

    fn key(&mut self, key: &KeyEvent, ctx: &Ctx) -> Flow {
        let action = match key.code {
            KeyCode::Char(' ') | KeyCode::Enter => Action::Control("PlayPause"),
            KeyCode::Char('n') | KeyCode::Right => Action::Control("Next"),
            KeyCode::Char('p') | KeyCode::Left => Action::Control("Previous"),
            KeyCode::Tab => Action::Cycle,
            _ => return Flow::Continue,
        };
        self.act(ctx, action);
        Flow::Continue
    }

    fn click(&mut self, action: Action, _: Click, ctx: &Ctx) -> Flow {
        self.act(ctx, action);
        Flow::Continue
    }

    fn scroll(&mut self, _: Option<Action>, steps: i32, ctx: &Ctx) {
        let s = &ctx.services;
        let Some(bus) = s.shared.lock().player.current().map(|p| p.bus.clone()) else { return };
        s.act(&s.player, move || mpris::seek(&bus, -steps.signum() as i64 * 5));
    }
}
