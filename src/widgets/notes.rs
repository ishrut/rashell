//! Notes on the desktop: text you write, kept in a file so it survives
//! reboots. The panel shows it; a click opens an editor (the desktop gets
//! no keyboard, a popup does): type, Enter for a new line, the arrows,
//! Home and End to move, Esc to close. Every change is saved at once, and
//! edits made to the file elsewhere show up.
//!
//! ```toml
//! [[desktop]]
//! widget = "notes"
//! anchor = "top-left"
//! size = [40, 12]
//! ```

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use crate::widgets::kit::prelude::*;
use crate::widgets::kit::ui::ellipsize;

use crate::widgets::Meta;

/// The widget's name, surfaces and params defaults.
pub const META: Meta = Meta {
    name: "notes",
    surfaces: &["desktop", "popup"],
    launcher: None,
    params: r#"
title = ""   # a line above the notes, none when empty
file = ""    # where they're kept: empty for notes.txt in the widget's own folder
"#,
};

#[derive(Deserialize, Default)]
#[serde(default)]
struct Params {
    title: String,
    file: String,
}

/// The editor's size, in cells.
const EDITOR: (u16, u16) = (60, 18);

pub struct Notes {
    params: Params,
    /// The text, a line each.
    lines: Vec<String>,
    /// The cursor: a line, and a character in it.
    cursor: (usize, usize),
    /// The first wrapped row the editor shows.
    scroll: usize,
    /// The file's time when last read or written, to see edits made elsewhere.
    stamp: Option<SystemTime>,
    /// Why the last save failed.
    error: Option<String>,
}

/// Splits `line` into rows of `width` characters (one empty row for an
/// empty line).
fn wrap(line: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() || width == 0 {
        return vec![String::new()];
    }
    chars.chunks(width).map(|c| c.iter().collect()).collect()
}

impl Notes {
    fn path(&self, ctx: &Ctx<Self>) -> PathBuf {
        match self.params.file.trim() {
            "" => ctx.data_dir().join("notes.txt"),
            file => match file.strip_prefix("~/") {
                Some(rest) => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(rest),
                None => PathBuf::from(file),
            },
        }
    }

    fn modified(path: &std::path::Path) -> Option<SystemTime> {
        std::fs::metadata(path).and_then(|m| m.modified()).ok()
    }

    /// Reads the file (no file: no notes).
    fn load(&mut self, ctx: &Ctx<Self>) {
        let path = self.path(ctx);
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        self.lines = text.split('\n').map(String::from).collect();
        if self.lines.len() > 1 && self.lines.last().is_some_and(String::is_empty) {
            self.lines.pop();
        }
        self.stamp = Self::modified(&path);
        let line = self.cursor.0.min(self.lines.len() - 1);
        self.cursor = (line, self.cursor.1.min(self.lines[line].chars().count()));
    }

    /// Writes the file.
    fn save(&mut self, ctx: &Ctx<Self>) {
        let path = self.path(ctx);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut text = self.lines.join("\n");
        text.push('\n');
        self.error = std::fs::write(&path, text).err().map(|e| format!("not saved: {e}"));
        self.stamp = Self::modified(&path);
    }

    fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// The byte offset of character `col` in line `line`.
    fn byte(&self, line: usize, col: usize) -> usize {
        self.lines[line].char_indices().nth(col).map_or(self.lines[line].len(), |(i, _)| i)
    }

    /// Edits the text with a key; returns whether it changed.
    fn key(&mut self, key: &Key) -> bool {
        let (line, col) = self.cursor;
        let len = |s: &Self, l: usize| s.lines[l].chars().count();
        match key.code {
            KeyCode::Char(c) if key.modifiers & (Key::CTRL | Key::ALT | Key::SUPER) == 0 => {
                let at = self.byte(line, col);
                self.lines[line].insert(at, c);
                self.cursor.1 += 1;
                return true;
            }
            KeyCode::Tab => {
                let at = self.byte(line, col);
                self.lines[line].insert_str(at, "    ");
                self.cursor.1 += 4;
                return true;
            }
            KeyCode::Enter => {
                let at = self.byte(line, col);
                let rest = self.lines[line].split_off(at);
                self.lines.insert(line + 1, rest);
                self.cursor = (line + 1, 0);
                return true;
            }
            KeyCode::Backspace if col > 0 => {
                let at = self.byte(line, col - 1);
                self.lines[line].remove(at);
                self.cursor.1 -= 1;
                return true;
            }
            KeyCode::Backspace if line > 0 => {
                let rest = self.lines.remove(line);
                let end = len(self, line - 1);
                self.lines[line - 1].push_str(&rest);
                self.cursor = (line - 1, end);
                return true;
            }
            KeyCode::Delete if col < len(self, line) => {
                let at = self.byte(line, col);
                self.lines[line].remove(at);
                return true;
            }
            KeyCode::Delete if line + 1 < self.lines.len() => {
                let next = self.lines.remove(line + 1);
                self.lines[line].push_str(&next);
                return true;
            }
            KeyCode::Left if col > 0 => self.cursor.1 -= 1,
            KeyCode::Left if line > 0 => self.cursor = (line - 1, len(self, line - 1)),
            KeyCode::Right if col < len(self, line) => self.cursor.1 += 1,
            KeyCode::Right if line + 1 < self.lines.len() => self.cursor = (line + 1, 0),
            KeyCode::Up if line > 0 => self.cursor = (line - 1, col.min(len(self, line - 1))),
            KeyCode::Down if line + 1 < self.lines.len() => self.cursor = (line + 1, col.min(len(self, line + 1))),
            KeyCode::Home => self.cursor.1 = 0,
            KeyCode::End => self.cursor.1 = len(self, line),
            _ => {}
        }
        false
    }

    /// The panel on the desktop: the notes, wrapped, in the theme's main
    /// color inside a border of it (the title in the border).
    fn draw_panel(&self, buf: &mut Buffer, ui: &mut Ui) {
        use ratatui::widgets::{Block, BorderType, Widget};
        let theme = *ui.theme();
        let mut block = Block::bordered().border_type(BorderType::Rounded).border_style(Style::new().fg(theme.accent));
        if !self.params.title.is_empty() {
            let title = ellipsize(&self.params.title, buf.area.width.saturating_sub(4) as usize);
            block = block.title(Span::styled(format!(" {title} "), Style::new().fg(theme.accent).add_modifier(Modifier::BOLD)));
        }
        let area = block.inner(buf.area);
        block.render(buf.area, buf);
        if self.text().trim().is_empty() {
            if !area.is_empty() {
                buf.set_stringn(area.x, area.y, "✎ click to write a note", area.width as usize, theme.dimmed());
            }
            return;
        }
        let rows = self.lines.iter().flat_map(|l| wrap(l, area.width as usize));
        for (y, row) in (area.y..area.bottom()).zip(rows) {
            buf.set_stringn(area.x, y, &row, area.width as usize, Style::new().fg(theme.accent));
        }
    }

    /// The editor: the notes wrapped, the cursor, a line of help.
    fn draw_editor(&mut self, ctx: &Ctx<Self>, buf: &mut Buffer, ui: &mut Ui) {
        let theme = *ui.theme();
        let area = buf.area;
        if area.is_empty() {
            return;
        }
        let width = area.width as usize;
        let rows = area.height.saturating_sub(1) as usize;
        // every wrapped row, and where the cursor falls among them
        let mut all: Vec<String> = Vec::new();
        let mut cursor = (0, 0);
        for (i, line) in self.lines.iter().enumerate() {
            let wrapped = wrap(line, width);
            if i == self.cursor.0 {
                let (row, x) = (self.cursor.1.checked_div(width).unwrap_or(0), self.cursor.1.checked_rem(width).unwrap_or(0));
                // at the end of a full row: the end of that row
                let (row, x) = if row == wrapped.len() && row > 0 { (row - 1, width) } else { (row, x) };
                cursor = (all.len() + row, x);
            }
            all.extend(wrapped);
        }
        // the cursor stays in view
        if cursor.0 < self.scroll {
            self.scroll = cursor.0;
        } else if rows > 0 && cursor.0 >= self.scroll + rows {
            self.scroll = cursor.0 + 1 - rows;
        }
        for (i, row) in all.iter().enumerate().skip(self.scroll).take(rows) {
            buf.set_stringn(area.x, area.y + (i - self.scroll) as u16, row, width, Style::new().fg(theme.accent));
        }
        let (cy, cx) = (cursor.0.saturating_sub(self.scroll), cursor.1.min(width.saturating_sub(1)));
        if cy < rows
            && let Some(cell) = buf.cell_mut((area.x + cx as u16, area.y + cy as u16))
        {
            cell.set_style(Style::new().fg(theme.bg).bg(theme.accent));
        }
        let help = match &self.error {
            Some(error) => Span::styled(error.clone(), Style::new().fg(theme.red)),
            None => Span::styled(format!("saved to {} · esc close", self.path(ctx).display()), theme.dimmed()),
        };
        buf.set_line(area.x, area.bottom() - 1, &Line::from(help), area.width);
    }
}

impl RashellWidget for Notes {
    type Message = ();

    fn new(ctx: &mut Ctx<Self>) -> Self {
        let mut notes = Notes { params: ctx.params().unwrap_or_default(), lines: vec![String::new()], cursor: (0, 0), scroll: 0, stamp: None, error: None };
        notes.load(ctx);
        // edits made to the file elsewhere
        ctx.every(Duration::from_secs(3));
        notes
    }

    fn update(&mut self, ctx: &mut Ctx<Self>, event: Event<()>) -> Redraw {
        let popup = |ctx: &Ctx<Self>, s: SurfaceId| ctx.surface(s).is_some_and(SurfaceInfo::is_popup);
        match event {
            Event::Timer(_) => {
                // not while editing: what is typed wins
                let changed = Self::modified(&self.path(ctx)) != self.stamp;
                if changed && ctx.popups().next().is_none() {
                    self.load(ctx);
                    return Redraw::Yes;
                }
                Redraw::No
            }
            Event::Params => {
                self.params = ctx.params().unwrap_or_default();
                self.load(ctx);
                Redraw::Yes
            }
            Event::Theme => Redraw::Yes,
            Event::Key { key, .. } => {
                if key.code == KeyCode::Esc {
                    let open: Vec<_> = ctx.popups().map(|p| p.id).collect();
                    open.into_iter().for_each(|p| ctx.close_popup(p));
                    return Redraw::Yes;
                }
                if self.key(&key) {
                    self.save(ctx);
                }
                Redraw::Yes
            }
            // a click on the panel opens the editor, in the middle of the screen
            Event::Click { surface, .. } if !popup(ctx, surface) => {
                let mut spec = PopupSpec::new(format!("{} Notes", ctx.theme().icons().pencil), EDITOR);
                spec.autoclose = false;
                spec.esc_closes = false;
                ctx.toggle_popup(spec);
                Redraw::No
            }
            Event::Activate { .. } => {
                let mut spec = PopupSpec::new(format!("{} Notes", ctx.theme().icons().pencil), EDITOR);
                spec.autoclose = false;
                spec.esc_closes = false;
                ctx.toggle_popup(spec);
                Redraw::No
            }
            _ => Redraw::No,
        }
    }

    fn render(&mut self, ctx: &Ctx<Self>, surface: &SurfaceInfo, buf: &mut Buffer, ui: &mut Ui) {
        if surface.is_popup() {
            self.draw_editor(ctx, buf, ui);
        } else {
            self.draw_panel(buf, ui);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::kit::messages::Input;
    use crate::widgets::kit::testing::{Harness, text};

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rashell-notes-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("notes.txt")
    }

    fn harness(path: &std::path::Path) -> Harness<Notes> {
        Harness::<Notes>::new(&format!(r#"{{"file":"{}"}}"#, path.display()))
    }

    fn typed(h: &mut Harness<Notes>, popup: SurfaceId, keys: &[KeyCode]) {
        for code in keys {
            h.input(popup, Input::Key(Key::new(*code)));
        }
    }

    #[test]
    fn draws_at_any_size() {
        let path = file("sizes");
        harness(&path).assert_desktop_any_size().assert_popup_any_size();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "a fairly long line of notes to wrap around\nand another\n").unwrap();
        harness(&path).assert_desktop_any_size().assert_popup_any_size();
    }

    #[test]
    fn typing_is_saved_and_survives_a_restart() {
        let path = file("typing");
        let mut h = harness(&path);
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, EDITOR);
        h.render(popup);
        let keys: Vec<KeyCode> = "buy milk".chars().map(KeyCode::Char).chain([KeyCode::Enter]).chain("call mum".chars().map(KeyCode::Char)).collect();
        typed(&mut h, popup, &keys);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "buy milk\ncall mum\n");
        // editing in the middle: back over a line break joins the lines
        typed(&mut h, popup, &[KeyCode::Home, KeyCode::Backspace]);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "buy milkcall mum\n");
        typed(&mut h, popup, &[KeyCode::Char(' ')]);
        // a new widget, as after a reboot: the same notes
        let mut again = harness(&path);
        let panel = again.open(SurfaceKind::Desktop { output: None, name: "n".into() }, (30, 4));
        let buf = again.render(panel);
        let rows = text(&buf);
        // inside a border, in the theme's main color
        assert!(rows[0].starts_with('╭') && rows[1].starts_with("│buy milk call mum"), "{rows:?}");
        assert_eq!(buf[(1, 1)].fg, Theme::default().accent);
    }

    #[test]
    fn the_editor_wraps_and_follows_the_cursor() {
        let path = file("wrap");
        let mut h = harness(&path);
        let popup = h.open(SurfaceKind::Popup { parent: None, output: None }, (10, 4));
        h.render(popup);
        let keys: Vec<KeyCode> = "abcdefghijklmnopqrstuvwxyz".chars().map(KeyCode::Char).collect();
        typed(&mut h, popup, &keys);
        let rows = text(&h.render(popup));
        // three rows of text and the help line: the cursor's row is shown
        assert_eq!(rows[2].trim_end(), "uvwxyz", "{rows:?}");
        assert_eq!(wrap("", 5), vec![String::new()]);
        assert_eq!(wrap("abcdef", 4), vec!["abcd".to_string(), "ef".to_string()]);
    }
}
