#!/usr/bin/env -S rashell widget run
//! The media player (MPRIS). Right or middle click plays/pauses, scroll
//! skips tracks, a click opens the player: progress (click to seek, scroll
//! to seek by 5 s), previous/play/next, Tab for the next player.
//!
//! ```rashell
//! name = "player"
//! api = 1
//! surfaces = ["bar", "popup"]
//! [params]
//! max_chars = 32
//! ```

use rashell_widget::api::media::{Control, Media, MediaAction};
use rashell_widget::prelude::*;
use rashell_widget::ui::{clock, ellipsize, gauge};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    max_chars: usize,
}

impl Default for Params {
    fn default() -> Self {
        Self { max_chars: 32 }
    }
}

const PREV: u64 = 1;
const PLAY: u64 = 2;
const NEXT: u64 = 3;
const CYCLE: u64 = 4;
const SEEK: u64 = 5;

struct Player {
    max_chars: usize,
    /// The progress bar of the last render, to seek by clicking it.
    seek_bar: Rect,
}

impl Player {
    fn label(&self, ctx: &Ctx<Self>) -> Option<Vec<Span<'static>>> {
        let p = ctx.state::<Media>()?.current()?;
        let theme = ctx.theme();
        let icons = theme.icons();
        let state = if p.playing() { icons.play } else { icons.pause };
        let mut text = p.title.clone();
        if !p.artist.is_empty() {
            text = format!("{text} - {}", p.artist);
        }
        if text.is_empty() {
            text = p.identity.clone();
        }
        Some(vec![
            Span::styled(format!(" {} {state} ", icons.music), Style::new().fg(theme.magenta)),
            Span::styled(format!("{} ", ellipsize(&text, self.max_chars)), theme.text()),
        ])
    }

    fn control(ctx: &mut Ctx<Self>, control: Control) {
        ctx.act_or_log(MediaAction::Control(None, control));
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let media = ctx.state::<Media>();
        let Some(p) = media.and_then(Media::current) else {
            buf.set_stringn(0, 0, "nothing is playing", area.width as usize, theme.dimmed());
            return;
        };
        let players = media.map_or(0, |m| m.players.len());
        let index = media.and_then(|m| m.players.iter().position(|x| x.id == p.id)).unwrap_or(0) + 1;
        let w = area.width as usize;
        let icons = theme.icons();
        let lines = [
            Line::from(vec![Span::styled(format!("{} ", icons.music), Style::new().fg(theme.magenta)), ui.dim(format!("{} ({index}/{players})", p.identity))]),
            Line::from(Span::styled(ellipsize(if p.title.is_empty() { "unknown title" } else { &p.title }, w), theme.text().add_modifier(Modifier::BOLD))),
            Line::from(Span::styled(ellipsize(&p.artist, w), Style::new().fg(theme.accent))),
            Line::from(ui.dim(ellipsize(&p.album, w))),
        ];
        for (y, line) in lines.iter().enumerate() {
            if (y as u16) < area.height {
                buf.set_line(0, y as u16, line, area.width);
            }
        }
        self.seek_bar = Rect::default();
        if let Some(length) = p.length.filter(|_| area.height > 5) {
            let position = p.position.unwrap_or(0).min(length);
            let (start, end) = (clock(position), clock(length));
            let bar_w = area.width.saturating_sub(start.len() as u16 + end.len() as u16 + 2);
            let mut spans = vec![ui.dim(format!("{start} "))];
            spans.extend(gauge(bar_w, position as f32 / length.max(1) as f32, theme.accent, theme.border));
            spans.push(ui.dim(format!(" {end}")));
            buf.set_line(0, 5, &Line::from(spans), area.width);
            self.seek_bar = Rect::new(start.len() as u16 + 1, 5, bar_w, 1).intersection(area);
            ui.hit(self.seek_bar, SEEK);
        }
        if area.height > 7 {
            let state = if p.playing() { icons.pause } else { icons.play };
            let mut x = area.width.saturating_sub(17) / 2;
            x += ui.button(buf, x, 7, &format!(" {} ", icons.prev), PREV, false) + 1;
            x += ui.button(buf, x, 7, &format!(" {state} "), PLAY, true) + 1;
            ui.button(buf, x, 7, &format!(" {} ", icons.next), NEXT, false);
            if players > 1 {
                ui.button(buf, area.width.saturating_sub(5), 7, "tab", CYCLE, false);
            }
        }
    }
}

impl RashellWidget for Player {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Media>();
        Player { max_chars: ctx.params::<Params>().unwrap_or_default().max_chars, seek_bar: Rect::default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) | Event::Theme => Redraw::Yes,
            Event::Params => {
                self.max_chars = ctx.params::<Params>().unwrap_or_default().max_chars;
                Redraw::Yes
            }
            Event::Click { surface, hit, pos, .. } if popup(ctx, surface) => {
                match hit {
                    Some(PREV) => Self::control(ctx, Control::Previous),
                    Some(PLAY) => Self::control(ctx, Control::PlayPause),
                    Some(NEXT) => Self::control(ctx, Control::Next),
                    Some(CYCLE) => ctx.act_or_log(MediaAction::Cycle),
                    Some(SEEK) => {
                        let player = ctx.state::<Media>().and_then(Media::current).cloned();
                        if let Some((length, position)) = player.and_then(|p| Some((p.length?, p.position.unwrap_or(0)))) {
                            let fraction = f64::from(pos.x.saturating_sub(self.seek_bar.x)) / f64::from(self.seek_bar.width.max(1));
                            let target = (length as f64 * fraction) as i64;
                            ctx.act_or_log(MediaAction::Seek(None, target - position as i64));
                        }
                    }
                    _ => {}
                }
                Redraw::No
            }
            Event::Scroll { surface, steps, .. } if popup(ctx, surface) => {
                ctx.act_or_log(MediaAction::Seek(None, -i64::from(steps.signum()) * 5000));
                Redraw::No
            }
            Event::Key { key, .. } => {
                match key.code {
                    KeyCode::Char(' ') | KeyCode::Enter => Self::control(ctx, Control::PlayPause),
                    KeyCode::Char('n') | KeyCode::Right => Self::control(ctx, Control::Next),
                    KeyCode::Char('p') | KeyCode::Left => Self::control(ctx, Control::Previous),
                    KeyCode::Tab => ctx.act_or_log(MediaAction::Cycle),
                    _ => {}
                }
                Redraw::No
            }
            Event::Click { button: Button::Right | Button::Middle, .. } => {
                Self::control(ctx, Control::PlayPause);
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                ctx.toggle_popup(PopupSpec::new("player", (46, 8)));
                Redraw::No
            }
            Event::Scroll { steps, .. } => {
                Self::control(ctx, if steps > 0 { Control::Next } else { Control::Previous });
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if surface.is_popup() {
            return surface.max;
        }
        match self.label(ctx) {
            Some(spans) => (rashell_widget::ui::width(&spans).min(surface.max.0), 1),
            None => (0, 0),
        }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.popup(ctx, buf, ui);
        } else if let Some(spans) = self.label(ctx) {
            ui.segment(buf, 0, 0, &spans, Some(0));
        }
    }
}

fn main() {
    rashell_widget::run::<Player>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::media::Player as MediaPlayer;
    use rashell_widget::api::StateUpdate;
    use rashell_widget::testing::{Harness, text};

    fn state() -> StateUpdate {
        let player = MediaPlayer {
            id: "org.mpris.MediaPlayer2.spotify".into(),
            identity: "Spotify".into(),
            status: "Playing".into(),
            title: "Song".into(),
            artist: "Band".into(),
            album: "Album".into(),
            art_url: None,
            position: Some(61_000),
            length: Some(180_000),
        };
        StateUpdate::Media(Media { current: Some(player.id.clone()), players: vec![player] })
    }

    #[test]
    fn draws_at_any_size() {
        Harness::<Player>::new("{}").assert_any_size().assert_popup_any_size();
        Harness::<Player>::new("{}").state(state()).assert_any_size().assert_popup_any_size();
    }

    #[test]
    fn shows_the_track() {
        let mut h = Harness::<Player>::new("{}");
        h.state(state());
        assert!(text(&h.render_bar((60, 1)))[0].contains("Song - Band"));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (46, 8));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("1:01") && shown.contains("3:00") && shown.contains("Spotify (1/1)"), "{shown}");
    }
}
