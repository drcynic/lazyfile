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
}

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
    pub fn open(path: &Path, max: u64) -> Result<Editor, String> {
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
        let vertical = matches!(k.code, KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown);
        if !vertical {
            self.want = None;
        }
        match k.code {
            KeyCode::Char('s') if ctrl => return Action::Save,
            KeyCode::Char('z') if k.modifiers.contains(KeyModifiers::ALT) => {
                self.wrap = !self.wrap;
                self.left = 0;
            }
            KeyCode::Esc => {
                if self.dirty() {
                    self.leaving = true;
                } else {
                    return Action::Leave;
                }
            }
            KeyCode::Char(c) if !ctrl && !k.modifiers.contains(KeyModifiers::ALT) => self.insert(&c.to_string()),
            KeyCode::Tab => {
                let unit = self.indent.clone();
                self.insert(&unit);
            }
            KeyCode::Enter => self.newline(),
            KeyCode::Backspace => self.backspace(),
            KeyCode::Delete => self.delete(),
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
        let start = starts[sub];
        let end = starts.get(sub + 1).map_or(line.chars().count(), |&e| e.saturating_sub(1).max(start));
        let x0 = display_col(line, start);
        let mut col = start;
        while col < end && display_col(line, col + 1) - x0 <= want {
            col += 1;
        }
        self.row = row;
        self.col = col;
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
        let mut cursor = (0, 0);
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
            let line = &self.lines[i];
            if self.wrap {
                let starts = wrap_starts(line, width);
                for (sub, &s) in starts.iter().enumerate() {
                    let e = starts.get(sub + 1).copied().unwrap_or(usize::MAX);
                    if i == self.row && row_of(&starts, self.col) == sub {
                        cursor = (display_col(line, self.col) - display_col(line, s), rows.len());
                    }
                    if rows.len() < height {
                        rows.push(Row { line: i, first: sub == 0, text: group(cells.iter().filter(|c| c.2 >= s && c.2 < e)) });
                    }
                }
            } else {
                if i == self.row {
                    cursor = (display_col(line, self.col).saturating_sub(self.left), rows.len());
                }
                let (l, w) = (self.left, width);
                rows.push(Row { line: i, first: true, text: group(cells.iter().filter(|c| c.3 >= l && c.3 < l + w)) });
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

    #[test]
    fn indentation_and_tabs() {
        assert_eq!(detect_indent(&["a".into(), "  b".into(), "    c".into()]), "  ");
        assert_eq!(detect_indent(&["\ta".into(), "\tb".into()]), "\t");
        assert_eq!(detect_indent(&["a".into()]), "    ");
        assert_eq!(display_col("\tab", 2), 5);
        assert_eq!(col_at("\tab", 4), 1);
    }
}
