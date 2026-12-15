//! Quick edit: small changes to small text files, in the preview. Not an editor: lines,
//! one cursor, highlighting like the preview's, changed lines marked. Saving goes through
//! the operations worker (checked, journaled, undoable).
use crate::ops::Stamp;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::prelude::*;
use std::path::{Path, PathBuf};
use syntect::highlighting::{HighlightIterator, HighlightState, Highlighter};
use syntect::parsing::{ParseState, ScopeStack, SyntaxReference};
use unicode_width::UnicodeWidthChar;

/// Columns a tab takes (to the next multiple).
pub const TAB: usize = 4;

/// What a key asks the app to do.
#[derive(Debug, PartialEq)]
pub enum Action {
    None,
    Save,
    /// Leave editing (changes saved or discarded).
    Leave,
    /// Put this text on the clipboard.
    Copy(String),
    /// Insert the clipboard's text.
    Paste,
}

/// Kinds of edits, for grouping undo steps.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Edit {
    Typing,
    Deleting,
    Other,
}

/// The text and cursor before an edit.
struct Snap {
    lines: Vec<String>,
    row: usize,
    col: usize,
}

/// Undo steps kept.
const UNDO_STEPS: usize = 300;

/// How a line differs from the file as loaded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    Same,
    Changed,
    Added,
}

pub struct Editor {
    pub path: PathBuf,
    pub lines: Vec<String>,
    /// The file as loaded (or last saved).
    original: Vec<String>,
    /// Cursor: line, and position in it in characters.
    pub row: usize,
    pub col: usize,
    /// The display column up/down try to keep.
    want: Option<usize>,
    /// First line and first display column shown.
    pub top: usize,
    pub left: usize,
    /// The file on disk as loaded: saving checks it is still so.
    pub stamp: Stamp,
    crlf: bool,
    final_newline: bool,
    bom: bool,
    /// What Tab inserts: a tab, or spaces as the file indents.
    indent: String,
    /// Esc with changes: asking save / discard / keep editing.
    pub leaving: bool,
    /// A save is running; leave when it's done.
    pub saving: bool,
    pub leave_after_save: bool,
    /// Long lines wrap (Alt+Z toggles); else they scroll sideways.
    pub wrap: bool,
    /// Text columns of the last drawing (wrapped up/down need it).
    width: usize,
    /// Text marked where it occurs (case ignored): what the content search looked for.
    pub find: Option<String>,
    /// The find bar (Ctrl+F) while it is open: what is typed, whether the first key
    /// replaces it (it starts with the last find), and where the cursor was.
    pub finding: Option<String>,
    find_fresh: bool,
    find_from: (usize, usize),
    /// Where the selection started (it runs to the cursor).
    pub anchor: Option<(usize, usize)>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    last_edit: Option<Edit>,
    /// The view follows the cursor (not after the wheel scrolled it).
    follow: bool,
    /// From the last drawing, for the mouse: top-left of the text, and per screen row
    /// its line and the characters it shows.
    pub origin: (u16, u16),
    screen: Vec<(usize, usize, usize)>,
    last_click: Option<(std::time::Instant, (usize, usize))>,
    hl: Hl,
}

/// One row on screen: which line, whether it's the line's first row, its text.
pub struct Row {
    pub line: usize,
    pub first: bool,
    pub text: Line<'static>,
}

/// Highlighting, kept per line: the parser state before each line, and the lines done.
struct Hl {
    syntax: Option<&'static SyntaxReference>,
    states: Vec<(ParseState, HighlightState)>,
    done: Vec<Line<'static>>,
}

impl Editor {
    /// Open `path` for editing: a UTF-8 text file of at most `max` bytes.
    /// Through a link, the file it leads to is edited: its changes on disk are noticed,
    /// and saving keeps the link a link.
    pub fn open(path: &Path, max: u64) -> Result<Editor, String> {
        let real = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
        let path = real.as_path();
        let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("only files can be edited".into());
        }
        if meta.len() > max {
            return Err(format!("too big for a quick edit ({}, at most {})", crate::listing::human_size(meta.len()), crate::listing::human_size(max)));
        }
        let stamp = Stamp::of(path).ok_or("can't read it")?;
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        if bytes.contains(&0) {
            return Err("not a text file".into());
        }
        let text = String::from_utf8(bytes).map_err(|_| "not UTF-8 text".to_string())?;
        let mut e = Editor::from_text(path, &text, stamp);
        e.hl.syntax = crate::preview::find_syntax(path, e.lines.first().map(|s| s.as_str()).unwrap_or(""));
        Ok(e)
    }

    fn from_text(path: &Path, text: &str, stamp: Stamp) -> Editor {
        let bom = text.starts_with('\u{feff}');
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let crlf = text.contains("\r\n");
        let final_newline = text.ends_with('\n');
        let body = text.strip_suffix('\n').unwrap_or(text);
        let body = if crlf { body.strip_suffix('\r').unwrap_or(body) } else { body };
        let lines: Vec<String> = if text.is_empty() { vec![String::new()] } else { body.split('\n').map(|l| if crlf { l.strip_suffix('\r').unwrap_or(l) } else { l }.to_string()).collect() };
        let indent = detect_indent(&lines);
        Editor {
            path: path.to_path_buf(),
            original: lines.clone(),
            lines,
            row: 0,
            col: 0,
            want: None,
            top: 0,
            left: 0,
            stamp,
            crlf,
            final_newline,
            bom,
            indent,
            leaving: false,
            saving: false,
            leave_after_save: false,
            wrap: true,
            width: 80,
            find: None,
            finding: None,
            find_fresh: false,
            find_from: (0, 0),
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            follow: true,
            origin: (0, 0),
            screen: Vec::new(),
            last_click: None,
            hl: Hl { syntax: None, states: Vec::new(), done: Vec::new() },
        }
    }

    pub fn dirty(&self) -> bool {
        self.lines != self.original
    }

    /// The bytes to write: line endings, final newline and BOM as the file had them.
    pub fn content(&self) -> Vec<u8> {
        let nl = if self.crlf { "\r\n" } else { "\n" };
        let mut s = String::new();
        if self.bom {
            s.push('\u{feff}');
        }
        s.push_str(&self.lines.join(nl));
        if self.final_newline {
            s.push_str(nl);
        }
        s.into_bytes()
    }

    /// Saved: this is now the file.
    pub fn saved(&mut self, stamp: Stamp) {
        self.original = self.lines.clone();
        self.stamp = stamp;
        self.saving = false;
    }

    /// Put the cursor on the first place in line `row` where `find` occurs (else its
    /// start), showing the file from line `top`.
    pub fn go_to_match(&mut self, row: usize, top: usize) {
        self.row = row.min(self.lines.len() - 1);
        self.col = self.find.as_deref().and_then(|f| find_ranges(&self.lines[self.row], f).first().map(|r| r.0)).unwrap_or(0);
        self.top = top.min(self.row);
    }

    /// Put the cursor on line `row` (and show it from there).
    pub fn go_to_line(&mut self, row: usize) {
        self.row = row.min(self.lines.len() - 1);
        self.col = 0;
        self.top = self.row;
    }

    // ----- keys -----

    pub fn on_key(&mut self, k: KeyEvent, page: usize) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        self.follow = true;
        if self.leaving {
            self.leaving = false;
            return match k.code {
                KeyCode::Char('y') | KeyCode::Char('s') | KeyCode::Enter => {
                    self.leave_after_save = true;
                    Action::Save
                }
                KeyCode::Char('n') | KeyCode::Char('d') => Action::Leave,
                _ => Action::None,
            };
        }
        if self.finding.is_some() {
            return self.on_find_key(k);
        }
        let vertical = matches!(k.code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown);
        if !vertical {
            self.want = None;
        }
        // movement: with Shift (or Alt+Shift, as Konsole keeps Shift+←→) it selects
        let moving = matches!(k.code, KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down | KeyCode::Home | KeyCode::End | KeyCode::PageUp | KeyCode::PageDown);
        if moving && !(alt && !shift && vertical) {
            self.last_edit = None;
            if shift {
                self.anchor.get_or_insert((self.row, self.col));
            } else {
                self.anchor = None;
            }
        }
        match k.code {
            KeyCode::Char('s') if ctrl => return Action::Save,
            KeyCode::Char('f') if ctrl => {
                // starts with the selected text (one line), else the last find
                let picked = self.selection().filter(|(a, b)| a.0 == b.0 && a.1 < b.1).map(|(a, b)| self.text_between(a, b));
                let text = picked.or_else(|| self.find.clone()).unwrap_or_default();
                // the first key typed replaces it
                self.find_fresh = !text.is_empty();
                self.finding = Some(text);
                self.find_from = self.selection().map_or((self.row, self.col), |(a, _)| a);
                self.find = self.finding.clone().filter(|f| !f.is_empty());
            }
            KeyCode::F(3) => self.find_step(!shift),
            KeyCode::Char('z') if alt => {
                self.wrap = !self.wrap;
                self.left = 0;
            }
            KeyCode::Char('z') if ctrl && shift => self.redo(),
            KeyCode::Char('Z') if ctrl => self.redo(),
            KeyCode::Char('z') if ctrl => self.undo(),
            KeyCode::Char('y') if ctrl => self.redo(),
            KeyCode::Char('a') if ctrl => {
                self.anchor = Some((0, 0));
                self.row = self.lines.len() - 1;
                self.col = self.len(self.row);
            }
            KeyCode::Char('l') if ctrl => self.select_line(),
            KeyCode::Char('c') if ctrl => return Action::Copy(self.copy_text()),
            KeyCode::Char('x') if ctrl => {
                let text = self.copy_text();
                self.begin(Edit::Other);
                if self.selection().is_none() {
                    self.select_whole_lines(self.row, self.row);
                }
                self.delete_selection();
                return Action::Copy(text);
            }
            KeyCode::Char('v') if ctrl => return Action::Paste,
            KeyCode::Esc => {
                if self.anchor.take().is_some_and(|a| a != (self.row, self.col)) {
                    // first Esc drops the selection
                } else if self.dirty() {
                    self.leaving = true;
                } else {
                    return Action::Leave;
                }
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                self.begin(if c == ' ' { Edit::Other } else { Edit::Typing });
                self.delete_selection();
                self.insert(&c.to_string());
            }
            KeyCode::Tab => {
                match self.selection() {
                    // several lines selected: indent them
                    Some((a, b)) if a.0 != b.0 => self.indent_lines(true),
                    _ => {
                        self.begin(Edit::Other);
                        self.delete_selection();
                        let unit = self.indent.clone();
                        self.insert(&unit);
                    }
                }
            }
            KeyCode::BackTab => self.indent_lines(false),
            KeyCode::Enter => {
                self.begin(Edit::Other);
                self.delete_selection();
                self.newline();
            }
            KeyCode::Backspace => {
                self.begin(Edit::Deleting);
                if !self.delete_selection() {
                    self.backspace();
                }
            }
            KeyCode::Delete => {
                self.begin(Edit::Deleting);
                if !self.delete_selection() {
                    self.delete();
                }
            }
            // Alt+↑↓: move the line (or the selected lines)
            KeyCode::Up if alt && !shift => self.move_lines(-1),
            KeyCode::Down if alt && !shift => self.move_lines(1),
            KeyCode::Left if ctrl => self.word_left(),
            KeyCode::Right if ctrl => self.word_right(),
            KeyCode::Left => {
                if self.col > 0 {
                    self.col -= 1;
                } else if self.row > 0 {
                    self.row -= 1;
                    self.col = self.len(self.row);
                }
            }
            KeyCode::Right => {
                if self.col < self.len(self.row) {
                    self.col += 1;
                } else if self.row + 1 < self.lines.len() {
                    self.row += 1;
                    self.col = 0;
                }
            }
            KeyCode::Up => self.vertical(-1),
            KeyCode::Down => self.vertical(1),
            KeyCode::PageUp => self.vertical(-(page as isize)),
            KeyCode::PageDown => self.vertical(page as isize),
            KeyCode::Home if ctrl => (self.row, self.col) = (0, 0),
            KeyCode::End if ctrl => {
                self.row = self.lines.len() - 1;
                self.col = self.len(self.row);
            }
            // Home: to the first non-blank, again: to the start
            KeyCode::Home => {
                let first = self.lines[self.row].chars().take_while(|c| c.is_whitespace()).count();
                self.col = if self.col == first { 0 } else { first };
            }
            KeyCode::End => self.col = self.len(self.row),
            _ => {}
        }
        Action::None
    }

    // ----- selection, clipboard, undo -----

    /// The selection, start before end (character positions), if anything is selected.
    pub fn selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let a = self.anchor?;
        let b = (self.row, self.col);
        match a.cmp(&b) {
            std::cmp::Ordering::Less => Some((a, b)),
            std::cmp::Ordering::Greater => Some((b, a)),
            std::cmp::Ordering::Equal => None,
        }
    }

    fn text_between(&self, a: (usize, usize), b: (usize, usize)) -> String {
        if a.0 == b.0 {
            return self.lines[a.0].chars().skip(a.1).take(b.1 - a.1).collect();
        }
        let mut s: String = self.lines[a.0].chars().skip(a.1).collect();
        for l in &self.lines[a.0 + 1..b.0] {
            s.push('\n');
            s.push_str(l);
        }
        s.push('\n');
        s.extend(self.lines[b.0].chars().take(b.1));
        s
    }

    /// What Ctrl+C copies: the selection, or else the whole line (with its line break).
    fn copy_text(&self) -> String {
        match self.selection() {
            Some((a, b)) => self.text_between(a, b),
            None => format!("{}\n", self.lines[self.row]),
        }
    }

    /// Remove the selection (the cursor goes to its start). Returns whether there was one.
    fn delete_selection(&mut self) -> bool {
        let Some((a, b)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let head: String = self.lines[a.0].chars().take(a.1).collect();
        let tail: String = self.lines[b.0].chars().skip(b.1).collect();
        self.lines.splice(a.0..=b.0, [format!("{head}{tail}")]);
        (self.row, self.col) = a;
        self.anchor = None;
        self.changed(a.0);
        true
    }

    /// Insert text that may span lines (a paste), replacing the selection.
    /// A paste: into the find bar while it is open, else into the text.
    pub fn paste(&mut self, t: &str) {
        match self.finding.as_mut() {
            Some(f) => {
                if std::mem::take(&mut self.find_fresh) {
                    f.clear();
                }
                f.push_str(t.lines().next().unwrap_or(""));
                self.find_typed();
            }
            None => self.insert_text(t),
        }
    }

    /// Keys while the find bar is open: typing finds as you type, ↓/Enter the next
    /// place, ↑/Shift+Enter the one before, Esc closes (the cursor stays on the match).
    fn on_find_key(&mut self, k: KeyEvent) -> Action {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let Some(f) = self.finding.as_mut() else { return Action::None };
        match k.code {
            KeyCode::Esc => {
                self.finding = None;
                self.find = None;
            }
            KeyCode::Enter if shift => self.find_step(false),
            KeyCode::Enter | KeyCode::Down | KeyCode::F(3) if !shift => self.find_step(true),
            KeyCode::Up | KeyCode::F(3) => self.find_step(false),
            KeyCode::Char('f') if ctrl => self.find_step(true),
            KeyCode::Char('v') if ctrl => return Action::Paste,
            KeyCode::Backspace => {
                if std::mem::take(&mut self.find_fresh) {
                    f.clear();
                } else {
                    f.pop();
                }
                self.find_typed();
            }
            KeyCode::Char(c) if !ctrl => {
                if std::mem::take(&mut self.find_fresh) {
                    f.clear();
                }
                f.push(c);
                self.find_typed();
            }
            _ => {}
        }
        Action::None
    }

    /// The find text changed: the first place at or after where finding started.
    fn find_typed(&mut self) {
        self.find_fresh = false;
        self.find = self.finding.clone().filter(|f| !f.is_empty());
        match self.find_place(self.find_from, true) {
            Some(m) => self.select_match(m),
            None => {
                (self.row, self.col) = self.find_from;
                self.anchor = None;
            }
        }
    }

    /// To the next (or previous) place, around the end of the file.
    fn find_step(&mut self, forward: bool) {
        let from = self.selection().map_or((self.row, self.col), |(a, b)| if forward { b } else { a });
        if let Some(m) = self.find_place(from, forward) {
            self.select_match(m);
            self.find_from = (m.0, m.1);
        }
    }

    /// The place of the find text nearest to `from` (row, start col, end col): at or
    /// after it (before it going back), wrapping around the file.
    fn find_place(&self, from: (usize, usize), forward: bool) -> Option<(usize, usize, usize)> {
        let f = self.find.as_deref()?;
        let n = self.lines.len();
        for k in 0..=n {
            let row = if forward { (from.0 + k) % n } else { (from.0 + n - k % n) % n };
            let ranges = find_ranges(&self.lines[row], f);
            let hit = if forward {
                // stepping on, `from` is the end of the current place
                ranges.into_iter().find(|r| k > 0 || r.0 >= from.1)
            } else {
                ranges.into_iter().rev().find(|r| k > 0 || r.1 <= from.1)
            };
            if let Some((a, b)) = hit {
                return Some((row, a, b));
            }
        }
        None
    }

    fn select_match(&mut self, (row, a, b): (usize, usize, usize)) {
        self.anchor = Some((row, a));
        (self.row, self.col) = (row, b);
        self.want = None;
        self.follow = true;
    }

    /// Which place the cursor is on and how many there are (1-based; 0: not on one).
    pub fn find_count(&self) -> (usize, usize) {
        let Some(f) = self.find.as_deref() else { return (0, 0) };
        let at = self.selection().map(|(a, _)| a);
        let (mut total, mut current) = (0, 0);
        for (i, l) in self.lines.iter().enumerate() {
            for r in find_ranges(l, f) {
                total += 1;
                if at == Some((i, r.0)) {
                    current = total;
                }
            }
        }
        (current, total)
    }

    pub fn insert_text(&mut self, t: &str) {
        self.begin(Edit::Other);
        self.delete_selection();
        let t = t.replace("\r\n", "\n").replace('\r', "\n");
        let mut parts = t.split('\n');
        if let Some(first) = parts.next() {
            self.insert(first);
        }
        for p in parts {
            // a plain line break, without carrying indentation (the text has its own)
            let b = self.byte(self.row, self.col);
            let rest = self.lines[self.row].split_off(b);
            self.lines.insert(self.row + 1, rest);
            self.row += 1;
            self.col = 0;
            self.insert(p);
        }
        self.changed(0);
        self.last_edit = None;
    }

    /// Lines `a..=b` selected whole: from the start of `a` to the start of the line after
    /// `b` (or the end of the last line).
    fn select_whole_lines(&mut self, a: usize, b: usize) {
        self.anchor = Some((a, 0));
        if b + 1 < self.lines.len() {
            (self.row, self.col) = (b + 1, 0);
        } else {
            (self.row, self.col) = (b, self.len(b));
        }
    }

    /// Ctrl+L: select the line; again: the next one too.
    fn select_line(&mut self) {
        match self.selection() {
            Some(((ar, 0), (br, 0))) if self.anchor == Some((ar, 0)) && br > ar => self.select_whole_lines(ar, br),
            _ => self.select_whole_lines(self.row, self.row),
        }
    }

    /// The lines the selection touches (a selection ending at a line's start leaves that
    /// line out), or the cursor's line.
    fn selected_lines(&self) -> (usize, usize) {
        match self.selection() {
            Some((a, b)) if b.1 == 0 && b.0 > a.0 => (a.0, b.0 - 1),
            Some((a, b)) => (a.0, b.0),
            None => (self.row, self.row),
        }
    }

    /// Tab / Shift+Tab on lines: indent or outdent them by one step.
    fn indent_lines(&mut self, more: bool) {
        self.begin(Edit::Other);
        let (a, b) = self.selected_lines();
        let unit = self.indent.clone();
        let n = unit.chars().count();
        for r in a..=b {
            let delta: isize = if more {
                if self.lines[r].is_empty() {
                    continue;
                }
                self.lines[r].insert_str(0, &unit);
                n as isize
            } else {
                let line = &self.lines[r];
                let k = if line.starts_with('\t') { 1 } else { line.chars().take(n.max(1)).take_while(|c| *c == ' ').count() };
                self.lines[r].replace_range(..k, "");
                -(k as isize)
            };
            if self.row == r {
                self.col = self.col.saturating_add_signed(delta).min(self.len(r));
            }
            if let Some(an) = self.anchor.as_mut().filter(|an| an.0 == r) {
                an.1 = an.1.saturating_add_signed(delta).min(self.lines[r].chars().count());
            }
        }
        self.changed(a);
    }

    /// Alt+↑↓: move the cursor's line, or the selected lines, up or down by one.
    fn move_lines(&mut self, d: isize) {
        let (a, b) = self.selected_lines();
        if (d < 0 && a == 0) || (d > 0 && b + 1 >= self.lines.len()) {
            return;
        }
        self.begin(Edit::Other);
        if d < 0 {
            let above = self.lines.remove(a - 1);
            self.lines.insert(b, above);
        } else {
            let below = self.lines.remove(b + 1);
            self.lines.insert(a, below);
        }
        self.row = self.row.saturating_add_signed(d);
        if let Some(an) = self.anchor.as_mut() {
            an.0 = an.0.saturating_add_signed(d);
        }
        self.changed(a.saturating_sub(1));
    }

    /// Before an edit: remember the text for undo. Typing (or deleting) in a row is one
    /// step; anything else starts a new one.
    fn begin(&mut self, kind: Edit) {
        if self.last_edit == Some(kind) && kind != Edit::Other {
            return;
        }
        self.undo.push(Snap { lines: self.lines.clone(), row: self.row, col: self.col });
        if self.undo.len() > UNDO_STEPS {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.last_edit = Some(kind);
    }

    fn undo(&mut self) {
        let Some(s) = self.undo.pop() else { return };
        self.redo.push(Snap { lines: std::mem::replace(&mut self.lines, s.lines), row: self.row, col: self.col });
        (self.row, self.col) = (s.row, s.col);
        self.after_restore();
    }

    fn redo(&mut self) {
        let Some(s) = self.redo.pop() else { return };
        self.undo.push(Snap { lines: std::mem::replace(&mut self.lines, s.lines), row: self.row, col: self.col });
        (self.row, self.col) = (s.row, s.col);
        self.after_restore();
    }

    fn after_restore(&mut self) {
        self.anchor = None;
        self.last_edit = None;
        self.row = self.row.min(self.lines.len() - 1);
        self.col = self.col.min(self.len(self.row));
        self.changed(0);
    }

    // ----- mouse -----

    /// The text position under screen cell (x, y), from the last drawing.
    fn pos_at(&self, x: u16, y: u16) -> (usize, usize) {
        let (ox, oy) = self.origin;
        let r = (y.saturating_sub(oy)) as usize;
        let Some(&(line, start, end)) = self.screen.get(r).or(self.screen.last()) else { return (self.row, self.col) };
        if r >= self.screen.len() {
            return (line, self.len(line));
        }
        let want = x.saturating_sub(ox) as usize;
        (line, col_in_row(&self.lines[line], start, end, want))
    }

    /// A click: the cursor goes there (Shift: the selection runs there); a second click
    /// on the same place soon after selects the word.
    pub fn click(&mut self, x: u16, y: u16, shift: bool) {
        let p = self.pos_at(x, y);
        let double = self.last_click.is_some_and(|(t, q)| q == p && t.elapsed() < std::time::Duration::from_millis(400));
        self.last_click = Some((std::time::Instant::now(), p));
        self.follow = true;
        self.want = None;
        self.last_edit = None;
        if shift {
            self.anchor.get_or_insert((self.row, self.col));
        } else {
            self.anchor = None;
        }
        (self.row, self.col) = p;
        if double {
            let chars: Vec<char> = self.lines[p.0].chars().collect();
            let word = |c: char| c.is_alphanumeric() || c == '_';
            let (mut a, mut b) = (p.1, p.1);
            while a > 0 && chars.get(a - 1).is_some_and(|&c| word(c)) {
                a -= 1;
            }
            while chars.get(b).is_some_and(|&c| word(c)) {
                b += 1;
            }
            self.anchor = Some((p.0, a));
            self.col = b;
        }
    }

    /// Dragging with the button down: the selection runs from where it went down.
    pub fn drag(&mut self, x: u16, y: u16) {
        self.anchor.get_or_insert((self.row, self.col));
        (self.row, self.col) = self.pos_at(x, y);
        self.follow = true;
    }

    /// The wheel: scroll the view, the cursor stays where it is.
    pub fn scroll(&mut self, d: isize) {
        self.follow = false;
        self.top = self.top.saturating_add_signed(d).min(self.lines.len().saturating_sub(1));
    }

    fn len(&self, row: usize) -> usize {
        self.lines[row].chars().count()
    }

    /// Byte index of character `col` in line `row`.
    fn byte(&self, row: usize, col: usize) -> usize {
        self.lines[row].char_indices().nth(col).map(|(i, _)| i).unwrap_or(self.lines[row].len())
    }

    fn changed(&mut self, from_row: usize) {
        self.hl.states.truncate(from_row + 1);
        self.hl.done.truncate(from_row);
    }

    fn insert(&mut self, s: &str) {
        let b = self.byte(self.row, self.col);
        self.lines[self.row].insert_str(b, s);
        self.col += s.chars().count();
        self.changed(self.row);
    }

    /// Enter: split the line; the new one starts with the same indentation.
    fn newline(&mut self) {
        let b = self.byte(self.row, self.col);
        let rest = self.lines[self.row].split_off(b);
        let indent: String = self.lines[self.row].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        // the indentation is only carried when the cursor was past it
        let indent = if self.col >= indent.chars().count() { indent } else { String::new() };
        self.col = indent.chars().count();
        self.lines.insert(self.row + 1, format!("{indent}{rest}"));
        self.changed(self.row);
        self.row += 1;
    }

    fn backspace(&mut self) {
        if self.col > 0 {
            let b = self.byte(self.row, self.col - 1);
            self.lines[self.row].remove(b);
            self.col -= 1;
            self.changed(self.row);
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.len(self.row);
            self.lines[self.row].push_str(&line);
            self.changed(self.row);
        }
    }

    fn delete(&mut self) {
        if self.col < self.len(self.row) {
            let b = self.byte(self.row, self.col);
            self.lines[self.row].remove(b);
            self.changed(self.row);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
            self.changed(self.row);
        }
    }

    fn vertical(&mut self, d: isize) {
        if self.wrap {
            return self.vertical_wrapped(d);
        }
        let want = *self.want.get_or_insert_with(|| display_col(&self.lines[self.row], self.col));
        self.row = self.row.saturating_add_signed(d).min(self.lines.len() - 1);
        self.col = col_at(&self.lines[self.row], want);
    }

    /// Up/down by rows on screen: through the rows of a wrapped line, keeping the column.
    fn vertical_wrapped(&mut self, d: isize) {
        let starts = wrap_starts(&self.lines[self.row], self.width);
        let mut sub = row_of(&starts, self.col);
        let x0 = display_col(&self.lines[self.row], starts[sub]);
        let want = *self.want.get_or_insert_with(|| display_col(&self.lines[self.row], self.col) - x0);
        let (mut row, mut starts) = (self.row, starts);
        for _ in 0..d.unsigned_abs() {
            if d < 0 {
                if sub > 0 {
                    sub -= 1;
                } else if row > 0 {
                    row -= 1;
                    starts = wrap_starts(&self.lines[row], self.width);
                    sub = starts.len() - 1;
                } else {
                    break;
                }
            } else if sub + 1 < starts.len() {
                sub += 1;
            } else if row + 1 < self.lines.len() {
                row += 1;
                starts = wrap_starts(&self.lines[row], self.width);
                sub = 0;
            } else {
                break;
            }
        }
        // the column in that row: up to its last character (the next row starts there)
        let line = &self.lines[row];
        let end = starts.get(sub + 1).copied().unwrap_or(usize::MAX);
        self.col = col_in_row(line, starts[sub], end, want);
        self.row = row;
    }

    fn word_left(&mut self) {
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        if self.col == 0 {
            if self.row > 0 {
                self.row -= 1;
                self.col = self.len(self.row);
            }
            return;
        }
        let mut c = self.col;
        while c > 0 && !chars[c - 1].is_alphanumeric() {
            c -= 1;
        }
        while c > 0 && chars[c - 1].is_alphanumeric() {
            c -= 1;
        }
        self.col = c;
    }

    fn word_right(&mut self) {
        let chars: Vec<char> = self.lines[self.row].chars().collect();
        if self.col >= chars.len() {
            if self.row + 1 < self.lines.len() {
                self.row += 1;
                self.col = 0;
            }
            return;
        }
        let mut c = self.col;
        while c < chars.len() && !chars[c].is_alphanumeric() {
            c += 1;
        }
        while c < chars.len() && chars[c].is_alphanumeric() {
            c += 1;
        }
        self.col = c;
    }

    // ----- drawing -----

    /// Keep the cursor inside a view of `height` rows and `width` columns.
    pub fn scroll_into_view(&mut self, height: usize, width: usize) {
        let height = height.max(1);
        self.width = width.max(4);
        if !self.follow {
            return;
        }
        if self.row < self.top {
            self.top = self.row;
        } else if self.wrap {
            // rows on screen from the top line to the cursor's row
            let rows = |e: &Editor, from: usize| -> usize {
                (from..e.row).map(|i| wrap_starts(&e.lines[i], e.width).len()).sum::<usize>() + row_of(&wrap_starts(&e.lines[e.row], e.width), e.col) + 1
            };
            while self.top < self.row && rows(self, self.top) > height {
                self.top += 1;
            }
            return;
        } else if self.row >= self.top + height {
            self.top = self.row + 1 - height;
        }
        let x = display_col(&self.lines[self.row], self.col);
        let width = width.max(4);
        if x < self.left {
            self.left = x.saturating_sub(width / 4);
        } else if x >= self.left + width {
            self.left = x + 1 - width + width / 4;
        }
    }

    /// Lines `from..to`, highlighted (the parser runs on from the last line it knew).
    pub fn highlighted(&mut self, from: usize, to: usize) -> Vec<Line<'static>> {
        let to = to.min(self.lines.len());
        let Some(syntax) = self.hl.syntax else {
            return self.lines[from.min(to)..to].iter().map(|l| Line::styled(l.clone(), Style::default().fg(crate::theme::TEXT))).collect();
        };
        let ss = crate::preview::syntax_set();
        let highlighter = Highlighter::new(crate::preview::theme_set());
        if self.hl.states.is_empty() {
            self.hl.states.push((ParseState::new(syntax), HighlightState::new(&highlighter, ScopeStack::new())));
        }
        while self.hl.done.len() < to {
            let i = self.hl.done.len();
            let (mut ps, mut hs) = self.hl.states[i].clone();
            let text = format!("{}\n", self.lines[i]);
            let line = match ps.parse_line(&text, ss) {
                Ok(ops) => Line::from(
                    HighlightIterator::new(&mut hs, &ops, &text, &highlighter)
                        .map(|(st, t)| {
                            let c = st.foreground;
                            Span::styled(t.trim_end_matches('\n').to_string(), Style::default().fg(Color::Rgb(c.r, c.g, c.b)))
                        })
                        .collect::<Vec<_>>(),
                ),
                Err(_) => Line::raw(self.lines[i].clone()),
            };
            self.hl.done.push(line);
            self.hl.states.truncate(i + 1);
            self.hl.states.push((ps, hs));
        }
        self.hl.done[from.min(to)..to].to_vec()
    }

    /// How each line differs from the file as loaded, and where lines were removed (the
    /// line they were before). Lines the same at the start and at the end are the same;
    /// in between, as many as there were are changed, the rest added.
    pub fn marks(&self) -> (Vec<Mark>, Option<usize>) {
        let (a, b) = (&self.original, &self.lines);
        let pre = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let max_suf = a.len().min(b.len()) - pre;
        let suf = a.iter().rev().zip(b.iter().rev()).take(max_suf).take_while(|(x, y)| x == y).count();
        let (old_mid, new_mid) = (a.len() - pre - suf, b.len() - pre - suf);
        let mut marks = vec![Mark::Same; b.len()];
        for (j, m) in marks[pre..pre + new_mid].iter_mut().enumerate() {
            *m = if j < old_mid { Mark::Changed } else { Mark::Added };
        }
        let removed = (old_mid > new_mid).then_some(pre + new_mid);
        (marks, removed)
    }

    /// What to draw: up to `height` rows from the top line (wrapped, or cut at the
    /// sideways scroll), with the find text marked; and where the cursor is (column, row).
    pub fn view(&mut self, height: usize, width: usize) -> (Vec<Row>, (usize, usize)) {
        self.scroll_into_view(height, width);
        let width = self.width;
        let mut rows = Vec::new();
        self.screen.clear();
        // off screen (the wheel scrolled away): no cursor shown
        let mut cursor = (usize::MAX, usize::MAX);
        let sel = self.selection();
        let sel_bg = crate::theme::blend(crate::theme::LAVENDER, crate::theme::BASE, 0.3);
        let mut i = self.top;
        while rows.len() < height && i < self.lines.len() {
            let hl = self.highlighted(i, i + 1).pop().unwrap_or_default();
            let mut cells = cells(&hl);
            if let Some(f) = &self.find {
                let bg = crate::theme::blend(crate::theme::PEACH, crate::theme::BASE, 0.35);
                for (a, b) in find_ranges(&self.lines[i], f) {
                    for c in cells.iter_mut().filter(|c| c.2 >= a && c.2 < b) {
                        c.1 = c.1.bg(bg);
                    }
                }
            }
            if let Some((a, b)) = sel.filter(|(a, b)| a.0 <= i && i <= b.0) {
                let from = if a.0 == i { a.1 } else { 0 };
                let to = if b.0 == i { b.1 } else { usize::MAX };
                for c in cells.iter_mut().filter(|c| c.2 >= from && c.2 < to) {
                    c.1 = c.1.bg(sel_bg);
                }
                // a selected line break: one cell after the text
                if b.0 > i {
                    let x = cells.last().map_or(0, |c| c.3 + 1);
                    cells.push((" ".into(), Style::default().bg(sel_bg), usize::MAX - 1, x));
                }
            }
            let line = &self.lines[i];
            if self.wrap {
                let starts = wrap_starts(line, width);
                for (sub, &s) in starts.iter().enumerate() {
                    let e = starts.get(sub + 1).copied().unwrap_or(usize::MAX);
                    if i == self.row && row_of(&starts, self.col) == sub {
                        cursor = (display_col(line, self.col) - display_col(line, s), rows.len());
                    }
                    if rows.len() < height {
                        // the selected line break goes with the last row
                        let last = sub + 1 == starts.len();
                        self.screen.push((i, s, e));
                        rows.push(Row { line: i, first: sub == 0, text: group(cells.iter().filter(|c| (c.2 >= s && c.2 < e && c.2 != usize::MAX - 1) || (last && c.2 == usize::MAX - 1))) });
                    }
                }
            } else {
                if i == self.row {
                    cursor = (display_col(line, self.col).saturating_sub(self.left), rows.len());
                }
                let (l, w) = (self.left, width);
                self.screen.push((i, col_at(line, l), usize::MAX));
                let mut text = group(cells.iter().filter(|c| c.3 >= l && c.3 < l + w));
                // cut off: a faint mark at the edge where the line goes on
                let faint = Style::default().fg(crate::theme::OVERLAY0);
                if l > 0 && !line.is_empty() {
                    if let Some(first) = text.spans.first_mut() {
                        let rest: String = first.content.chars().skip(1).collect();
                        first.content = rest.into();
                    }
                    text.spans.insert(0, Span::styled("‹", faint));
                }
                if cells.last().is_some_and(|c| c.3 >= l + w) {
                    if let Some(last) = text.spans.last_mut() {
                        let mut t = last.content.to_string();
                        t.pop();
                        last.content = t.into();
                    }
                    text.spans.push(Span::styled("›", faint));
                }
                rows.push(Row { line: i, first: true, text });
            }
            i += 1;
        }
        (rows, cursor)
    }
}

/// A line as cells: (text, style, character index, display column), tabs as spaces.
fn cells(line: &Line<'static>) -> Vec<(String, Style, usize, usize)> {
    let (mut x, mut i) = (0, 0);
    let mut out = Vec::new();
    for sp in &line.spans {
        for c in sp.content.chars() {
            if c == '\t' {
                for _ in 0..TAB - x % TAB {
                    out.push((" ".to_string(), sp.style, i, x));
                    x += 1;
                }
            } else {
                out.push((c.to_string(), sp.style, i, x));
                x += c.width().unwrap_or(0);
            }
            i += 1;
        }
    }
    out
}

/// Cells back into spans (neighbors of one style joined).
fn group<'a>(cells: impl Iterator<Item = &'a (String, Style, usize, usize)>) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for (t, st, _, _) in cells {
        match spans.last_mut() {
            Some(last) if last.style == *st => last.content.to_mut().push_str(t),
            _ => spans.push(Span::styled(t.clone(), *st)),
        }
    }
    Line::from(spans)
}

/// Where the rows of `line` start (character indices) when wrapped at `width` columns:
/// after the last space that fits, else where the width ends.
pub fn wrap_starts(line: &str, width: usize) -> Vec<usize> {
    let chars: Vec<char> = line.chars().collect();
    let width = width.max(2);
    let mut starts = vec![0];
    let (mut start, mut x0, mut x) = (0usize, 0usize, 0usize);
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let w = if c == '\t' { TAB - x % TAB } else { c.width().unwrap_or(0) };
        if x + w - x0 > width && i > start {
            // break after the last space in this row, if there is one
            let brk = (start + 1..i).rev().find(|&j| chars[j - 1] == ' ').unwrap_or(i);
            starts.push(brk);
            start = brk;
            x0 = display_col(line, brk);
            x = x0;
            i = brk;
            continue;
        }
        x += w;
        i += 1;
    }
    starts
}

/// Which row (of `starts`) character `col` is on.
fn row_of(starts: &[usize], col: usize) -> usize {
    starts.iter().rposition(|&s| s <= col).unwrap_or(0)
}

/// Where `needle` occurs in `line`, case ignored: character ranges.
pub fn find_ranges(line: &str, needle: &str) -> Vec<(usize, usize)> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let hay: Vec<char> = line.chars().map(low).collect();
    let pat: Vec<char> = needle.chars().map(low).collect();
    if pat.is_empty() || pat.len() > hay.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + pat.len() <= hay.len() {
        if hay[i..i + pat.len()] == pat[..] {
            out.push((i, i + pat.len()));
            i += pat.len();
        } else {
            i += 1;
        }
    }
    out
}

/// Display column of character `col` in `s` (tabs to the next multiple of TAB).
pub fn display_col(s: &str, col: usize) -> usize {
    let mut x = 0;
    for c in s.chars().take(col) {
        x += if c == '\t' { TAB - x % TAB } else { c.width().unwrap_or(0) };
    }
    x
}

/// The character in a row (characters `start..end` of `line`) at display column `want`
/// from the row's start; at most the row's last character (the next row starts at `end`).
fn col_in_row(line: &str, start: usize, end: usize, want: usize) -> usize {
    let n = line.chars().count();
    let last = if end >= n { n } else { end.saturating_sub(1).max(start) };
    let x0 = display_col(line, start);
    let mut col = start;
    while col < last && display_col(line, col + 1) - x0 <= want {
        col += 1;
    }
    col
}

/// The character at display column `x` in `s` (or the end).
fn col_at(s: &str, want: usize) -> usize {
    let mut x = 0;
    for (i, c) in s.chars().enumerate() {
        let w = if c == '\t' { TAB - x % TAB } else { c.width().unwrap_or(0) };
        if x + w > want {
            return i;
        }
        x += w;
    }
    s.chars().count()
}

/// What Tab inserts: a tab when lines are indented with tabs, else the smallest
/// indentation by spaces found (2 or 4…), 4 by default.
fn detect_indent(lines: &[String]) -> String {
    let tabs = lines.iter().filter(|l| l.starts_with('\t')).count();
    let spaced: Vec<usize> = lines.iter().map(|l| l.chars().take_while(|c| *c == ' ').count()).filter(|&n| n > 0 && n <= 8).collect();
    if tabs > spaced.len() {
        return "\t".into();
    }
    let n = spaced.iter().copied().filter(|&n| n >= 2).min().unwrap_or(4);
    " ".repeat(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ed(text: &str) -> Editor {
        Editor::from_text(Path::new("x.md"), text, Stamp { size: 0, mtime_ms: 0 })
    }

    fn key(c: KeyCode) -> KeyEvent {
        KeyEvent::new(c, KeyModifiers::NONE)
    }

    fn typ(e: &mut Editor, s: &str) {
        for c in s.chars() {
            e.on_key(key(if c == '\n' { KeyCode::Enter } else { KeyCode::Char(c) }), 10);
        }
    }

    #[test]
    fn keeps_line_endings_and_bom() {
        for text in ["a\nb\n", "a\nb", "a\r\nb\r\n", "\u{feff}a\n", "", "\n"] {
            assert_eq!(ed(text).content(), text.as_bytes(), "{text:?}");
        }
        let mut e = ed("a\r\nb\r\n");
        e.on_key(key(KeyCode::End), 10);
        typ(&mut e, "\nc");
        assert_eq!(e.content(), b"a\r\nc\r\nb\r\n");
    }

    #[test]
    fn typing_and_joining() {
        let mut e = ed("  hello\nworld\n");
        e.on_key(key(KeyCode::End), 10);
        typ(&mut e, "\nthere");
        assert_eq!(e.lines, ["  hello", "  there", "world"], "Enter keeps the indentation");
        e.on_key(key(KeyCode::Down), 10);
        e.on_key(key(KeyCode::Home), 10);
        e.on_key(key(KeyCode::Home), 10);
        e.on_key(key(KeyCode::Backspace), 10);
        assert_eq!(e.lines, ["  hello", "  thereworld"]);
        assert_eq!((e.row, e.col), (1, 7));
        e.on_key(key(KeyCode::Delete), 10);
        assert_eq!(e.lines[1], "  thereorld");
        assert!(e.dirty());
    }

    #[test]
    fn up_down_keep_the_column() {
        let mut e = ed("abcdef\nab\nabcdef\n");
        e.on_key(key(KeyCode::End), 10);
        e.on_key(key(KeyCode::Down), 10);
        assert_eq!(e.col, 2);
        e.on_key(key(KeyCode::Down), 10);
        assert_eq!(e.col, 6, "back to where it was");
    }

    #[test]
    fn marks_changed_added_removed() {
        let mut e = ed("a\nb\nc\nd\n");
        e.lines[1] = "B".into();
        e.lines.insert(2, "new".into());
        let (m, removed) = e.marks();
        assert_eq!(m, [Mark::Same, Mark::Changed, Mark::Added, Mark::Same, Mark::Same]);
        assert_eq!(removed, None);
        let mut e = ed("a\nb\nc\n");
        e.lines.remove(1);
        let (m, removed) = e.marks();
        assert_eq!(m, [Mark::Same, Mark::Same]);
        assert_eq!(removed, Some(1), "removed before line 2");
    }

    #[test]
    fn esc_with_changes_asks() {
        let mut e = ed("a\n");
        assert_eq!(e.on_key(key(KeyCode::Esc), 10), Action::Leave, "nothing changed: leaves");
        typ(&mut e, "x");
        assert_eq!(e.on_key(key(KeyCode::Esc), 10), Action::None);
        assert!(e.leaving);
        assert_eq!(e.on_key(key(KeyCode::Char('x')), 10), Action::None, "any other key: keep editing");
        assert_eq!(e.lines, ["xa"], "and that key isn't typed");
        e.on_key(key(KeyCode::Esc), 10);
        assert_eq!(e.on_key(key(KeyCode::Char('y')), 10), Action::Save);
        assert!(e.leave_after_save);
    }

    #[test]
    fn wrapping() {
        assert_eq!(wrap_starts("hello world foo", 11), [0, 6]);
        assert_eq!(wrap_starts("abcdefghij", 4), [0, 4, 8]);
        assert_eq!(wrap_starts("", 4), [0]);
        assert_eq!(find_ranges("Hello hello", "HELLO"), [(0, 5), (6, 11)]);
        // down goes through the rows of a wrapped line, keeping the column
        let mut e = ed("aaaa bbbb cccc\nx\n");
        let (rows, _) = e.view(10, 5);
        assert_eq!(rows.len(), 4, "three rows and one");
        e.on_key(key(KeyCode::Right), 10);
        e.on_key(key(KeyCode::Down), 10);
        assert_eq!((e.row, e.col), (0, 6));
        e.on_key(key(KeyCode::Down), 10);
        e.on_key(key(KeyCode::Down), 10);
        assert_eq!((e.row, e.col), (1, 1));
        let (_, cursor) = e.view(10, 5);
        assert_eq!(cursor, (1, 3));
        // Alt+Z: no wrap, one row per line
        e.on_key(KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT), 10);
        assert_eq!(e.view(10, 5).0.len(), 2);
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn with(c: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(c, m)
    }

    #[test]
    fn selecting_and_replacing() {
        let mut e = ed("hello world\nsecond\n");
        // Alt+Shift+→ selects (Konsole keeps Shift+→)
        for _ in 0..5 {
            e.on_key(with(KeyCode::Right, KeyModifiers::ALT | KeyModifiers::SHIFT), 10);
        }
        assert_eq!(e.selection(), Some(((0, 0), (0, 5))));
        typ(&mut e, "bye");
        assert_eq!(e.lines[0], "bye world", "typing replaces the selection");
        // Shift+↓ selects to the next line; Backspace removes it
        e.on_key(key(KeyCode::Home), 10);
        e.on_key(key(KeyCode::Home), 10);
        e.on_key(with(KeyCode::Down, KeyModifiers::SHIFT), 10);
        e.on_key(key(KeyCode::Backspace), 10);
        assert_eq!(e.lines, ["second"]);
        // Esc drops a selection first, without leaving
        e.on_key(ctrl('a'), 10);
        assert_eq!(e.on_key(key(KeyCode::Esc), 10), Action::None);
        assert!(e.selection().is_none() && !e.leaving);
    }

    #[test]
    fn copy_cut_paste() {
        let mut e = ed("one\ntwo\nthree\n");
        // nothing selected: Ctrl+C copies the line
        assert_eq!(e.on_key(ctrl('c'), 10), Action::Copy("one\n".into()));
        // Ctrl+X cuts it
        assert_eq!(e.on_key(ctrl('x'), 10), Action::Copy("one\n".into()));
        assert_eq!(e.lines, ["two", "three"]);
        // Ctrl+L, Ctrl+L: two lines
        e.on_key(ctrl('l'), 10);
        e.on_key(ctrl('l'), 10);
        assert_eq!(e.on_key(ctrl('c'), 10), Action::Copy("two\nthree".into()));
        assert_eq!(e.on_key(ctrl('v'), 10), Action::Paste);
        // a paste of several lines
        let mut e = ed("ab\n");
        e.on_key(key(KeyCode::Right), 10);
        e.insert_text("1\n2\r\n3");
        assert_eq!(e.lines, ["a1", "2", "3b"]);
        assert_eq!((e.row, e.col), (2, 1));
    }

    #[test]
    fn undo_and_redo() {
        let mut e = ed("x\n");
        typ(&mut e, "abc");
        typ(&mut e, " def");
        assert_eq!(e.lines[0], "abc defx");
        e.on_key(ctrl('z'), 10);
        assert_eq!(e.lines[0], "abc x", "the last word typed is one step");
        e.on_key(ctrl('z'), 10);
        e.on_key(ctrl('z'), 10);
        assert_eq!(e.lines[0], "x");
        assert!(!e.dirty());
        e.on_key(ctrl('y'), 10);
        assert_eq!(e.lines[0], "abcx");
        e.on_key(with(KeyCode::Char('z'), KeyModifiers::CONTROL | KeyModifiers::SHIFT), 10);
        assert_eq!(e.lines[0], "abc x");
    }

    #[test]
    fn moving_and_indenting_lines() {
        let mut e = ed("a\nb\nc\n");
        e.on_key(key(KeyCode::Down), 10);
        e.on_key(with(KeyCode::Up, KeyModifiers::ALT), 10);
        assert_eq!(e.lines, ["b", "a", "c"]);
        assert_eq!(e.row, 0, "the cursor goes with the line");
        // two lines selected move together (a selection ending at a line's start
        // leaves that line out, as in VS Code)
        e.on_key(with(KeyCode::Down, KeyModifiers::SHIFT), 10);
        e.on_key(with(KeyCode::Down, KeyModifiers::SHIFT), 10);
        e.on_key(with(KeyCode::Down, KeyModifiers::ALT), 10);
        assert_eq!(e.lines, ["c", "b", "a"]);
        // Tab on several lines indents them, Shift+Tab outdents
        let mut e = ed("- a\n- b\n");
        e.on_key(ctrl('a'), 10);
        e.on_key(key(KeyCode::Tab), 10);
        assert_eq!(e.lines, ["    - a", "    - b"]);
        e.on_key(key(KeyCode::BackTab), 10);
        assert_eq!(e.lines, ["- a", "- b"]);
        // one undo step each
        e.on_key(ctrl('z'), 10);
        assert_eq!(e.lines, ["    - a", "    - b"]);
    }

    #[test]
    fn mouse_click_drag_and_double_click() {
        let mut e = ed("hello world\nline two\n");
        e.origin = (10, 5);
        e.view(10, 40);
        e.click(16, 5, false);
        assert_eq!((e.row, e.col), (0, 6));
        e.drag(14, 6);
        assert_eq!(e.selection(), Some(((0, 6), (1, 4))));
        // a click past the end of the text: the last line's end
        e.click(12, 9, false);
        assert_eq!((e.row, e.col), (1, 8));
        // double click: the word
        e.click(17, 5, false);
        e.click(17, 5, false);
        assert_eq!(e.selection(), Some(((0, 6), (0, 11))));
        // the wheel scrolls without moving the cursor
        e.scroll(1);
        e.view(10, 40);
        assert_eq!(e.top, 1);
    }

    #[test]
    fn cut_off_lines_are_marked() {
        let mut e = ed("0123456789abcdef\n");
        e.wrap = false;
        let (rows, _) = e.view(5, 8);
        assert_eq!(rows[0].text.to_string(), "0123456›");
        e.on_key(key(KeyCode::End), 10);
        let (rows, _) = e.view(5, 8);
        assert!(rows[0].text.to_string().starts_with('‹'));
    }

    #[test]
    fn find_in_the_file() {
        let mut e = ed("alpha\nbeta alpha\ngamma\nALPHA\n");
        e.on_key(key(KeyCode::Down), 10);
        e.on_key(ctrl('f'), 10);
        assert_eq!(e.finding.as_deref(), Some(""));
        typ(&mut e, "alp");
        // from where the cursor was: the next place, selected
        assert_eq!(e.selection(), Some(((1, 5), (1, 8))));
        assert_eq!(e.find_count(), (2, 3));
        e.on_key(key(KeyCode::Down), 10);
        assert_eq!(e.selection(), Some(((3, 0), (3, 3))), "case ignored");
        e.on_key(key(KeyCode::Enter), 10);
        assert_eq!(e.selection(), Some(((0, 0), (0, 3))), "round the end");
        e.on_key(key(KeyCode::Up), 10);
        assert_eq!(e.selection(), Some(((3, 0), (3, 3))), "and back");
        typ(&mut e, "x");
        assert_eq!(e.find_count(), (0, 0), "no match");
        assert_eq!((e.row, e.col), (3, 0), "the cursor goes back to where finding was");
        e.on_key(key(KeyCode::Backspace), 10);
        e.on_key(key(KeyCode::Esc), 10);
        assert!(e.finding.is_none() && e.find.is_none());
        assert_eq!(e.selection(), Some(((3, 0), (3, 3))), "Esc keeps the place");
        assert_eq!(e.lines[3], "ALPHA", "nothing typed into the text");
        // again: starts with the selected text, the first key replaces it
        e.on_key(ctrl('f'), 10);
        assert_eq!(e.finding.as_deref(), Some("ALP"));
        typ(&mut e, "ga");
        assert_eq!(e.finding.as_deref(), Some("ga"));
        assert_eq!(e.selection(), Some(((2, 0), (2, 2))));
        // a paste goes into the bar
        e.paste("mma\nmore");
        assert_eq!(e.finding.as_deref(), Some("gamma"));
    }

    #[test]
    fn indentation_and_tabs() {
        assert_eq!(detect_indent(&["a".into(), "  b".into(), "    c".into()]), "  ");
        assert_eq!(detect_indent(&["\ta".into(), "\tb".into()]), "\t");
        assert_eq!(detect_indent(&["a".into()]), "    ");
        assert_eq!(display_col("\tab", 2), 5);
        assert_eq!(col_at("\tab", 4), 1);
    }
}
