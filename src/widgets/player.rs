//! The media player (MPRIS). Right or middle click plays/pauses, scroll
//! skips tracks, a click opens the player: album art, progress (click to
//! seek, scroll to seek by 5 s), previous/play/next, and the players to
//! pick from (Tab or 1-9).

use std::path::PathBuf;

use crate::widgets::kit::api::media::{Control, Media, MediaAction};
use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::{clock, ellipsize, gauge};

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "player",
    surfaces: &["bar", "popup"],
    launcher: None,
    params: r#"
max_chars = 32
art = "image"    # album art: the picture itself, "blocks" for half-blocks, or "none"
"#,
};

#[derive(Deserialize)]
#[serde(default)]
struct Params {
    max_chars: usize,
    art: String,
}

impl Default for Params {
    fn default() -> Self {
        Self { max_chars: 32, art: "image".into() }
    }
}

/// Columns and rows of the album art in the popup.
const ART: (u16, u16) = (14, 7);
/// Hits of the player picker: `PICK + index`.
const PICK: u64 = 100;

/// A local file for an art URL: `file://` as is, `http(s)://` downloaded
/// into `cache` (the file name hashes the URL).
fn art_file(url: &str, cache: &std::path::Path) -> Option<(PathBuf, bool)> {
    if let Some(path) = url.strip_prefix("file://") {
        return Some((PathBuf::from(path), false));
    }
    if url.starts_with("https://") || url.starts_with("http://") {
        let hash = url.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
        return Some((cache.join(format!("{hash:016x}")), true));
    }
    None
}

pub enum Message {
    /// A cover was downloaded.
    Art(PathBuf),
}

const PREV: u64 = 1;
const PLAY: u64 = 2;
const NEXT: u64 = 3;
const SEEK: u64 = 5;

pub struct Player {
    max_chars: usize,
    art: String,
    /// The cover being shown or fetched.
    cover: Option<PathBuf>,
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

    /// Loads the current player's cover, downloading it first if needed.
    fn load_art(&mut self, ctx: &mut Ctx<Self>) {
        if self.art == "none" {
            return;
        }
        let url = ctx.state::<Media>().and_then(Media::current).and_then(|p| p.art_url.clone());
        let Some((path, remote)) = url.as_deref().and_then(|u| art_file(u, &ctx.data_dir())) else {
            self.cover = None;
            return;
        };
        if self.cover.as_ref() == Some(&path) {
            return;
        }
        self.cover = Some(path.clone());
        if !remote || path.is_file() {
            ctx.load_image(ImageSource::File(path.to_string_lossy().into_owned()));
            return;
        }
        let (url, sender) = (url.unwrap_or_default(), ctx.sender());
        std::thread::spawn(move || {
            let ok = std::process::Command::new("curl").args(["-fsSL", "--max-time", "15", "-o"]).arg(&path).arg(&url).status().is_ok_and(|s| s.success());
            if ok {
                sender.send(Message::Art(path));
            }
        });
    }

    fn control(ctx: &mut Ctx<Self>, control: Control) {
        ctx.act_or_log(MediaAction::Control(None, control));
    }

    fn popup(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        let media = ctx.state::<Media>();
        let Some(p) = media.and_then(Media::current) else {
            ui.empty(buf, area, theme.icons().music, "Nothing is playing");
            return;
        };
        let players = media.map_or(0, |m| m.players.len());
        let index = media.and_then(|m| m.players.iter().position(|x| x.id == p.id)).unwrap_or(0) + 1;
        // the cover on the left, when there is one
        let cover = self.cover.as_ref().and_then(|c| ctx.images_for_source(&ImageSource::File(c.to_string_lossy().into_owned()))).filter(|id| ctx.image_ready(*id) == Some(true));
        let text_x = match cover {
            Some(id) if area.width > ART.0 * 2 => {
                let rect = Rect::new(0, 0, ART.0, ART.1).intersection(area);
                if self.art == "image" { ui.image(buf, rect, id) } else { ui.image_blocks(buf, rect, id) }
                ART.0 + 2
            }
            // the margin rows have
            _ => 1,
        };
        let full = area;
        let area = Rect::new(text_x, 0, area.width.saturating_sub(text_x), area.height);
        let w = area.width as usize;
        let icons = theme.icons();
        let with_icon = |icon: &str, text: &str, style: Style| {
            let shown = if text.is_empty() { String::new() } else { ellipsize(text, w.saturating_sub(3)) };
            Line::from(vec![Span::styled(format!("{icon}  "), Style::new().fg(theme.accent)), Span::styled(shown, style)])
        };
        let lines = [
            Line::from(vec![Span::styled(format!("{}  ", icons.music), Style::new().fg(theme.accent)), ui.dim(format!("{} · {index}/{players}", p.identity))]),
            Line::from(Span::styled(ellipsize(if p.title.is_empty() { "Unknown title" } else { &p.title }, w), theme.text().add_modifier(Modifier::BOLD))),
            if p.artist.is_empty() { Line::default() } else { with_icon(icons.artist, &p.artist, theme.text()) },
            if p.album.is_empty() { Line::default() } else { with_icon(icons.album, &p.album, theme.dimmed()) },
        ];
        for (y, line) in lines.iter().enumerate() {
            if (y as u16) < area.height {
                buf.set_line(area.x, y as u16, line, area.width);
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
            buf.set_line(area.x, 5, &Line::from(spans), area.width);
            self.seek_bar = Rect::new(area.x + start.len() as u16 + 1, 5, bar_w, 1).intersection(area);
            ui.hit(self.seek_bar, SEEK);
        }
        if area.height > 7 {
            let state = if p.playing() { icons.pause } else { icons.play };
            let mut x = area.x + area.width.saturating_sub(17) / 2;
            x += ui.button(buf, x, 7, &format!(" {} ", icons.prev), PREV, false) + 1;
            x += ui.button(buf, x, 7, &format!(" {state} "), PLAY, true) + 1;
            ui.button(buf, x, 7, &format!(" {} ", icons.next), NEXT, false);
        }
        // the players to pick from
        if let Some(media) = media.filter(|m| m.players.len() > 1 && full.height > 10) {
            let mut x = 1;
            for (i, player) in media.players.iter().enumerate() {
                let label = format!("{} {}", i + 1, ellipsize(&player.identity, 14));
                x += ui.button(buf, x, 9, &label, PICK + i as u64, player.id == p.id) + 1;
            }
        }
        let mut hints = vec![("space", "play"), ("←→", "skip")];
        if players > 1 {
            hints.push(("tab", "next player"));
        }
        ui.hints(buf, full.bottom().saturating_sub(1), &hints);
    }
}

impl RashellWidget for Player {
    type Message = Message;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Media>();
        let params = ctx.params::<Params>().unwrap_or_default();
        Player { max_chars: params.max_chars, art: params.art, cover: None, seek_bar: Rect::default() }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, surface: SurfaceId| ctx.surface(surface).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::State(_) => {
                self.load_art(ctx);
                Redraw::Yes
            }
            Event::Message(Message::Art(path)) => {
                if self.cover.as_ref() == Some(&path) {
                    ctx.load_image(ImageSource::File(path.to_string_lossy().into_owned()));
                }
                Redraw::No
            }
            Event::Theme | Event::ImageLoaded { .. } => Redraw::Yes,
            Event::Params => {
                let params = ctx.params::<Params>().unwrap_or_default();
                (self.max_chars, self.art) = (params.max_chars, params.art);
                self.cover = None;
                self.load_art(ctx);
                Redraw::Yes
            }
            Event::Click { surface, hit, pos, .. } if popup(ctx, surface) => {
                match hit {
                    Some(PREV) => Self::control(ctx, Control::Previous),
                    Some(PLAY) => Self::control(ctx, Control::PlayPause),
                    Some(NEXT) => Self::control(ctx, Control::Next),
                    Some(hit) if hit >= PICK => {
                        if let Some(player) = ctx.state::<Media>().and_then(|m| m.players.get((hit - PICK) as usize)).cloned() {
                            ctx.act_or_log(MediaAction::Select(player.id));
                        }
                    }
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
                    KeyCode::Char(c @ '1'..='9') => {
                        if let Some(player) = ctx.state::<Media>().and_then(|m| m.players.get(c as usize - '1' as usize)).cloned() {
                            ctx.act_or_log(MediaAction::Select(player.id));
                        }
                    }
                    _ => {}
                }
                Redraw::No
            }
            Event::Click { button: Button::Right | Button::Middle, .. } => {
                Self::control(ctx, Control::PlayPause);
                Redraw::No
            }
            Event::Click { .. } | Event::Activate { .. } => {
                ctx.toggle_popup(PopupSpec::new(format!("{} Player", ctx.theme().icons().music), (62, 12)));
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
            Some(spans) => surface.extent(&spans),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::api::media::Player as MediaPlayer;
    use crate::widgets::kit::api::StateUpdate;
    use crate::widgets::kit::testing::{Harness, text};

    fn state() -> StateUpdate {
        let player = MediaPlayer {
            id: "org.mpris.MediaPlayer2.spotify".into(),
            identity: "Spotify".into(),
            status: "Playing".into(),
            title: "Song".into(),
            artist: "Band".into(),
            album: "Album".into(),
            art_url: None,
            url: None,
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
        assert!(shown.contains("1:01") && shown.contains("3:00") && shown.contains("Spotify · 1/1"), "{shown}");
    }

    #[test]
    fn covers_and_the_picker() {
        let cache = std::path::Path::new("/cache");
        assert_eq!(art_file("file:///music/a.jpg", cache), Some((PathBuf::from("/music/a.jpg"), false)));
        let (remote, download) = art_file("https://i.scdn.co/image/x", cache).unwrap();
        assert!(download && remote.starts_with("/cache"));
        assert_eq!(art_file("data:abc", cache), None);
        // two players: a picker row
        let StateUpdate::Media(mut media) = state() else { unreachable!() };
        let mut other = media.players[0].clone();
        (other.id, other.identity) = ("org.mpris.MediaPlayer2.mpv".into(), "mpv".into());
        media.players.push(other);
        let mut h = Harness::<Player>::new("{}");
        h.state(StateUpdate::Media(media));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (62, 12));
        let shown = text(&h.render(popup));
        assert!(shown[9].contains("1 Spotify") && shown[9].contains("2 mpv") && shown[11].contains("next player"), "{shown:?}");
        h.nerd();
        let title = format!("{} Player", h.ctx().theme().icons().music);
        h.preview(popup, &title, "player");
        h.assert_popup_any_size();
    }
}
