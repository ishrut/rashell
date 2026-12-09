#!/usr/bin/env -S rashell widget run
//! Synced lyrics of what plays. In the bar the current line, in its popup
//! and on the desktop the lines around it, the current one highlighted.
//!
//! Lyrics come from `.lrc` files: next to the track (`song.flac` →
//! `song.lrc`), or in `dirs` as `Artist - Title.lrc` or `Title.lrc`. With
//! `online = true` they are fetched from lrclib.net when there is no file,
//! which sends the track's title, artist, album and length there.
//!
//! ```rashell
//! name = "lyrics"
//! api = 1
//! surfaces = ["bar", "popup", "desktop"]
//! [params]
//! online = false        # ask lrclib.net when there's no .lrc file
//! dirs = ["~/.lyrics"]
//! width = 48            # cells of the current line in the bar
//! offset_ms = 0         # shifts the timing, positive shows lines later
//! ```

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rashell_widget::api::media::{Media, Player};
use rashell_widget::prelude::*;
use rashell_widget::serde_json::Value;
use rashell_widget::ui::ellipsize;

#[derive(Deserialize, Clone)]
#[serde(default)]
struct Params {
    online: bool,
    dirs: Vec<String>,
    width: u16,
    offset_ms: i64,
}

impl Default for Params {
    fn default() -> Self {
        Self { online: false, dirs: vec!["~/.lyrics".into()], width: 48, offset_ms: 0 }
    }
}

/// Lines with their start in milliseconds, in order. Plain lyrics (no
/// times) are kept with no start.
#[derive(Debug, Clone, Default, PartialEq)]
struct Lyrics {
    lines: Vec<(Option<i64>, String)>,
}

impl Lyrics {
    fn synced(&self) -> bool {
        self.lines.iter().any(|(t, _)| t.is_some())
    }

    /// The index of the line at `ms`.
    fn current(&self, ms: i64) -> Option<usize> {
        self.lines.iter().rposition(|(t, _)| t.is_some_and(|t| t <= ms))
    }
}

/// Parses LRC: `[mm:ss.xx]text`, several times per line allowed, and
/// `[offset:±ms]`. Text without times is kept as plain lyrics.
fn parse_lrc(text: &str) -> Lyrics {
    let mut offset = 0i64;
    let mut timed: Vec<(i64, String)> = Vec::new();
    let mut plain = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut times = Vec::new();
        while let Some(tag) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let (inside, after) = tag;
            if let Some(value) = inside.strip_prefix("offset:") {
                offset = value.trim().parse().unwrap_or(0);
            } else if let Some((m, s)) = inside.split_once(':')
                && let (Ok(m), Ok(s)) = (m.parse::<i64>(), s.parse::<f64>())
            {
                times.push(m * 60_000 + (s * 1000.0).round() as i64);
            }
            rest = after;
        }
        if times.is_empty() {
            if !line.trim_start().starts_with('[') {
                plain.push(line.trim().to_string());
            }
        } else {
            timed.extend(times.into_iter().map(|t| (t, rest.trim().to_string())));
        }
    }
    if timed.is_empty() {
        return Lyrics { lines: plain.into_iter().map(|l| (None, l)).collect() };
    }
    timed.sort_by_key(|(t, _)| *t);
    // a positive offset shows lines earlier
    Lyrics { lines: timed.into_iter().map(|(t, l)| (Some(t - offset), l)).collect() }
}

fn expand(path: &str) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
        None => PathBuf::from(path),
    }
}

/// Characters a file name can't have.
fn clean(name: &str) -> String {
    name.chars().map(|c| if matches!(c, '/' | '\0') { '_' } else { c }).collect()
}

/// The `.lrc` files that could hold a track's lyrics, most likely first.
fn candidates(player: &Player, dirs: &[String]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(path) = player.url.as_deref().and_then(|u| u.strip_prefix("file://")) {
        // URLs escape spaces and such
        let path = percent_decode(path);
        out.push(PathBuf::from(path).with_extension("lrc"));
    }
    for dir in dirs {
        let dir = expand(dir);
        if !player.artist.is_empty() {
            out.push(dir.join(format!("{} - {}.lrc", clean(&player.artist), clean(&player.title))));
        }
        out.push(dir.join(format!("{}.lrc", clean(&player.title))));
    }
    out
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(byte) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(byte);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Asks lrclib.net (blocking).
fn fetch_online(player: &Player) -> Option<Lyrics> {
    let mut url = format!("https://lrclib.net/api/get?artist_name={}&track_name={}", percent_encode(&player.artist), percent_encode(&player.title));
    if !player.album.is_empty() {
        url.push_str(&format!("&album_name={}", percent_encode(&player.album)));
    }
    if let Some(length) = player.length {
        url.push_str(&format!("&duration={}", length / 1000));
    }
    let out = std::process::Command::new("curl").args(["-fsSL", "--max-time", "10", "-A", "rashell-lyrics", &url]).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let answer: Value = rashell_widget::serde_json::from_slice(&out.stdout).ok()?;
    let text = answer["syncedLyrics"].as_str().filter(|t| !t.is_empty()).or(answer["plainLyrics"].as_str())?;
    Some(parse_lrc(text))
}

/// What identifies a track.
fn track_key(player: &Player) -> String {
    format!("{}\u{1}{}\u{1}{}", player.artist, player.title, player.album)
}

enum Message {
    Found(String, Option<Lyrics>),
}

struct LyricsWidget {
    params: Params,
    /// The track the lyrics are for, and them.
    track: String,
    lyrics: Option<Lyrics>,
    searching: bool,
    /// The player's position and when it was reported, to follow along.
    position: Option<(i64, Instant, bool)>,
}

impl LyricsWidget {
    fn player(ctx: &Ctx<Self>) -> Option<Player> {
        ctx.state::<Media>().and_then(Media::current).cloned()
    }

    fn follow(&mut self, ctx: &mut Ctx<Self>) {
        let Some(player) = Self::player(ctx) else {
            self.track.clear();
            self.lyrics = None;
            self.position = None;
            return;
        };
        self.position = player.position.map(|p| (p as i64, Instant::now(), player.playing()));
        let key = track_key(&player);
        if key == self.track {
            return;
        }
        self.track = key.clone();
        self.lyrics = None;
        if let Some(text) = candidates(&player, &self.params.dirs).iter().find_map(|p| std::fs::read_to_string(p).ok()) {
            self.lyrics = Some(parse_lrc(&text));
            return;
        }
        if self.params.online && !player.title.is_empty() {
            self.searching = true;
            let sender = ctx.sender();
            std::thread::spawn(move || sender.send(Message::Found(key, fetch_online(&player))));
        }
    }

    /// The position now, in milliseconds.
    fn now_ms(&self) -> Option<i64> {
        let (position, at, playing) = self.position?;
        let elapsed = if playing { at.elapsed().as_millis() as i64 } else { 0 };
        Some(position + elapsed - self.params.offset_ms)
    }

    fn current_line(&self) -> Option<&str> {
        let lyrics = self.lyrics.as_ref()?;
        let i = lyrics.current(self.now_ms()?)?;
        Some(lyrics.lines[i].1.as_str()).filter(|l| !l.is_empty())
    }

    fn spans(&self, ctx: &Ctx<Self>) -> Vec<Span<'static>> {
        let theme = ctx.theme();
        match self.current_line() {
            Some(line) => vec![Span::styled(format!(" {} ", ellipsize(line, self.params.width.saturating_sub(2) as usize)), Style::new().fg(theme.fg))],
            None => Vec::new(),
        }
    }
}

impl RashellWidget for LyricsWidget {
    type Message = Message;

    fn new(ctx: &mut Ctx<Self>) -> Self {
        ctx.subscribe::<Media>();
        // lines change between player updates
        ctx.every(Duration::from_millis(250));
        LyricsWidget { params: ctx.params().unwrap_or_default(), track: String::new(), lyrics: None, searching: false, position: None }
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<Message>) -> Redraw {
        match event {
            Event::State(_) => {
                self.follow(ctx);
                Redraw::Yes
            }
            Event::Message(Message::Found(key, lyrics)) => {
                self.searching = false;
                if key == self.track {
                    self.lyrics = lyrics;
                }
                Redraw::Yes
            }
            Event::Timer(_) => self.position.is_some_and(|(_, _, playing)| playing).into(),
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.track.clear();
                self.follow(ctx);
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Click { surface, .. } if ctx.surface(surface).is_some_and(SurfaceInfo::is_bar) => {
                ctx.toggle_popup(PopupSpec::new("lyrics", (52, 15)));
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn size(&self, ctx: &Ctx<Self>, surface: &SurfaceInfo) -> (u16, u16) {
        if !surface.is_bar() {
            return surface.max;
        }
        surface.extent(&self.spans(ctx))
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_bar() {
            ui.segment(buf, 0, 0, &self.spans(ctx), Some(0));
            return;
        }
        let theme = *ui.theme();
        let area = buf.area;
        if area.is_empty() {
            return;
        }
        let center = |text: &str| area.width.saturating_sub(text.chars().count() as u16) / 2;
        let message = |buf: &mut Buffer, text: &str| {
            buf.set_stringn(center(text), area.height / 2, text, area.width as usize, theme.dimmed());
        };
        let Some(lyrics) = self.lyrics.as_ref().filter(|l| !l.lines.is_empty()) else {
            let text = if Self::player(ctx).is_none() {
                "nothing plays"
            } else if self.searching {
                "looking for lyrics…"
            } else {
                "no lyrics for this track"
            };
            message(buf, text);
            return;
        };
        // the current line in the middle, the others around it
        let current = if lyrics.synced() { self.now_ms().and_then(|ms| lyrics.current(ms)) } else { None };
        let middle = area.height / 2;
        let first = current.unwrap_or(0) as i64 - i64::from(middle);
        for row in 0..area.height {
            let index = first + i64::from(row);
            let Some((_, line)) = usize::try_from(index).ok().and_then(|i| lyrics.lines.get(i)) else { continue };
            let text = ellipsize(line, area.width as usize);
            let style = if Some(index as usize) == current { Style::new().fg(theme.accent).add_modifier(Modifier::BOLD) } else { theme.dimmed() };
            buf.set_stringn(center(&text), row, &text, area.width as usize, style);
        }
    }
}

fn main() {
    rashell_widget::run::<LyricsWidget>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use rashell_widget::api::StateUpdate;
    use rashell_widget::testing::{Harness, text};

    const LRC: &str = "[ar:Band]\n[offset:+500]\n[00:01.00]first\n[00:05.50][00:20.00]chorus\n[00:10.25]second\n";

    fn player(url: Option<&str>) -> Player {
        Player {
            id: "p".into(),
            identity: "mpv".into(),
            status: "Playing".into(),
            title: "Song".into(),
            artist: "Band".into(),
            album: String::new(),
            art_url: None,
            url: url.map(String::from),
            position: Some(6_000),
            length: Some(30_000),
        }
    }

    #[test]
    fn parses_lrc() {
        let lyrics = parse_lrc(LRC);
        let lines: Vec<(Option<i64>, &str)> = lyrics.lines.iter().map(|(t, l)| (*t, l.as_str())).collect();
        assert_eq!(lines, [(Some(500), "first"), (Some(5000), "chorus"), (Some(9750), "second"), (Some(19500), "chorus")]);
        assert_eq!(lyrics.current(0), None);
        assert_eq!(lyrics.current(6000), Some(1));
        assert_eq!(lyrics.current(99_000), Some(3));
        let plain = parse_lrc("just\nwords");
        assert!(!plain.synced() && plain.lines.len() == 2);
    }

    #[test]
    fn finds_files() {
        let found = candidates(&player(Some("file:///music/My%20Band/song.flac")), &["/lyrics".into()]);
        assert_eq!(found[0], PathBuf::from("/music/My Band/song.lrc"));
        assert_eq!(found[1], PathBuf::from("/lyrics/Band - Song.lrc"));
        assert_eq!(percent_encode("a b&c"), "a%20b%26c");
    }

    #[test]
    fn follows_the_track() {
        let dir = std::env::temp_dir().join(format!("rashell-lyrics-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Band - Song.lrc"), LRC).unwrap();
        let mut h = Harness::<LyricsWidget>::new(&format!(r#"{{"dirs":["{}"]}}"#, dir.display()));
        h.state(StateUpdate::Media(Media { current: Some("p".into()), players: vec![player(None)] }));
        // 6 s in: the chorus
        assert!(text(&h.render_bar((60, 1)))[0].contains("chorus"));
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (52, 15));
        let shown = text(&h.render(popup)).join("\n");
        assert!(shown.contains("first") && shown.contains("second"), "{shown}");
        h.assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        Harness::<LyricsWidget>::new("{}").assert_any_size().assert_popup_any_size().assert_desktop_any_size();
        let _ = std::fs::remove_dir_all(dir);
    }
}
