//! What the workers send back (listings, sizes, previews, operations done, …), and the tick.
use super::*;

impl App {
    pub fn info(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), false, Instant::now()));
    }

    pub fn fail(&mut self, m: impl Into<String>) {
        self.message = Some((m.into(), true, Instant::now()));
    }

    /// Called every frame.
    pub fn tick(&mut self) {
        // the folder index walked again when stale (checked now and then)
        if self.folders_checked.is_some_and(|t| t.elapsed() > Duration::from_secs(600)) {
            self.start_folder_index();
        }
        if let Mode::MultiRename(d) = &mut self.mode {
            d.poll();
        }
        if let Some((_, err, t)) = &self.message
            && t.elapsed() > Duration::from_secs(if *err { 8 } else { 3 })
        {
            self.message = None;
        }
        if self.reload_due.is_some_and(|t| t.elapsed() > Duration::from_millis(150)) {
            self.reload_due = None;
            self.reload();
        }
        self.flash.retain(|_, t| t.elapsed() < FLASH);
        if self.resort_due.is_some_and(|t| t.elapsed() > Duration::from_millis(500)) {
            self.resort_due = None;
            self.rebuild(None);
        }
        if let Mode::Search(s) = &mut self.mode {
            s.refresh();
            let tx = self.tx.clone();
            s.update_grep(move |g, b, done| {
                let _ = tx.send(Msg::Grep(g, b, done));
            });
        }
        self.ask_across();
        self.ask_preview();
    }

    pub fn start_search(&mut self) {
        if self.archive.is_some() {
            return self.info("Searching inside archives comes later: the quick filter works here");
        }
        let tx = self.tx.clone();
        let max = self.cfg.search_max_entries.max(1);
        let seed = self.sizes.index_items(&self.cwd, self.show_hidden, max);
        let mut s = crate::search::Search::start(self.cwd.clone(), self.show_hidden, max, &self.cfg.search_skip, seed, move |g, b, done| {
            let _ = tx.send(Msg::Found(g, b, done));
        });
        s.set_standing(&self.cfg.search_hide, dirs::home_dir().as_deref());
        s.hidden_open = self.search_hidden_open;
        // what was typed in the quick filter carries over
        s.input.set(&self.filter);
        self.set_filter(String::new());
        self.mode = Mode::Search(Box::new(s));
    }

    /// List again (hidden files toggled), keeping what was typed, the filters and the
    /// order.
    pub(super) fn restart_search(&mut self) {
        let Mode::Search(old) = &mut self.mode else { return };
        old.cancel();
        let tx = self.tx.clone();
        let max = self.cfg.search_max_entries.max(1);
        let seed = self.sizes.index_items(&old.root, self.show_hidden, max);
        let skip = old.skip().to_vec();
        let mut s = crate::search::Search::start(old.root.clone(), self.show_hidden, max, &skip, seed, move |g, b, done| {
            let _ = tx.send(Msg::Found(g, b, done));
        });
        s.input = std::mem::take(&mut old.input);
        s.grep = std::mem::take(&mut old.grep);
        s.in_grep = old.in_grep;
        s.fuzzy = old.fuzzy;
        s.regex = old.regex;
        s.ext_filter = old.ext_filter.take();
        s.size_filter = old.size_filter;
        s.sort = old.sort;
        s.all_exts = old.all_exts;
        // the config's hidden entries as they were (some may have been shown again)
        s.standing = std::mem::take(&mut old.standing);
        s.hidden_open = old.hidden_open;
        self.mode = Mode::Search(Box::new(s));
    }

    /// A click on an extension or size in a folder's preview: into that folder, and
    /// search it for those files.
    pub(super) fn search_folder_for(&mut self, facet: Facet) {
        let Some(e) = self.preview_entry().filter(|e| e.is_dir) else { return };
        self.load_dir(&e.path, None);
        self.start_search();
        if let Mode::Search(s) = &mut self.mode {
            match facet {
                Facet::Ext(x) => s.ext_filter = Some(x),
                Facet::Size(b) => s.size_filter = Some(b),
                Facet::MoreExts => {}
            }
        }
    }

    pub(super) fn on_search_key(&mut self, k: KeyEvent) {
        if self.reading && self.on_reading_key(k) {
            return;
        }
        // `:` in the name field: the command line, the search kept (`:collect` takes its hits,
        // Esc comes back). Typed in the text looked for inside files, and in a regex (`(?:`)
        if k.code == KeyCode::Char(':')
            && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            && matches!(&self.mode, Mode::Search(s) if !s.in_grep && !s.regex)
        {
            let shown = self.cmd_shown;
            let m = std::mem::replace(&mut self.mode, Mode::Normal);
            self.open_command();
            self.cmd.input.set("");
            self.mode_parked = Some((Box::new(m), shown));
            return;
        }
        let Mode::Search(s) = &mut self.mode else { return };
        let page = self.hits.list.height.max(2) as usize - 1;
        match k.code {
            // → at the end of the query on a file: read it in a wide preview
            // Tab: type the name query, or text to look for inside the files
            KeyCode::Tab | KeyCode::BackTab => s.in_grep = !s.in_grep,
            KeyCode::Right if s.typing().cursor >= s.typing().chars.len() && s.focused().is_some_and(|p| !p.is_dir()) => self.reading = true,
            // Esc: close, at the hit's folder with the hit focused (← goes back)
            KeyCode::Esc => {
                let hit = s.focused();
                s.cancel();
                self.mode = Mode::Normal;
                if let Some(p) = hit {
                    self.go_to_item(&p);
                }
            }
            KeyCode::Char('f') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                s.fuzzy = !s.fuzzy;
                s.regex = false;
                self.lit.retain(|(l, _)| *l != Lit::Matching);
                self.lit.push((Lit::Matching, Instant::now()));
                s.refresh();
            }
            // Ctrl+R: the query is a regular expression
            KeyCode::Char('r') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                s.regex = !s.regex;
                s.fuzzy = false;
                s.refresh();
                self.lit.retain(|(l, _)| *l != Lit::Matching);
                self.lit.push((Lit::Matching, Instant::now()));
            }
            // Ctrl+G: drag the selected hits (else the focused one) into other apps; the
            // search stays
            KeyCode::Char('g') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                let paths = if self.selection.is_empty() { s.focused().into_iter().collect() } else { self.ordered_selection() };
                self.drag_paths(paths);
            }
            // Ctrl+C: cancels a running copy, as in the list; else the files on the
            // clipboard (the selected hits, else the focused one)
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) && self.pending > 0 => {
                self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.info("Cancelling…");
            }
            KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                let paths = if self.selection.is_empty() { s.focused().into_iter().collect() } else { self.ordered_selection() };
                self.copy_files_of(paths);
            }
            // P: their paths as text; the search stays
            KeyCode::Char('P') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let paths = if self.selection.is_empty() { s.focused().into_iter().collect() } else { self.ordered_selection() };
                self.copy_paths_of(paths);
            }
            KeyCode::Up => s.cursor = s.cursor.saturating_sub(1),
            KeyCode::Down => s.cursor = (s.cursor + 1).min(s.hits.len().saturating_sub(1)),
            KeyCode::PageUp => s.cursor = s.cursor.saturating_sub(page),
            KeyCode::PageDown => s.cursor = (s.cursor + page).min(s.hits.len().saturating_sub(1)),
            // a space is text in the content field
            KeyCode::Char(' ') if s.in_grep => {
                s.grep.on_key(k);
            }
            KeyCode::Char(' ') | KeyCode::Insert => {
                if let Some(p) = s.focused() {
                    if !self.selection.remove(&p) {
                        self.selection.insert(p);
                    }
                    if let Mode::Search(s) = &mut self.mode {
                        s.cursor = (s.cursor + 1).min(s.hits.len().saturating_sub(1));
                    }
                }
            }
            // Backspace with nothing typed: drop the sidebar filters, then leave the
            // search where it started (like stepping back out)
            // Backspace in an empty content field: back to the name query
            KeyCode::Backspace if s.in_grep && s.grep.text().is_empty() => s.in_grep = false,
            KeyCode::Backspace if !s.in_grep && s.input.text().is_empty() => {
                if s.ext_filter.is_some() || s.size_filter.is_some() {
                    s.ext_filter = None;
                    s.size_filter = None;
                    s.refresh_filters();
                } else {
                    s.cancel();
                    self.mode = Mode::Normal;
                }
            }
            // Enter: open a file with its app (the search stays), enter a folder
            KeyCode::Enter => {
                if let Some(p) = s.focused() {
                    if p.is_dir() {
                        s.cancel();
                        self.mode = Mode::Normal;
                        self.go_to(&p);
                    } else {
                        self.open_external(&p);
                    }
                }
            }
            // the search ignores case, so capitals are free for commands: they act on
            // the hit as if Enter went there first (Q just quits)
            // A: select every hit (again: unselect them); the search stays
            KeyCode::Char('A') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hits: Vec<PathBuf> = s.hits.iter().map(|&i| s.root.join(&s.paths[i].0)).collect();
                if hits.iter().all(|p| self.selection.contains(p)) {
                    for p in &hits {
                        self.selection.remove(p);
                    }
                } else {
                    self.selection.extend(hits);
                }
            }
            // H: hidden files in or out; the search lists again and stays
            KeyCode::Char('H') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                self.show_hidden = !self.show_hidden;
                self.light(Lit::Hidden);
                self.restart_search();
                self.rebuild(None);
                self.info(if self.show_hidden { "Showing hidden files" } else { "Hiding hidden files" });
            }
            // S: how the hits are ordered; the search stays
            KeyCode::Char('S') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                s.next_sort();
                let label = s.sort_label();
                self.light(Lit::Sort);
                self.info(format!("Sorted by {label}"));
            }
            // D: to the trash, the search kept (behind the question, when one is asked)
            KeyCode::Char('D') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hit = s.focused();
                let Mode::Search(s) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                let items = if self.selection.is_empty() { hit.into_iter().collect() } else { self.ordered_selection() };
                self.mode_parked = Some((Box::new(Mode::Search(s)), self.cmd_shown));
                self.trash_paths(items, false);
                self.back_from_question();
            }
            // R renames and comes back to the search
            KeyCode::Char('R') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hit = s.focused();
                let Mode::Search(s) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                self.parked_search = Some(s);
                let items = if self.selection.is_empty() { hit.into_iter().collect() } else { self.ordered_selection() };
                self.rename_paths(items);
                if matches!(self.mode, Mode::Normal) {
                    self.unpark_search();
                }
            }
            // E: the hit in quick edit; the search waits behind it
            KeyCode::Char('E') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                if let Some(p) = s.focused().filter(|p| !p.is_dir()) {
                    self.edit = Some(p);
                }
            }
            // N T (a new folder, a new file): nothing here, a search has no folder of its own
            KeyCode::Char('N' | 'T') if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {}
            // Q quits; G (go to a typed path) leaves for where it goes
            KeyCode::Char(c @ ('Q' | 'G')) if !s.in_grep && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hit = s.focused();
                s.cancel();
                self.mode = Mode::Normal;
                if let Some(p) = hit.filter(|_| c != 'Q') {
                    self.go_to_item(&p);
                }
                self.on_list_key(k);
            }
            // the other commands (M C U Y W …): on the hit (the list goes to it behind),
            // the search kept and back once they are done (see `back_from_question`)
            KeyCode::Char(c) if !s.in_grep && c.is_ascii_uppercase() && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hit = s.focused();
                let Mode::Search(s) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                self.mode_parked = Some((Box::new(Mode::Search(s)), self.cmd_shown));
                if !matches!(c, 'U' | 'Y') && self.selection.is_empty()
                    && let Some(p) = &hit
                {
                    self.go_to_item(p);
                }
                self.on_list_key(k);
                self.back_from_question();
            }
            _ => {
                s.typing().on_key(k);
                s.refresh();
            }
        }
    }

    /// Ask the preview worker for the focused entry, if not asked yet.
    /// The entry the preview shows: the search hit while searching, else the focused row.
    /// First shown line of the preview text (0 when another file was scrolled).
    pub fn preview_offset(&self, path: &Path) -> usize {
        match self.preview_scroll.as_ref().filter(|(p, ..)| p == path) {
            Some(s) => s.1,
            // a content search hit: start a few lines above the match
            None => self.grep_line(path).map_or(0, |l| self.shown_line(path, l.saturating_sub(1) as usize).saturating_sub(3)),
        }
    }

    /// How many rows of the first line shown are scrolled above the view (wrapping).
    pub fn preview_sub(&self, path: &Path) -> usize {
        self.preview_scroll.as_ref().filter(|(p, ..)| p == path).map_or(0, |s| s.2)
    }

    /// Where source line `src` of `path` is in its preview (Markdown is rendered: lines
    /// join), and back.
    pub fn shown_line(&self, path: &Path, src: usize) -> usize {
        self.preview.as_ref().filter(|p| p.path == path).map_or(src, |p| p.shown_line(src))
    }

    pub(super) fn source_line(&self, path: &Path, shown: usize) -> usize {
        self.preview.as_ref().filter(|p| p.path == path).map_or(shown, |p| p.source_line(shown))
    }

    /// The line (1-based) where the content search matched in the focused hit `path`.
    pub fn grep_line(&self, path: &Path) -> Option<u32> {
        let s = self.search()?;
        let i = *s.hits.get(s.cursor)?;
        (s.root.join(&s.paths[i].0) == path).then(|| s.grep_hits.get(&i).map(|h| h.0)).flatten()
    }

    /// The wheel over the preview text: scroll it by `delta` lines. Returns whether it was there.
    pub(super) fn scroll_preview(&mut self, x: u16, y: u16, delta: isize) -> bool {
        let r = self.hits.preview;
        if !(x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height) {
            return false;
        }
        self.scroll_preview_by(delta);
        true
    }

    /// Scroll the preview text by `delta` lines (clamped to its end).
    pub(super) fn scroll_preview_by(&mut self, delta: isize) {
        let Some(e) = self.preview_entry() else { return };
        // a PDF turns pages: one per step
        if let Some(pages) = self.preview.as_ref().filter(|p| p.path == e.path).and_then(|p| p.pages) {
            let at = self.preview_offset(&e.path).saturating_add_signed(delta.signum()).min(pages.saturating_sub(1) as usize);
            self.preview_scroll = Some((e.path, at, 0));
            return;
        }
        // wrapping: by the rows shown (a long line is several), not by lines
        let wrapped = self.wrap.then(|| self.preview.as_ref().filter(|p| p.path == e.path)).flatten().and_then(|p| match &p.body {
            crate::preview::Body::Text(t) if p.hex.is_none() => Some((t.clone(), p.line_map.is_some())),
            _ => None,
        });
        if let Some((t, md)) = wrapped {
            let w = self.hits.preview.width as usize;
            let rows_of = |n: usize| t.get(n).map_or(1, |l| crate::markdown::wrap_rows(l.clone(), w, md).len().max(1));
            let (mut line, mut sub) = (self.preview_offset(&e.path), self.preview_sub(&e.path));
            if delta > 0 {
                // (the end in view: no further; the drawing fills the view from the end)
                if self.hits.preview_end {
                    return;
                }
                for _ in 0..delta {
                    if sub + 1 < rows_of(line) {
                        sub += 1;
                    } else if line + 1 < t.len() {
                        line += 1;
                        sub = 0;
                    }
                }
            } else {
                for _ in 0..delta.unsigned_abs() {
                    if sub > 0 {
                        sub -= 1;
                    } else if line > 0 {
                        line -= 1;
                        sub = rows_of(line) - 1;
                    }
                }
            }
            self.preview_scroll = Some((e.path, line, sub));
            return;
        }
        let max = self.hits.preview_lines.saturating_sub(self.hits.preview.height as usize);
        let at = self.preview_offset(&e.path).saturating_add_signed(delta).min(max);
        self.preview_scroll = Some((e.path, at, 0));
    }

    /// The shown lines of `path`'s preview text that contain `q` (any case).
    pub fn find_lines(&self, path: &Path, q: &str) -> Vec<usize> {
        let q = q.to_lowercase();
        match self.preview.as_ref().filter(|p| p.path == path && !q.is_empty()).map(|p| &p.body) {
            Some(crate::preview::Body::Text(t)) => {
                t.iter().enumerate().filter(|(_, l)| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>().to_lowercase().contains(&q)).map(|(i, _)| i).collect()
            }
            _ => vec![],
        }
    }

    /// Keys for `/` while reading text: open it; while typing: the text, ↓↑ (Enter,
    /// Shift+Enter) the next and previous match, Enter done, Esc closes; after: n / N
    /// (F3 / Shift+F3) step, `/` types again, Esc closes. Returns whether it took the key.
    pub(super) fn on_read_find_key(&mut self, k: KeyEvent) -> bool {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let Some(f) = self.read_find.as_mut() else {
            let text = self.preview_entry().is_some_and(|e| self.preview.as_ref().is_some_and(|p| p.path == e.path && matches!(p.body, crate::preview::Body::Text(_))));
            if text && plain && k.code == KeyCode::Char('/') {
                self.read_find = Some(ReadFind { input: TextInput::new(""), typing: true, current: None });
                return true;
            }
            return false;
        };
        if f.typing {
            match k.code {
                KeyCode::Esc => self.read_find = None,
                KeyCode::Enter if shift => self.read_find_step(-1),
                KeyCode::Enter => {
                    f.typing = false;
                    if f.current.is_none() {
                        self.read_find_step(0);
                    }
                }
                KeyCode::Down | KeyCode::F(3) if !shift => self.read_find_step(1),
                KeyCode::Up | KeyCode::F(3) => self.read_find_step(-1),
                _ => {
                    let was = f.input.text();
                    f.input.on_key(k);
                    if f.input.text() != was {
                        // as you type: the first match from the top line shown
                        f.current = None;
                        self.read_find_step(0);
                    }
                }
            }
            return true;
        }
        match k.code {
            KeyCode::Char('n') if plain => self.read_find_step(1),
            KeyCode::Char('N') if plain => self.read_find_step(-1),
            KeyCode::F(3) => self.read_find_step(if shift { -1 } else { 1 }),
            KeyCode::Char('/') if plain => {
                f.typing = true;
                f.input = TextInput::new("");
                f.current = None;
            }
            KeyCode::Esc => self.read_find = None,
            _ => return false,
        }
        true
    }

    /// Show a match of the text looked for: `d` 0 the first from the top line shown, 1
    /// the next, -1 the one before (round at the ends).
    pub(super) fn read_find_step(&mut self, d: isize) {
        let Some(e) = self.preview_entry() else { return };
        let Some(f) = self.read_find.as_ref() else { return };
        let q = f.input.text();
        let lines = self.find_lines(&e.path, &q);
        let cur = f.current.as_ref().filter(|(p, _)| *p == e.path).map(|c| c.1);
        let top = self.preview_offset(&e.path);
        let pick = match (d, cur) {
            (0, _) | (1, None) => lines.iter().find(|&&l| l >= top).or(lines.first()),
            (1, Some(c)) => lines.iter().find(|&&l| l > c).or(lines.first()),
            (_, Some(c)) => lines.iter().rev().find(|&&l| l < c).or(lines.last()),
            (_, None) => lines.iter().rev().find(|&&l| l < top).or(lines.last()),
        }
        .copied();
        let Some(pick) = pick else {
            if let Some(f) = self.read_find.as_mut() {
                f.current = None;
            }
            return;
        };
        // the match a third down the view, with what leads to it above
        let h = self.hits.preview.height as usize;
        self.preview_scroll = Some((e.path.clone(), pick.saturating_sub(h / 3), 0));
        if let Some(f) = self.read_find.as_mut() {
            f.current = Some((e.path, pick));
        }
    }

    /// Keys while reading a file. Returns false for keys that end reading (and then
    /// do what they do in the list).
    pub(super) fn on_reading_key(&mut self, k: KeyEvent) -> bool {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let page = (self.hits.preview.height as isize - 1).max(1);
        // an image: nothing to scroll, so ↑↓ go through the files as Shift+↑↓ do (a PDF
        // turns pages, a video scrubs, a DICOM file with frames turns them; a picture found
        // by content, like a DICOM file without an extension, counts as one)
        let shows_image = |e: &Entry| self.preview.as_ref().is_some_and(|p| p.path == e.path && matches!(p.body, crate::preview::Body::Image(_)));
        let image = self.preview_entry().is_some_and(|e| (e.kind == crate::theme::Kind::Image || shows_image(&e)) && !self.paged(&e));
        match k.code {
            // Shift+↑↓: the next / previous file, still reading
            KeyCode::Up | KeyCode::Down if shift || image => {
                let d = if k.code == KeyCode::Up { -1 } else { 1 };
                match &mut self.mode {
                    Mode::Search(s) => s.cursor = s.cursor.saturating_add_signed(d).min(s.hits.len().saturating_sub(1)),
                    _ => self.move_cursor(d),
                }
            }
            KeyCode::Up => self.scroll_preview_by(-1),
            KeyCode::Down => self.scroll_preview_by(1),
            KeyCode::PageUp => self.scroll_preview_by(-page),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_preview_by(page),
            KeyCode::Home => self.scroll_preview_by(isize::MIN / 2),
            KeyCode::End => self.scroll_preview_by(isize::MAX / 2),
            // → again: edit it
            KeyCode::Right => self.start_edit(),
            KeyCode::Char('z') if k.modifiers.contains(KeyModifiers::ALT) => {
                self.wrap = !self.wrap;
                self.info(if self.wrap { "Long lines wrap" } else { "Long lines run on (scroll sideways in quick edit)" });
            }
            KeyCode::Left | KeyCode::Esc => self.reading = false,
            // what only hands the file out (drag, the clipboard, its paths, its app, the
            // editor): done as in the list, still reading
            KeyCode::Char('g' | 'c') if k.modifiers == KeyModifiers::CONTROL => return false,
            KeyCode::Char('P' | 'O' | 'E') if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && matches!(self.mode, Mode::Normal) => return false,
            _ => {
                self.reading = false;
                return false;
            }
        }
        true
    }

    /// Quick edit of the file being read, from the top line shown.
    pub(super) fn start_edit(&mut self) {
        let Some(e) = self.preview_entry().filter(|e| !e.is_dir) else { return };
        // editor = "external": the editor, not quick edit
        if self.cfg.external_editor() {
            self.edit = Some(e.path.clone());
            return;
        }
        let mut ed = match crate::editor::Editor::open(&e.path, self.cfg.edit_max_bytes) {
            Ok(ed) => ed,
            Err(why) => {
                self.fail(format!("Can't edit {}: {why}", e.name));
                return;
            }
        };
        ed.wrap = self.wrap;
        // from a content search hit: the cursor on the match (when it's in view), the word
        // marked, the view where the preview was
        let shown = self.preview_offset(&e.path);
        let top = self.source_line(&e.path, shown);
        // the last source line in view (past the last shown line: the end of the file)
        let below = shown + (self.hits.preview.height as usize).max(8);
        let shown_count = self.preview.as_ref().filter(|p| p.path == e.path).and_then(|p| p.line_map.as_ref().map(|m| m.len()));
        let bottom = if shown_count.is_some_and(|n| below >= n) { usize::MAX } else { self.source_line(&e.path, below) };
        ed.find = self.search().filter(|s| s.grepping()).map(|s| s.grep.text());
        match self.grep_line(&e.path).map(|l| l.saturating_sub(1) as usize) {
            Some(m) if m >= top && m <= bottom => ed.go_to_match(m, top),
            _ => ed.go_to_line(top),
        }
        // a search waits behind the editor
        if matches!(self.mode, Mode::Search(_)) {
            let Mode::Search(s) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
            self.parked_search = Some(s);
        }
        self.reading = true;
        self.mode = Mode::Edit(Box::new(ed));
    }

    pub(super) fn on_edit_key(&mut self, k: KeyEvent) {
        let page = (self.hits.preview.height as usize).saturating_sub(1).max(1);
        let Mode::Edit(ed) = &mut self.mode else { return };
        let wrap = ed.wrap;
        let action = ed.on_key(k, page);
        if ed.wrap != wrap {
            self.lit.retain(|(x, _)| *x != Lit::Wrap);
            self.lit.push((Lit::Wrap, Instant::now()));
        }
        match action {
            crate::editor::Action::None => {}
            crate::editor::Action::Leave => self.leave_edit(),
            crate::editor::Action::Copy(text) => {
                self.edit_clip = text.clone();
                if !cfg!(test)
                    && let Some(c) = self.clipboard()
                {
                    let _ = c.set_text(text);
                }
            }
            crate::editor::Action::Paste => {
                // the system clipboard, else what quick edit copied
                let sys = if cfg!(test) { None } else { self.clipboard().and_then(|c| c.get_text().ok()) };
                let text = sys.unwrap_or_else(|| self.edit_clip.clone());
                if let Mode::Edit(ed) = &mut self.mode {
                    ed.paste(&text);
                }
            }
            crate::editor::Action::Save => {
                if ed.saving {
                    return;
                }
                if !ed.dirty() {
                    if ed.leave_after_save {
                        self.leave_edit();
                    } else {
                        self.info("Nothing changed");
                    }
                    return;
                }
                ed.saving = true;
                let req = Request::Write { path: ed.path.clone(), content: ed.content(), expect: ed.stamp };
                self.send(req);
            }
        }
    }

    /// Back to reading the file (in the search, if editing started there), where the
    /// cursor was.
    pub(super) fn leave_edit(&mut self) {
        let Mode::Edit(ed) = &self.mode else { return };
        let (real, top) = (ed.path.clone(), ed.top);
        self.wrap = ed.wrap;
        // the editor has the file a link leads to; the preview knows it by its name here
        let path = self.preview_entry().map(|e| e.path).filter(|p| std::fs::canonicalize(p).is_ok_and(|c| c == real)).unwrap_or(real);
        self.mode = Mode::Normal;
        self.unpark_search();
        self.reading = true;
        let shown = self.shown_line(&path, top);
        self.preview_scroll = Some((path, shown, 0));
    }

    pub fn preview_entry(&self) -> Option<Entry> {
        // comparing: a file on one side only (nothing to compare it with) previews as in
        // the list
        if let Mode::Compare(c) = &self.mode {
            let r = c.focused()?;
            // a probable move shows its differences instead
            if c.diff_paths(r).is_some() {
                return None;
            }
            let (root, m) = match (&r.left, &r.right) {
                (Some(m), None) => (&c.left, m),
                (None, Some(m)) => (&c.right, m),
                _ => return None,
            };
            return if m.is_dir { None } else { Entry::from_path(&crate::compare::path_of(root, &r.rel)) };
        }
        if let Some(s) = self.search() {
            return s.focused().and_then(|p| Entry::from_path(&p));
        }
        self.focused().cloned()
    }

    /// Whether `e`'s preview turns pages: a PDF, a video (positions), or a file whose
    /// preview said it has pages (a DICOM file's frames, known once the first came).
    pub(super) fn paged(&self, e: &Entry) -> bool {
        matches!(e.kind, crate::theme::Kind::Pdf | crate::theme::Kind::Video) || self.preview.as_ref().is_some_and(|p| p.path == e.path && p.pages.is_some())
    }

    pub(super) fn preview_request(&self, e: &Entry) -> crate::preview::Request {
        crate::preview::Request {
            path: e.path.clone(),
            modified: e.modified,
            is_dir: e.is_dir,
            kind: e.kind,
            max_bytes: self.cfg.preview_max_bytes,
            max_px: self.preview_px,
            png: self.image_mode == ImageMode::Direct,
            enlarge: self.cfg.preview_enlarge,
            page: if self.paged(e) { self.preview_offset(&e.path) as u32 } else { 0 },
            previewers: self.previewers.clone(),
        }
    }

    /// Ask the preview worker for the focused entry (and to prepare its neighbors).
    pub fn ask_preview(&mut self) {
        let Some(e) = self.preview_entry() else {
            // nothing focused (e.g. a search restarting): ask again when something is
            self.preview = None;
            self.preview_asked = None;
            return;
        };
        // a folder's stats come from the size scanner, which collects them on request
        // (once per focus: a folder it skips, like a network mount, isn't asked again)
        if e.is_dir && self.archive.is_none() && self.stats_asked.as_ref() != Some(&e.path) {
            self.sizes.want_stats(&e.path);
            self.stats_asked = Some(e.path.clone());
        }
        let main = self.preview_request(&e);
        let key = (e.path.clone(), e.modified, self.preview_px, main.page);
        if self.preview_asked.as_ref() == Some(&key) {
            return;
        }
        // a file: the duplicate index looks for its copies (not in archives, not over a
        // network)
        if !e.is_dir
            && self.archive.is_none()
            && self.copies.as_ref().is_none_or(|(p, _)| *p != e.path)
            && let Some(d) = &self.dupes
            && !crate::sizes::is_remote(&e.path)
        {
            self.copies = None;
            let _ = d.send(crate::dupes::Job::Look(e.path.clone()));
        }
        let mut prefetch: Vec<crate::preview::Request> = if matches!(self.mode, Mode::Normal) {
            [self.cursor + 1, self.cursor.wrapping_sub(1)].into_iter().filter_map(|r| self.row(r)).map(|n| self.preview_request(n)).collect()
        } else {
            Vec::new()
        };
        // a PDF, video or frames: the next page / position too, and the one before, so turning
        // and scrubbing are quick both ways
        if self.paged(&e) {
            let mut next = main.clone();
            next.page += 1;
            let at = main.page;
            prefetch.insert(0, next);
            if at > 0 {
                let mut prev = main.clone();
                prev.page = at - 1;
                prefetch.insert(1, prev);
            }
        }
        self.preview_asked = Some(key);
        self.preview_waiting = true;
        self.preview_waiting_since = Instant::now();
        let _ = self.preview_tx.send(crate::preview::Job { main, prefetch });
    }

    /// While the next preview is being made: the picture shown before (its path, and how
    /// many fact rows it had), kept in place for a moment instead of an empty panel, so
    /// going through pictures a slow previewer makes doesn't blink. Only for a while:
    /// a preview that takes longer shows that it's coming.
    pub fn picture_before(&self) -> Option<(PathBuf, usize)> {
        const KEEP: Duration = Duration::from_millis(600);
        let p = self.preview.as_ref()?;
        let keep = self.preview_waiting
            && self.preview_waiting_since.elapsed() < KEEP
            && self.image_mode == ImageMode::Protocol
            && matches!(p.body, crate::preview::Body::Image(_))
            && self.images.iter().any(|(q, _)| *q == p.path);
        keep.then(|| (p.path.clone(), p.facts.len()))
    }

    /// The encoded image for `path`, if one was made.
    pub fn image_for(&mut self, path: &Path) -> Option<&mut ratatui_image::protocol::StatefulProtocol> {
        self.images.iter_mut().find(|(p, _)| p == path).map(|(_, i)| i)
    }

    pub fn animating(&self) -> bool {
        self.turn.as_ref().is_some_and(|t| t.start.elapsed() < self.turn_len()) || !self.flash.is_empty() || self.pending > 0 || self.lit.iter().any(|(_, t)| t.elapsed() < LIT_FOR) || matches!(&self.mode, Mode::Compare(c) if c.outcome.is_none()) || matches!(&self.mode, Mode::Search(s) if s.matching()) || self.anim.busy()
    }

    /// The roots of the folder index: home and the bookmarks.
    pub fn folder_roots(&self) -> Vec<PathBuf> {
        let home: Vec<PathBuf> = dirs::home_dir().into_iter().collect();
        // (a bookmark inside home is walked with it)
        let marks = self.bookmarks.list.iter().map(|b| b.root.clone()).filter(|b| !home.iter().any(|h| b.starts_with(h)));
        home.iter().cloned().chain(marks).collect()
    }

    /// The folder index: read from its file at the first call, walked in a worker when it is
    /// stale (or never was). Nothing without a file to keep it (as in the tests) or with
    /// `folder_index = false`.
    pub fn start_folder_index(&mut self) {
        self.folders_checked = Some(Instant::now());
        let Some(file) = self.folders_path.clone().filter(|_| self.cfg.folder_index) else { return };
        if self.folders_walk.is_some() {
            return;
        }
        let first = self.folder_index.walked == 0 && self.folder_index.folders.is_empty();
        let now = crate::command::now_secs();
        if !first && now.saturating_sub(self.folder_index.walked) < crate::folders::STALE {
            return;
        }
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.folders_walk = Some(stop.clone());
        let (roots, skip, tx) = (self.folder_roots(), self.cfg.folder_index_skip.clone(), self.tx.clone());
        std::thread::spawn(move || {
            let read = crate::folders::FolderIndex::load(&file);
            let fresh = crate::command::now_secs().saturating_sub(read.walked) < crate::folders::STALE;
            let walked_at = read.walked;
            let _ = tx.send(Msg::Folders(read, fresh));
            if fresh && walked_at > 0 {
                return;
            }
            let folders = crate::folders::walk(&roots, &skip, crate::folders::DEPTH, crate::folders::CAP, &stop);
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let ix = crate::folders::FolderIndex { folders, walked: crate::command::now_secs(), dirty: false };
            let _ = ix.save(&file);
            let _ = tx.send(Msg::Folders(ix, true));
        });
    }

    /// The duplicate index saved (on quit), waiting a moment at most for the worker.
    pub fn save_dupes(&self) {
        if let Some(d) = &self.dupes {
            let (tx, rx) = std::sync::mpsc::channel();
            if d.send(crate::dupes::Job::Save(tx)).is_ok() {
                let _ = rx.recv_timeout(Duration::from_secs(2));
            }
        }
    }

    /// The folder index kept, if a listing corrected it since it was read (on quit).
    pub fn save_folders(&mut self) {
        if let Some(stop) = &self.folders_walk {
            stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if let Some(f) = &self.folders_path
            && self.folder_index.dirty
            && self.folder_index.walked > 0
        {
            let _ = self.folder_index.save(f);
            self.folder_index.dirty = false;
        }
    }

    /// Two panels: the files of both folders made known to the duplicate index (once per
    /// pair as listed), so the copies of the focused file are found on either side.
    pub(super) fn ask_across(&mut self) {
        let Some(p) = self.panel.as_ref() else {
            self.across_asked = None;
            return;
        };
        let key = (self.cwd.clone(), p.dir.clone(), self.entries.len(), p.entries.len());
        if self.across_asked.as_ref() == Some(&key) || self.archive.is_some() || self.collection.is_some() || crate::sizes::is_remote(&p.dir) {
            return;
        }
        let Some(d) = &self.dupes else { return };
        self.across_asked = Some(key);
        let files: Vec<PathBuf> = self.entries.iter().chain(p.entries.iter()).filter(|e| !e.is_dir && !e.is_symlink).map(|e| e.path.clone()).collect();
        if files.is_empty() {
            return;
        }
        let _ = d.send(crate::dupes::Job::Seen(files));
        // (the focused file looked at again: its copies now with what was just recorded)
        if let Some(e) = self.focused().filter(|e| !e.is_dir) {
            let _ = d.send(crate::dupes::Job::Look(e.path.clone()));
        }
    }

    /// The focused file has its content in `path` too (a folder: somewhere inside it): a
    /// green dot on its row.
    pub fn twin(&self, path: &Path) -> bool {
        let Some((of, copies)) = &self.copies else { return false };
        self.focused().is_some_and(|e| e.path == *of) && copies.iter().any(|c| c.starts_with(path))
    }

    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::Duplicates(folder, checked, groups) => self.show_duplicates(folder, checked, groups),
            Msg::Missing(to, checked, probable, missing) => self.show_missing(to, checked, probable, missing),
            Msg::Copies(p, c) => {
                if c.is_empty() {
                    self.has_copies.remove(&p);
                } else {
                    self.has_copies.insert(p.clone());
                }
                self.copies = Some((p, c));
            }
            Msg::Folders(ix, walked) => {
                // walked: fresher than anything corrected meanwhile; read: only if nothing
                // came yet
                if walked {
                    self.folders_walk = None;
                    self.folder_index = ix;
                } else if self.folder_index.folders.is_empty() {
                    self.folder_index = ix;
                }
            }
            Msg::FsChanged(dir) => {
                if dir == self.cwd && self.reload_due.is_none() {
                    self.reload_due = Some(Instant::now());
                }
            }
            Msg::Drives(d) => {
                // one plugged in (not the drives there at the start): said, as the sidebar showed it
                if self.drives_seen {
                    let new: Vec<String> = d.iter().filter(|n| !n.internal && !self.drives.iter().any(|o| o.root == n.root)).map(|n| n.label.clone()).collect();
                    if !new.is_empty() {
                        self.info(format!("{} plugged in ({} lists it)", new.join(", "), self.jump_key));
                    }
                }
                self.drives_seen = true;
                self.drives = d;
                self.attach_indexes();
            }
            Msg::Listed(dir) => self.finish_loading(&dir),
            Msg::Git(root, status) => {
                self.git_busy = false;
                if self.cfg.git && self.archive.is_none() && crate::git::repo_root(&self.cwd).as_ref() == Some(&root) {
                    self.git = status.map(Arc::new);
                }
                if std::mem::take(&mut self.git_again) {
                    self.ask_git();
                }
            }
            Msg::Enterable(dir, found) => {
                if self.listed.as_ref() == Some(&dir) {
                    self.enterable = found;
                }
            }
            Msg::Empty(dir, found) => {
                if self.listed.as_ref() == Some(&dir) {
                    let found: HashSet<PathBuf> = found.into_iter().collect();
                    for e in &mut self.entries {
                        e.empty = found.contains(&e.path);
                    }
                }
            }
            Msg::Cmd(id, e) => {
                let done = matches!(e, crate::command::Event::Done(_));
                if self.cmd.on_event(id, e) && done {
                    // what it changed shows at once
                    self.reload();
                    if let Some(r) = self.cmd.run.as_ref().filter(|_| !matches!(self.mode, Mode::Command)) {
                        let msg = match &r.status {
                            crate::command::Status::Exited(0) => format!("Done: {}", r.command),
                            crate::command::Status::Exited(c) => format!("Exit {c}: {}", r.command),
                            crate::command::Status::Stopped => format!("Stopped: {}", r.command),
                            crate::command::Status::Failed(e) => format!("Couldn't run {}: {e}", r.command),
                            crate::command::Status::Running => String::new(),
                        };
                        self.info(msg);
                    }
                }
            }
            Msg::Note(n) => self.info(n),
            Msg::Compared(g, outcome) => {
                if let Mode::Compare(c) = &mut self.mode
                    && c.generation == g
                {
                    // the cursor stays on its row (the rows found meanwhile are replaced)
                    let at = c.focused().map(|r| r.rel.clone());
                    c.outcome = Some(outcome);
                    c.found = None;
                    c.refilter_at(at);
                }
                self.ask_diff();
                self.ask_preview();
            }
            Msg::CompareFound(g, rows) => {
                if let Mode::Compare(c) = &mut self.mode
                    && c.generation == g
                    && c.outcome.is_none()
                {
                    c.found.get_or_insert_with(Default::default).rows.extend(rows);
                    c.refilter();
                }
                self.ask_diff();
                self.ask_preview();
            }
            Msg::Diffed(generation, rel, d) => {
                if let Mode::Compare(c) = &mut self.mode
                    && c.diff_gen == generation
                {
                    c.diffs.insert(rel, d);
                }
            }
            Msg::Ejected(label, root, res) => match res {
                Ok(off) => {
                    self.drives.retain(|d| d.root != root);
                    // the jump list open: its drive row went
                    let n = self.jump_rows().len();
                    if let Mode::History(h) = &mut self.mode {
                        h.cursor = h.cursor.min(n.saturating_sub(1));
                    }
                    self.info(if off { format!("{label} is off: pull it out") } else { format!("{label} unmounted: safe to pull out") });
                }
                Err(e) => self.fail(format!("Couldn't eject {label}: {e}")),
            },
            Msg::Sizes => {
                if self.sort.key == listing::SortKey::Size && self.resort_due.is_none() {
                    self.resort_due = Some(Instant::now());
                }
            }
            Msg::Found(g, batch, done) => {
                let s = match (&mut self.mode, &mut self.parked_search) {
                    (Mode::Search(s), _) => Some(s),
                    (_, Some(s)) => Some(s),
                    _ => None,
                };
                if let Some(s) = s
                    && s.generation == g
                {
                    s.add(batch, done);
                }
            }
            Msg::Grep(g, batch, done) => {
                let s = match (&mut self.mode, &mut self.parked_search) {
                    (Mode::Search(s), _) => Some(s),
                    (_, Some(s)) => Some(s),
                    _ => None,
                };
                if let Some(s) = s
                    && s.grep_gen == g
                {
                    s.add_grep(batch, done);
                }
            }
            Msg::Ops(ops::Event::Progress(p)) => {
                // the next item started: the one before is done; show it where it went
                // (the last one comes with the reload when everything is done)
                let finished = self.progress.as_ref().filter(|o| o.current != p.current && !o.current.is_empty() && !p.current.is_empty() && o.label == p.label).map(|o| o.current.clone());
                if let (Some(name), Some(dest)) = (finished, p.dest.clone()) {
                    self.arrived_in(&dest, &name);
                }
                // a new batch (or one counting again): its clock starts now
                let key = (p.label.clone(), p.total);
                // the item before is done: its mark goes
                if let Some(o) = self.progress.as_ref().filter(|o| o.label == p.label && !o.current.is_empty() && o.current != p.current) {
                    self.busy_done.insert(o.current.clone());
                }
                if self.progress_clock.as_ref().is_none_or(|(k, _)| *k != key) || self.progress.as_ref().is_some_and(|o| p.done < o.done) {
                    self.progress_clock = Some((key, Instant::now()));
                }
                self.progress = Some(p);
            }
            Msg::Preview(p) => {
                // the shown entry (for a PDF: the page wanted now)
                if self.preview_entry().is_some_and(|e| e.path == p.path && (!self.paged(&e) || self.preview_offset(&e.path) as u32 == p.page)) {
                    if let (crate::preview::Body::Image(img), Some(picker), ImageMode::Protocol) = (&p.body, &self.picker, self.image_mode) {
                        // a few encoded images are kept: moving back and forth costs nothing
                        self.images.retain(|(q, _)| *q != p.path);
                        self.images.push((p.path.clone(), picker.new_resize_protocol(img.clone())));
                        if self.images.len() > 6 {
                            self.images.remove(0);
                        }
                    }
                    self.preview = Some(p);
                    self.preview_waiting = false;
                }
            }
            Msg::Ops(ops::Event::Done { batch, error, kind, names }) => {
                self.lane_main.pop_front();
                self.busy_done.clear();
                self.busy_changed();
                let partial = ops::partial_copy(&batch, error.as_deref());
                self.op_done(batch, error.clone(), kind);
                self.ask_names(names);
                // a copy stopped part way: what it copied stays until you say otherwise
                if let (Some(to), Some(e), Mode::Normal) = (partial, error, &self.mode) {
                    self.mode = Mode::KeepOrTrash {
                        question: e,
                        keep: None,
                        trash: ops::Request::Trash { paths: vec![to] },
                        answers: ["keep what's copied".into(), "move what's copied to the trash".into()],
                    };
                }
            }
            // the quick lane's progress isn't shown: it's over at once
            Msg::QuickOps(ops::Event::Progress(_)) => {}
            Msg::QuickOps(ops::Event::Done { batch, error, kind, names }) => {
                self.lane_quick.pop_front();
                self.busy_changed();
                self.op_done(batch, error, kind);
                self.ask_names(names);
            }
        }
    }
}

impl App {
    /// A copy or move came back refused for names the target can't hold: what to do
    /// with them is asked (nothing was copied).
    fn ask_names(&mut self, names: Option<(ops::Request, Vec<PathBuf>)>) {
        if let Some((request, bad)) = names
            && matches!(self.mode, Mode::Normal)
        {
            self.mode = Mode::Names { request, bad, collect: false };
        }
    }
}
