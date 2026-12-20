//! A one-line text field.
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Clone, Debug, Default)]
pub struct TextInput {
    pub chars: Vec<char>,
    /// Cursor position in chars.
    pub cursor: usize,
    /// A selected range (chars, from..to): typing replaces it, an arrow or Home/End drops
    /// it and puts the cursor at that end.
    pub selected: Option<(usize, usize)>,
}

impl TextInput {
    pub fn new(s: &str) -> TextInput {
        let chars: Vec<char> = s.chars().collect();
        TextInput { cursor: chars.len(), chars, selected: None }
    }

    /// With `from..to` (chars) selected, the cursor at its end.
    pub fn with_selected(s: &str, from: usize, to: usize) -> TextInput {
        let mut t = TextInput::new(s);
        let to = to.min(t.chars.len());
        let from = from.min(to);
        t.selected = Some((from, to));
        t.cursor = to;
        t
    }

    /// The selection taken out (the cursor where it was); false: none.
    fn cut_selected(&mut self) -> bool {
        let Some((a, b)) = self.selected.take() else { return false };
        self.chars.drain(a..b);
        self.cursor = a;
        true
    }

    /// With the cursor before the extension: renaming usually keeps it.
    pub fn for_rename(name: &str) -> TextInput {
        let mut t = TextInput::new(name);
        if let Some(dot) = name.rfind('.').filter(|&d| d > 0) {
            t.cursor = name[..dot].chars().count();
        }
        t
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn set(&mut self, s: &str) {
        *self = TextInput::new(s);
    }

    pub fn insert_str(&mut self, s: &str) {
        self.cut_selected();
        for c in s.chars().filter(|c| !c.is_control()) {
            self.chars.insert(self.cursor, c);
            self.cursor += 1;
        }
    }

    fn word_left(&self) -> usize {
        let mut i = self.cursor;
        while i > 0 && !self.chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && self.chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        i
    }

    fn word_right(&self) -> usize {
        let mut i = self.cursor;
        let n = self.chars.len();
        while i < n && !self.chars[i].is_alphanumeric() {
            i += 1;
        }
        while i < n && self.chars[i].is_alphanumeric() {
            i += 1;
        }
        i
    }

    /// Handle an editing key. Returns false if the key isn't an editing key.
    pub fn on_key(&mut self, k: KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        // something selected: typing replaces it, deleting takes it out, a move drops it
        if let Some((a, b)) = self.selected {
            match k.code {
                KeyCode::Char(_) if !ctrl => {
                    self.cut_selected();
                }
                KeyCode::Backspace | KeyCode::Delete => {
                    self.cut_selected();
                    return true;
                }
                KeyCode::Left | KeyCode::Home | KeyCode::Right | KeyCode::End if !ctrl && !alt => {
                    self.selected = None;
                    self.cursor = match k.code {
                        KeyCode::Left => a,
                        KeyCode::Right => b,
                        KeyCode::Home => 0,
                        _ => self.chars.len(),
                    };
                    return true;
                }
                _ => self.selected = None,
            }
        }
        match k.code {
            KeyCode::Char('u') if ctrl => {
                self.chars.drain(..self.cursor);
                self.cursor = 0;
            }
            KeyCode::Char('k') if ctrl => {
                self.chars.truncate(self.cursor);
            }
            KeyCode::Char('w') if ctrl => {
                let to = self.word_left();
                self.chars.drain(to..self.cursor);
                self.cursor = to;
            }
            KeyCode::Backspace if ctrl || alt => {
                let to = self.word_left();
                self.chars.drain(to..self.cursor);
                self.cursor = to;
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.chars.len(),
            KeyCode::Left if ctrl || alt => self.cursor = self.word_left(),
            KeyCode::Right if ctrl || alt => self.cursor = self.word_right(),
            KeyCode::Char(c) if !ctrl => {
                self.chars.insert(self.cursor, c);
                self.cursor += 1;
            }
            KeyCode::Backspace => {
                if self.cursor > 0 {
                    self.cursor -= 1;
                    self.chars.remove(self.cursor);
                }
            }
            KeyCode::Delete => {
                if self.cursor < self.chars.len() {
                    self.chars.remove(self.cursor);
                }
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.chars.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.chars.len(),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn editing() {
        let mut t = TextInput::for_rename("photo.jpg");
        assert_eq!(t.cursor, 5);
        t.on_key(k(KeyCode::Char('2')));
        assert_eq!(t.text(), "photo2.jpg");
        t.on_key(KeyEvent::new(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(t.text(), ".jpg");
        t.on_key(k(KeyCode::End));
        t.on_key(k(KeyCode::Backspace));
        assert_eq!(t.text(), ".jp");
    }

    #[test]
    fn a_selection_is_replaced_by_typing_and_dropped_by_moving() {
        let path = "~/backup/photos.zip";
        let name_at = path.rfind('/').unwrap() + 1;
        // typing: the name replaced, the folder stays
        let mut t = TextInput::with_selected(path, name_at, path.len());
        t.on_key(k(KeyCode::Char('x')));
        assert_eq!(t.text(), "~/backup/x");
        assert!(t.selected.is_none());
        // → : the cursor at its end, nothing replaced
        let mut t = TextInput::with_selected(path, name_at, path.len());
        t.on_key(k(KeyCode::Left));
        assert_eq!((t.cursor, t.selected), (name_at, None));
        t.on_key(k(KeyCode::Char('2')));
        assert_eq!(t.text(), "~/backup/2photos.zip");
        // backspace: taken out
        let mut t = TextInput::with_selected(path, name_at, path.len());
        t.on_key(k(KeyCode::Backspace));
        assert_eq!(t.text(), "~/backup/");
    }

    #[test]
    fn dotfile_cursor_at_end() {
        assert_eq!(TextInput::for_rename(".bashrc").cursor, 7);
    }
}
