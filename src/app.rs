//! App state and input handling.
use crate::config::Config;
use crate::filter;
use crate::listing::{self, Entry, Sort};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// Messages from background workers to the UI thread.
pub enum Msg {
    /// Something changed in a watched folder.
    FsChanged(PathBuf),
}

/// Screen areas of the last frame, for the mouse.
#[derive(Default)]
pub struct Hits {
    pub list: Rect,
    /// First visible row of the list.
    pub list_offset: usize,
    /// (row rect, folder) in the path panel.
    pub path: Vec<(Rect, PathBuf)>,
}

pub struct App {
    pub cfg: Config,
    pub cwd: PathBuf,
    /// All entries of `cwd`, sorted (hidden ones included).
    pub entries: Vec<Entry>,
    /// Indexes into `entries` that are shown (hidden files removed unless shown).
    pub view: Vec<usize>,
    /// For each row of `view`: the filter's match ranges, or None if it doesn't match.
    pub matches: Vec<Option<Vec<(usize, usize)>>>,
    /// Row in `view`.
    pub cursor: usize,
    pub offset: usize,
    pub filter: String,
    pub selection: BTreeSet<PathBuf>,
    /// Anchor of a Shift+arrow range selection.
    anchor: Option<usize>,
    pub show_hidden: bool,
    pub sort: Sort,
    /// The focused name per folder, to come back to it.
    remembered: HashMap<PathBuf, String>,
    pub error: Option<String>,
    pub message: Option<(String, bool, Instant)>,
    pub help: bool,
    pub quit: bool,
    pub hits: Hits,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    /// Last left click (time, row), for double clicks.
    last_click: Option<(Instant, usize)>,
    /// Shift+digit characters on this keyboard layout.
    shift_digits: Vec<char>,
}

impl App {
    pub fn new(cfg: Config, start: PathBuf) -> App {
        let (tx, rx) = std::sync::mpsc::channel();
        let mut app = App {
            show_hidden: cfg.show_hidden,
            shift_digits: cfg.shift_digits(),
            cfg,
            cwd: start.clone(),
            entries: Vec::new(),
            view: Vec::new(),
            matches: Vec::new(),
            cursor: 0,
            offset: 0,
            filter: String::new(),
            selection: BTreeSet::new(),
            anchor: None,
            sort: Sort::default(),
            remembered: HashMap::new(),
            error: None,
            message: None,
            help: false,
            quit: false,
            hits: Hits::default(),
            tx,
            rx,
            last_click: None,
        };
        app.load_dir(&start, None);
        app
    }

    // ----- folder contents -----

    /// Show `dir`, with the cursor on `focus` (a name) if given.
    pub fn load_dir(&mut self, dir: &Path, focus: Option<&str>) {
        if let Some(e) = self.focused() {
            self.remembered.insert(self.cwd.clone(), e.name.clone());
        }
        let changed = dir != self.cwd;
        self.cwd = dir.to_path_buf();
        if changed {
            self.filter.clear();
            self.offset = 0;
            self.anchor = None;
        }
        let focus = focus.map(|s| s.to_string()).or_else(|| self.remembered.get(dir).cloned());
        match listing::read_dir(dir) {
            Ok(entries) => {
                self.entries = entries;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.error = Some(e.to_string());
            }
        }
        self.rebuild(focus.as_deref());
    }

    /// Re-read the current folder, keeping the focused entry.
    pub fn reload(&mut self) {
        let focus = self.focused().map(|e| e.name.clone());
        let cwd = self.cwd.clone();
        self.load_dir(&cwd, focus.as_deref());
    }

    /// Sort, apply hidden-file setting and filter; put the cursor on `focus` if given.
    pub fn rebuild(&mut self, focus: Option<&str>) {
        let focus = focus.map(|s| s.to_string()).or_else(|| self.focused().map(|e| e.name.clone()));
        listing::sort_entries(&mut self.entries, self.sort, &|_| None);
        self.view = (0..self.entries.len()).filter(|&i| self.show_hidden || !self.entries[i].hidden).collect();
        self.refilter();
        self.cursor = focus.and_then(|n| self.view.iter().position(|&i| self.entries[i].name == n)).unwrap_or(0);
        self.clamp_cursor();
    }

    fn refilter(&mut self) {
        self.matches = self.view.iter().map(|&i| filter::matches(&self.entries[i].name, &self.filter)).collect();
    }

    pub fn focused(&self) -> Option<&Entry> {
        self.view.get(self.cursor).map(|&i| &self.entries[i])
    }

    pub fn row(&self, r: usize) -> Option<&Entry> {
        self.view.get(r).map(|&i| &self.entries[i])
    }

    pub fn is_match(&self, r: usize) -> bool {
        self.matches.get(r).is_some_and(|m| m.is_some())
    }

    pub fn match_count(&self) -> usize {
        self.matches.iter().filter(|m| m.is_some()).count()
    }

    fn clamp_cursor(&mut self) {
        if self.view.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.view.len() {
            self.cursor = self.view.len() - 1;
        }
    }

    // ----- navigation -----

    pub fn go_up(&mut self) {
        if let Some(parent) = self.cwd.parent().map(|p| p.to_path_buf()) {
            let name = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
            self.load_dir(&parent, name.as_deref());
        }
    }

    pub fn open_focused(&mut self) {
        let Some(e) = self.focused().cloned() else { return };
        if e.is_dir {
            self.load_dir(&e.path, None);
        } else {
            self.open_external(&e.path);
        }
    }

    pub fn go_to(&mut self, dir: &Path) {
        let dir = dir.to_path_buf();
        if dir.is_dir() {
            self.load_dir(&dir, None);
        } else if let Some(parent) = dir.parent() {
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.load_dir(parent, name.as_deref());
        }
    }

    /// Open a file with the system's default application.
    pub fn open_external(&mut self, path: &Path) {
        if cfg!(test) {
            self.info(format!("Opened {}", path.display()));
            return;
        }
        #[cfg(target_os = "macos")]
        let cmd = ("open", vec![path.as_os_str().to_owned()]);
        #[cfg(windows)]
        let cmd = ("cmd", vec!["/C".into(), "start".into(), "".into(), path.as_os_str().to_owned()]);
        #[cfg(all(unix, not(target_os = "macos")))]
        let cmd = ("xdg-open", vec![path.as_os_str().to_owned()]);
        let res = std::process::Command::new(cmd.0)
            .args(&cmd.1)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match res {
            Ok(_) => self.info(format!("Opened {}", path.file_name().unwrap_or_default().to_string_lossy())),
            Err(e) => self.fail(format!("Can't open: {e}")),
        }
    }

    /// Move the cursor by `delta` rows; with a filter, only between matches.
    pub fn move_cursor(&mut self, delta: isize) {
        if self.view.is_empty() {
            return;
        }
        let n = self.view.len() as isize;
        if self.filter.is_empty() || self.match_count() == 0 {
            self.cursor = (self.cursor as isize + delta).clamp(0, n - 1) as usize;
            return;
        }
        let step = delta.signum();
        let mut left = delta.abs();
        let mut r = self.cursor as isize;
        let mut last_match = self.cursor as isize;
        while left > 0 {
            r += step;
            if r < 0 || r >= n {
                break;
            }
            if self.is_match(r as usize) {
                last_match = r;
                left -= 1;
            }
        }
        self.cursor = last_match as usize;
    }

    fn cursor_to_end(&mut self, end: bool) {
        let rows: Vec<usize> = (0..self.view.len()).filter(|&r| self.filter.is_empty() || self.is_match(r)).collect();
        if let Some(&r) = if end { rows.last() } else { rows.first() } {
            self.cursor = r;
        }
    }

    // ----- filter -----

    pub fn set_filter(&mut self, f: String) {
        self.filter = f;
        self.refilter();
        if !self.is_match(self.cursor)
            && let Some(r) = (0..self.view.len()).find(|&r| self.is_match(r))
        {
            self.cursor = r;
        }
    }

    // ----- selection -----

    pub fn toggle_select(&mut self, r: usize) {
        if let Some(e) = self.row(r) {
            let p = e.path.clone();
            if !self.selection.remove(&p) {
                self.selection.insert(p);
            }
        }
    }

    fn select_range(&mut self, a: usize, b: usize, on: bool) {
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        for r in lo..=hi {
            if !self.filter.is_empty() && !self.is_match(r) {
                continue;
            }
            if let Some(e) = self.row(r) {
                let p = e.path.clone();
                if on {
                    self.selection.insert(p);
                } else {
                    self.selection.remove(&p);
                }
            }
        }
    }

    /// Select all visible matches; if all are selected already, unselect them.
    pub fn select_all(&mut self) {
        let rows: Vec<PathBuf> =
            (0..self.view.len()).filter(|&r| self.filter.is_empty() || self.is_match(r)).filter_map(|r| self.row(r).map(|e| e.path.clone())).collect();
        if rows.iter().all(|p| self.selection.contains(p)) {
            for p in rows {
                self.selection.remove(&p);
            }
        } else {
            self.selection.extend(rows);
        }
    }

    /// Selected paths, or the focused one when nothing is selected.
    pub fn targets(&self) -> Vec<PathBuf> {
        if self.selection.is_empty() { self.focused().map(|e| vec![e.path.clone()]).unwrap_or_default() } else { self.selection.iter().cloned().collect() }
    }

    /// Folders that contain selected items (directly).
    pub fn selection_dirs(&self) -> BTreeSet<PathBuf> {
        self.selection.iter().filter_map(|p| p.parent().map(|p| p.to_path_buf())).collect()
    }

    /// Whether `dir` contains (at any depth) a selected item.
    pub fn has_selection_below(&self, dir: &Path) -> bool {
        self.selection.iter().any(|p| p != dir && p.starts_with(dir))
    }

    // ----- messages -----

    pub fn info(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), false, Instant::now()));
    }

    pub fn fail(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), true, Instant::now()));
    }

    /// Called every frame.
    pub fn tick(&mut self) {
        if let Some((_, err, t)) = &self.message
            && t.elapsed() > Duration::from_secs(if *err { 8 } else { 3 })
        {
            self.message = None;
        }
    }

    pub fn animating(&self) -> bool {
        false
    }

    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::FsChanged(dir) => {
                if dir == self.cwd {
                    self.reload();
                }
            }
        }
    }

    // ----- keys -----

    pub fn on_key(&mut self, k: KeyEvent) {
        if self.help {
            self.help = false;
            return;
        }
        self.on_list_key(k);
    }

    fn on_list_key(&mut self, k: KeyEvent) {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let page = (self.hits.list.height as isize - 1).max(1);
        if !shift {
            self.anchor = None;
        }
        match k.code {
            KeyCode::Up | KeyCode::Down if shift => {
                let a = *self.anchor.get_or_insert(self.cursor);
                self.move_cursor(if k.code == KeyCode::Up { -1 } else { 1 });
                // extend from the anchor: everything between is selected
                self.select_range(a, self.cursor, true);
            }
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::PageUp => self.move_cursor(-page),
            KeyCode::PageDown => self.move_cursor(page),
            KeyCode::Home => self.cursor_to_end(false),
            KeyCode::End => self.cursor_to_end(true),
            KeyCode::Left => self.go_up(),
            KeyCode::Right | KeyCode::Enter => self.open_focused(),
            KeyCode::Backspace => {
                if self.filter.is_empty() {
                    self.go_up();
                } else {
                    let mut f = self.filter.clone();
                    f.pop();
                    self.set_filter(f);
                }
            }
            KeyCode::Esc => {
                if !self.filter.is_empty() {
                    self.set_filter(String::new());
                } else if !self.selection.is_empty() {
                    let n = self.selection.len();
                    self.selection.clear();
                    self.info(format!("Selection cleared ({n})"));
                }
            }
            KeyCode::Char(' ') | KeyCode::Insert if !ctrl => {
                self.toggle_select(self.cursor);
                self.move_cursor(1);
            }
            KeyCode::F(1) => self.help = true,
            KeyCode::F(10) => self.quit = true,
            KeyCode::Char('q') if ctrl => self.quit = true,
            KeyCode::Char('r') if ctrl => {
                self.reload();
                self.info("Reloaded");
            }
            KeyCode::Char('u') if ctrl => self.set_filter(String::new()),
            KeyCode::Char(c) if !ctrl && !alt => self.on_char(c),
            _ => {}
        }
    }

    fn on_char(&mut self, c: char) {
        if let Some(n) = self.shift_digits.iter().position(|&d| d == c) {
            self.shift_digit(n + 1);
            return;
        }
        match c {
            '?' => self.help = true,
            '~' => {
                if let Some(h) = dirs::home_dir() {
                    self.go_to(&h);
                }
            }
            'A' => self.select_all(),
            'H' => {
                self.show_hidden = !self.show_hidden;
                self.rebuild(None);
                self.info(if self.show_hidden { "Showing hidden files" } else { "Hiding hidden files" });
            }
            'S' => {
                self.sort.key = self.sort.key.next();
                self.rebuild(None);
                self.info(format!("Sorted by {}", self.sort.key.label()));
            }
            'I' => {
                self.sort.reverse = !self.sort.reverse;
                self.rebuild(None);
            }
            'O' => {
                if let Some(p) = self.focused().map(|e| e.path.clone()) {
                    self.open_external(&p);
                }
            }
            'Q' => self.quit = true,
            c if filter::is_filter_char(c) => {
                let f = format!("{}{c}", self.filter);
                self.set_filter(f);
            }
            _ => {}
        }
    }

    /// Shift+1…9.
    fn shift_digit(&mut self, _n: usize) {}

    // ----- mouse -----

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let (x, y) = (m.column, m.row);
        let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        match m.kind {
            MouseEventKind::ScrollDown => self.move_cursor(3),
            MouseEventKind::ScrollUp => self.move_cursor(-3),
            MouseEventKind::Down(MouseButton::Left) => {
                if self.help {
                    self.help = false;
                    return;
                }
                if inside(self.hits.list) {
                    let r = self.hits.list_offset + (y - self.hits.list.y) as usize;
                    if r >= self.view.len() {
                        return;
                    }
                    if m.modifiers.contains(KeyModifiers::CONTROL) {
                        self.toggle_select(r);
                        self.cursor = r;
                        return;
                    }
                    if m.modifiers.contains(KeyModifiers::SHIFT) {
                        let a = self.cursor;
                        self.select_range(a, r, true);
                        self.cursor = r;
                        return;
                    }
                    let double = self.last_click.is_some_and(|(t, row)| row == r && t.elapsed() < Duration::from_millis(400));
                    self.cursor = r;
                    if double {
                        self.last_click = None;
                        self.open_focused();
                    } else {
                        self.last_click = Some((Instant::now(), r));
                    }
                    return;
                }
                if let Some((_, p)) = self.hits.path.iter().find(|(r, _)| inside(*r)) {
                    let p = p.clone();
                    self.go_to(&p);
                }
            }
            MouseEventKind::Down(MouseButton::Right) => {
                if inside(self.hits.list) {
                    let r = self.hits.list_offset + (y - self.hits.list.y) as usize;
                    if r < self.view.len() {
                        self.toggle_select(r);
                        self.cursor = r;
                    }
                }
            }
            _ => {}
        }
    }

    pub fn on_paste(&mut self, t: &str) {
        let t = t.trim();
        // a pasted path: go there
        let p = PathBuf::from(t);
        if p.is_absolute() && p.exists() {
            self.go_to(&p);
        } else {
            let f = format!("{}{}", self.filter, t);
            self.set_filter(f);
        }
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyEventState;

    pub fn key(code: KeyCode) -> KeyEvent {
        KeyEvent { code, modifiers: KeyModifiers::NONE, kind: ratatui::crossterm::event::KeyEventKind::Press, state: KeyEventState::NONE }
    }

    pub fn ch(c: char) -> KeyEvent {
        let mut k = key(KeyCode::Char(c));
        if c.is_uppercase() {
            k.modifiers = KeyModifiers::SHIFT;
        }
        k
    }

    pub fn fixture() -> (tempfile::TempDir, App) {
        let d = tempfile::tempdir().unwrap();
        for f in ["alpha.txt", "beta.rs", "Cargo.toml", ".hidden"] {
            std::fs::write(d.path().join(f), "x").unwrap();
        }
        std::fs::create_dir(d.path().join("src")).unwrap();
        std::fs::write(d.path().join("src/main.rs"), "fn main() {}").unwrap();
        let app = App::new(Config::default(), d.path().to_path_buf());
        (d, app)
    }

    fn names(app: &App) -> Vec<String> {
        app.view.iter().map(|&i| app.entries[i].name.clone()).collect()
    }

    #[test]
    fn folders_first_hidden_hidden() {
        let (_d, app) = fixture();
        assert_eq!(names(&app), vec!["src", "alpha.txt", "beta.rs", "Cargo.toml"]);
    }

    #[test]
    fn typing_filters_and_jumps() {
        let (_d, mut app) = fixture();
        app.on_key(ch('c'));
        app.on_key(ch('a'));
        assert_eq!(app.filter, "ca");
        assert_eq!(app.focused().unwrap().name, "Cargo.toml");
        // rows that don't match stay in the list
        assert_eq!(app.view.len(), 4);
        assert_eq!(app.match_count(), 1);
        app.on_key(key(KeyCode::Backspace));
        assert_eq!(app.filter, "c");
        app.on_key(key(KeyCode::Esc));
        assert_eq!(app.filter, "");
    }

    #[test]
    fn cursor_skips_non_matches() {
        let (_d, mut app) = fixture();
        app.on_key(ch('r'));
        // src, beta.rs, Cargo.toml match "r"; alpha.txt doesn't
        assert_eq!(app.focused().unwrap().name, "src");
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.focused().unwrap().name, "beta.rs");
    }

    #[test]
    fn navigation_remembers_position() {
        let (d, mut app) = fixture();
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, d.path().join("src"));
        assert_eq!(app.focused().unwrap().name, "main.rs");
        app.on_key(key(KeyCode::Backspace));
        assert_eq!(app.cwd, d.path());
        assert_eq!(app.focused().unwrap().name, "src");
    }

    #[test]
    fn selection_survives_folders() {
        let (d, mut app) = fixture();
        app.on_key(key(KeyCode::Down));
        app.on_key(ch(' '));
        assert!(app.selection.contains(&d.path().join("alpha.txt")));
        app.on_key(key(KeyCode::Home));
        app.on_key(key(KeyCode::Enter));
        app.on_key(ch(' '));
        assert_eq!(app.selection.len(), 2);
        assert_eq!(app.selection_dirs().len(), 2);
        assert!(app.has_selection_below(d.path()));
        app.on_key(key(KeyCode::Esc));
        assert!(app.selection.is_empty());
    }

    #[test]
    fn hidden_toggle() {
        let (_d, mut app) = fixture();
        app.on_key(ch('H'));
        assert!(names(&app).contains(&".hidden".to_string()));
    }
}
