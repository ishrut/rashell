//! The launcher's input line, with readline keys.

use raclettui::event::{KeyCode, KeyEvent, KeyModifiers};

/// What a key did to the line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edited {
    /// The text changed.
    Text,
    /// Only the cursor moved.
    Cursor,
    /// Not an editing key.
    No,
}

/// A line of text with a cursor (in chars) and a kill buffer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Line {
    chars: Vec<char>,
    cursor: usize,
    killed: Vec<char>,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

impl Line {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    #[cfg(test)]
    pub fn set(&mut self, text: &str) {
        self.chars = text.chars().collect();
        self.cursor = self.chars.len();
    }

    /// The start of the word before the cursor.
    fn word_back(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && !is_word(self.chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && is_word(self.chars[i - 1]) {
            i -= 1;
        }
        i
    }

    /// The end of the word after the cursor.
    fn word_forward(&self) -> usize {
        let mut i = self.cursor;
        while i < self.chars.len() && !is_word(self.chars[i]) {
            i += 1;
        }
        while i < self.chars.len() && is_word(self.chars[i]) {
            i += 1;
        }
        i
    }

    fn kill(&mut self, from: usize, to: usize) -> Edited {
        if from == to {
            return Edited::Cursor;
        }
        self.killed = self.chars.drain(from..to).collect();
        self.cursor = from;
        Edited::Text
    }

    pub fn insert(&mut self, text: &str) -> Edited {
        for c in text.chars().filter(|c| !c.is_control()) {
            self.chars.insert(self.cursor, c);
            self.cursor += 1;
        }
        Edited::Text
    }

    /// Applies a key: emacs-style readline bindings.
    pub fn key(&mut self, key: &KeyEvent) -> Edited {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let len = self.chars.len();
        let moved = |line: &mut Self, to: usize| {
            line.cursor = to;
            Edited::Cursor
        };
        match key.code {
            KeyCode::Char('a') if ctrl => moved(self, 0),
            KeyCode::Home => moved(self, 0),
            KeyCode::Char('e') if ctrl => moved(self, len),
            KeyCode::End => moved(self, len),
            KeyCode::Char('b') if ctrl => moved(self, self.cursor.saturating_sub(1)),
            KeyCode::Left if ctrl || alt => moved(self, self.word_back()),
            KeyCode::Left => moved(self, self.cursor.saturating_sub(1)),
            KeyCode::Char('f') if ctrl => moved(self, (self.cursor + 1).min(len)),
            KeyCode::Right if ctrl || alt => moved(self, self.word_forward()),
            KeyCode::Right => moved(self, (self.cursor + 1).min(len)),
            KeyCode::Char('b') if alt => moved(self, self.word_back()),
            KeyCode::Char('f') if alt => moved(self, self.word_forward()),
            KeyCode::Backspace if ctrl || alt => self.kill(self.word_back(), self.cursor),
            KeyCode::Backspace => self.kill(self.cursor.saturating_sub(1), self.cursor),
            KeyCode::Char('h') if ctrl => self.kill(self.cursor.saturating_sub(1), self.cursor),
            KeyCode::Delete => self.kill(self.cursor, (self.cursor + 1).min(len)),
            KeyCode::Char('d') if ctrl => self.kill(self.cursor, (self.cursor + 1).min(len)),
            KeyCode::Char('w') if ctrl => self.kill(self.word_back(), self.cursor),
            KeyCode::Char('d') if alt => self.kill(self.cursor, self.word_forward()),
            KeyCode::Char('u') if ctrl => self.kill(0, self.cursor),
            KeyCode::Char('k') if ctrl => self.kill(self.cursor, len),
            KeyCode::Char('y') if ctrl => {
                let killed: String = self.killed.iter().collect();
                self.insert(&killed)
            }
            KeyCode::Char('t') if ctrl && len >= 2 => {
                // swap the two characters before the cursor (or around it)
                let at = self.cursor.clamp(1, len - 1);
                self.chars.swap(at - 1, at);
                self.cursor = (at + 1).min(len);
                Edited::Text
            }
            KeyCode::Char(c) if !ctrl && !alt => self.insert(&c.to_string()),
            _ => Edited::No,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(line: &mut Line, code: KeyCode, modifiers: KeyModifiers) -> Edited {
        line.key(&KeyEvent::new(code, modifiers))
    }

    #[test]
    fn readline_keys() {
        let (none, ctrl, alt) = (KeyModifiers::NONE, KeyModifiers::CONTROL, KeyModifiers::ALT);
        let mut line = Line::default();
        line.insert("hello brave world");
        assert_eq!(press(&mut line, KeyCode::Char('w'), ctrl), Edited::Text);
        assert_eq!(line.text(), "hello brave ");
        press(&mut line, KeyCode::Char('y'), ctrl);
        assert_eq!(line.text(), "hello brave world");
        press(&mut line, KeyCode::Char('a'), ctrl);
        press(&mut line, KeyCode::Char('f'), alt);
        assert_eq!(line.cursor(), 5);
        press(&mut line, KeyCode::Char('k'), ctrl);
        assert_eq!(line.text(), "hello");
        press(&mut line, KeyCode::Left, none);
        press(&mut line, KeyCode::Char('X'), none);
        assert_eq!(line.text(), "hellXo");
        press(&mut line, KeyCode::Char('u'), ctrl);
        assert_eq!((line.text().as_str(), line.cursor()), ("o", 0));
        press(&mut line, KeyCode::Char('d'), ctrl);
        assert_eq!(line.text(), "");
        assert_eq!(press(&mut line, KeyCode::Backspace, none), Edited::Cursor);
        line.insert("ab");
        press(&mut line, KeyCode::Char('t'), ctrl);
        assert_eq!(line.text(), "ba");
        assert_eq!(press(&mut line, KeyCode::Up, none), Edited::No);
        line.set("é ü");
        press(&mut line, KeyCode::Backspace, none);
        assert_eq!(line.text(), "é ");
    }
}
