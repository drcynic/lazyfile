//! Keys: the two schemes (vim, commander), each mode's keys, the keyboard guard.
use super::*;
use ratatui::crossterm::event::{Event, KeyEventKind};

/// Events read at once, with a paste the terminal typed in as keys (Windows: no
/// bracketed paste) made one paste again. A run of plain characters, Tabs and Enters
/// with a line break inside counts: nobody types Enter and the next key within one
/// read. Else Enter carries the indentation into each pasted line, and in the list
/// every letter would run its command.
pub fn paste_runs(events: Vec<Event>) -> Vec<Event> {
    let text_of = |e: &Event| match e {
        Event::Key(k) if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) || k.modifiers.contains(KeyModifiers::CONTROL | KeyModifiers::ALT) => match k.code {
            // (AltGr is Ctrl+Alt on Windows: @ { [ … come that way)
            KeyCode::Char(c) => Some(c),
            KeyCode::Enter => Some('\n'),
            KeyCode::Tab => Some('\t'),
            _ => None,
        },
        _ => None,
    };
    let mut out = Vec::with_capacity(events.len());
    let mut i = 0;
    while i < events.len() {
        // the longest run of text keys from here (key releases don't break it)
        let (mut j, mut text, mut keys) = (i, String::new(), Vec::new());
        while j < events.len() {
            match &events[j] {
                Event::Key(k) if k.kind == KeyEventKind::Release => {}
                e => match text_of(e) {
                    Some(c) => {
                        text.push(c);
                        keys.push(j);
                    }
                    None => break,
                },
            }
            j += 1;
        }
        // (a long one may come in parts, one ending at a line break)
        let broken = text.trim_end_matches('\n').contains('\n') || (text.ends_with('\n') && keys.len() >= 8);
        if keys.len() >= 3 && broken {
            out.push(Event::Paste(text));
            i = j;
        } else if j > i {
            out.extend(events[i..j].iter().cloned());
            i = j;
        } else {
            out.push(events[i].clone());
            i += 1;
        }
    }
    out
}

impl App {
    pub fn on_key(&mut self, k: KeyEvent) {
        // a key brings the cursor back into view
        self.follow = true;
        if let Mode::Search(s) = &mut self.mode {
            s.follow = true;
        }
        let k = self.next_previous(k);
        // `/` while reading: finding in the text (before the bindings and the vim keys:
        // n and N step through the matches)
        if !self.reading {
            self.read_find = None;
        } else if matches!(self.mode, Mode::Normal) && self.on_read_find_key(k) {
            return;
        }
        // the config's bindings, in the list and while reading (not while typing a filter)
        if matches!(self.mode, Mode::Normal) && !self.filtering {
            if let Some(t) = self.keymap.lookup(&k) {
                self.g_pending = false;
                return self.do_target(t);
            }
            if self.keymap.is_unbound(&k) {
                return;
            }
        }
        let k = if self.cfg.vim_keys() {
            match self.vim_key(k) {
                Some(k) => k,
                None => return,
            }
        } else {
            k
        };
        if !matches!(self.mode, Mode::Normal) {
            self.on_mode_key(k);
            if matches!(self.mode, Mode::Normal) {
                self.unpark_search();
                // (a question or a pick made from the search: back to it)
                self.back_from_question();
            }
            return;
        }
        self.on_normal_key(k);
    }

    /// Ctrl+N / Ctrl+P: as ↓ / ↑ wherever those go through a list of matches while
    /// typing (the list and its filter, `/` in a file being read, the search, the command
    /// line), as in vim's completion, fzf and the shell.
    /// Not in dialogs and quick edit; a binding of them in the config still wins.
    fn next_previous(&self, k: KeyEvent) -> KeyEvent {
        let code = match k.code {
            KeyCode::Char('n') => KeyCode::Down,
            KeyCode::Char('p') => KeyCode::Up,
            _ => return k,
        };
        // (not the jump list: Ctrl+N makes a new folder there, as F7)
        let lists = matches!(self.mode, Mode::Normal | Mode::Search(_) | Mode::Command);
        let bound = matches!(self.mode, Mode::Normal) && !self.filtering && self.keymap.lookup(&k).is_some();
        if k.modifiers != KeyModifiers::CONTROL || !lists || bound {
            return k;
        }
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    /// Do what a bound key or a named command means.
    pub(super) fn do_target(&mut self, t: crate::keymap::Target) {
        match t {
            crate::keymap::Target::Key(k) => self.on_normal_key(k),
            crate::keymap::Target::Filter if self.cfg.vim_keys() => {
                self.reading = false;
                self.filtering = true;
            }
            crate::keymap::Target::Filter => self.info("Type to filter"),
            crate::keymap::Target::Bookmark(n) => self.jump_to_key(n),
            crate::keymap::Target::Jump => self.open_jump(),
            crate::keymap::Target::Named("index_drive") => self.index_drive(),
            crate::keymap::Target::Named("zip_each") => self.zip_each(),
            crate::keymap::Target::Named("zip") => self.start_zip(),
            crate::keymap::Target::Named("collection") => self.open_collection(),
            crate::keymap::Target::Named("drop_collection") => self.drop_collection(),
            crate::keymap::Target::Named("extract") => self.extract(),
            // (from a key: the command line, waiting for the mode)
            crate::keymap::Target::Named("chmod") => {
                self.open_command();
                self.cmd.input.set("chmod ");
            }
            crate::keymap::Target::Named("half_page_up") => self.half_page(false),
            crate::keymap::Target::Named("half_page_down") => self.half_page(true),
            crate::keymap::Target::Named("duplicate") => self.start_input(InputKind::Duplicate),
            crate::keymap::Target::Named("compare") => self.start_compare(),
            crate::keymap::Target::Named("snapshot") => self.write_snapshot(),
            crate::keymap::Target::Named("find_duplicates") => self.find_duplicates(),
            crate::keymap::Target::Named("journal") => self.show_journal(),
            crate::keymap::Target::Named("invert_selection") => self.invert_selection(),
            crate::keymap::Target::Named("collect") => self.collect(),
            crate::keymap::Target::Named("replace_collection") => self.replace_collection(),
            crate::keymap::Target::Named("collect_copies") => self.collect_copies(),
            crate::keymap::Target::Named("collect_missing") => self.collect_missing(),
            crate::keymap::Target::Named("uncollect") => self.uncollect(),
            crate::keymap::Target::Named("config") => self.open_config(),
            crate::keymap::Target::Named("config_reset") => self.reset_config(),
            crate::keymap::Target::Named(n) => self.fail(format!("{n}: not built yet")),
        }
    }

    /// The keyboard guard: a weighty command (trash, move, copy, undo, redo) right after
    /// a *different* one is held back, with a word why. Mashed keys, a cat on the
    /// keyboard: the first one ran (and is undoable), the second doesn't.
    pub(super) fn guard_holds_back(&mut self, k: &KeyEvent) -> bool {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let what = match k.code {
            KeyCode::Char('D') | KeyCode::F(8) | KeyCode::Delete => "trash",
            KeyCode::Char('M') | KeyCode::F(6) => "move",
            KeyCode::Char('C') | KeyCode::F(5) => "copy",
            KeyCode::Char('U') => "undo",
            KeyCode::Char('z') if ctrl => "undo",
            KeyCode::Char('Y') => "redo",
            _ => return false,
        };
        let window = Duration::from_millis(self.cfg.keyboard_guard_ms);
        if window.is_zero() || self.reading {
            return false;
        }
        let now = Instant::now();
        let prev = self.last_weighty.filter(|&(w, t)| w != what && now.duration_since(t) < window).map(|(w, _)| w);
        self.last_weighty = Some((what, now));
        let Some(prev) = prev else { return false };
        const QUIPS: [&str; 5] = ["Cat on the keyboard?", "Whoa, easy there!", "Two big things in a blink?", "Is someone sitting on the keys?", "Did the dog walk across?"];
        let quip = QUIPS[self.quip % QUIPS.len()];
        self.quip += 1;
        self.fail(format!("{quip} Skipped the {what}, too fast after the {prev} (keyboard_guard_ms)"));
        true
    }

    /// `:config`: to the config file, in quick edit. With none yet, it's made first, every
    /// setting at its default and commented.
    pub(super) fn open_config(&mut self) {
        let Some(p) = self.config_path.clone() else { return self.fail("No config file here") };
        if !p.exists() {
            let made = p.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| {
                use std::io::Write;
                std::fs::OpenOptions::new().write(true).create_new(true).open(&p)?.write_all(crate::config::DEFAULT.as_bytes())
            });
            if let Err(e) = made {
                return self.fail(format!("Can't make {}: {e}", p.display()));
            }
            self.info("Made the config file, every setting at its default");
        }
        self.edit_when_listed = Some(p.clone());
        self.go_to_item(&p);
    }

    /// `:chmod MODE [-R]` on the selection (or the focused item). Asks first with `-R`,
    /// and when it would take your own way back in away.
    fn chmod(&mut self, args: &[String]) -> Result<(), String> {
        let recursive = args.iter().any(|a| a == "-R" || a == "-r");
        let spec: String = args.iter().filter(|a| !matches!(a.as_str(), "-R" | "-r")).cloned().collect::<Vec<_>>().join("");
        let parsed = crate::modes::parse(&spec)?;
        // Windows knows no execute, set-uid or sticky bits: say so instead of doing nothing
        let touches_write = parsed.apply(0o666, false) & 0o200 == 0 || parsed.apply(0o444, false) & 0o200 != 0;
        if cfg!(windows) && !touches_write {
            return Err("Windows only knows read-only: -w sets it, +w clears it (or 444, 644)".into());
        }
        let paths = self.targets();
        if paths.is_empty() {
            return Err("Nothing to change".into());
        }
        let name = |p: &PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let what = if paths.len() == 1 { name(&paths[0]) } else { format!("{} items", paths.len()) };
        // your own read (or a folder's enter) permission going: you'd be locked out
        let lockout = paths.iter().find(|p| {
            std::fs::symlink_metadata(p).is_ok_and(|m| {
                let (from, dir) = (crate::modes::of(&m), m.is_dir());
                let to = parsed.apply(from, dir);
                cfg!(unix) && from & 0o400 != 0 && (to & 0o400 == 0 || (dir && from & 0o100 != 0 && to & 0o100 == 0))
            })
        });
        let request = Request::Chmod { paths: paths.clone(), spec: spec.clone(), recursive };
        let mut question = Vec::new();
        if let Some(p) = lockout {
            question.push(format!("This takes your own access to {} away (u can bring it back).", name(p)));
        }
        let folders: Vec<&PathBuf> = paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())).collect();
        if recursive && !folders.is_empty() {
            // counted already? then say how many (the UI doesn't count now)
            let files: Option<u64> = folders.iter().map(|f| self.sizes.files(f)).sum();
            let inside = files.map(|n| format!(" ({} files)", crate::ui::grouped(n))).unwrap_or_default();
            question.push(format!("chmod {spec} on {what} and everything inside{inside}?"));
        } else if !question.is_empty() {
            question.push(format!("chmod {spec} on {what}?"));
        }
        if question.is_empty() {
            self.focus_after = self.focused().map(|e| e.path.clone());
            self.send(request);
        } else {
            self.mode = Mode::Confirm { question: question.join(" "), request, dont_ask: false };
        }
        Ok(())
    }

    /// `:config_reset`: the config file back to the defaults, saved like a quick edit (the
    /// old one kept: `u` brings it back). Settings apply at the next start.
    pub(super) fn reset_config(&mut self) {
        let Some(p) = self.config_path.clone() else { return self.fail("No config file here") };
        let Some(expect) = ops::Stamp::of(&p) else { return self.open_config() };
        if std::fs::read_to_string(&p).is_ok_and(|t| t == crate::config::DEFAULT) {
            return self.info("The config file is the default already");
        }
        self.send(Request::Write { path: p, content: crate::config::DEFAULT.as_bytes().to_vec(), expect });
        self.info("Config file reset to the defaults (u undoes); they apply at the next start");
    }

    /// `:snapshot`: a snapshot of the selection (one file, standing in the deepest folder
    /// that holds it all, with only the selected items in it); without one, of the focused
    /// folder (or, on a file, of the shown one). Written into the shown folder, in a
    /// worker. A new file: nothing is replaced.
    pub(super) fn write_snapshot(&mut self) {
        if self.archive.is_some() {
            return self.fail("Inside an archive: nothing to take a snapshot of");
        }
        let items: Vec<PathBuf> = self.selection.iter().cloned().collect();
        if items.iter().any(|p| ops::in_archive(p)) {
            return self.fail("The selection is inside an archive: nothing to take a snapshot of");
        }
        let (folder, items) = if items.is_empty() {
            (self.focused().filter(|e| e.is_dir && !e.is_symlink).map_or_else(|| self.cwd.clone(), |e| e.path.clone()), Vec::new())
        } else {
            let Some(root) = crate::snapshot::root_of(&items) else { return self.fail("No folder holds the whole selection") };
            (root, items)
        };
        if crate::drives::read_only(&self.cwd) {
            return self.fail("This folder is read-only: go to one you can write into and take the snapshot there (the selection stays)");
        }
        let name = crate::snapshot::file_name(&folder);
        let mut out = self.cwd.join(&name);
        let mut n = 2;
        while out.exists() {
            out = self.cwd.join(name.replace(".ncdu.json", &format!("-{n}.ncdu.json")));
            n += 1;
        }
        let what = folder.file_name().unwrap_or(folder.as_os_str()).to_string_lossy().into_owned();
        self.info(if items.is_empty() { format!("Taking a snapshot of {what}…") } else { format!("Taking a snapshot of {} selected in {what}…", items.len()) });
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match crate::snapshot::write_items(&folder, &items, &out, &mut |_| {}) {
                Ok(s) => format!(
                    "Snapshot written: {} ({} files, {}{})",
                    out.file_name().unwrap_or_default().to_string_lossy(),
                    s.files,
                    crate::listing::human_size(s.bytes),
                    if s.unreadable > 0 { format!(", {} unreadable", s.unreadable) } else { String::new() }
                ),
                Err(e) => format!("Snapshot failed: {e}"),
            };
            let _ = tx.send(Msg::Note(msg));
        });
    }

    /// `:collect`: added to the collection: the selection; else a search's hits; else the
    /// paths in the command output shown (relative ones from its folder). Where you are
    /// stays (a search too): `:collection` opens it.
    pub(super) fn collect(&mut self) {
        let Some(paths) = self.paths_to_collect() else { return };
        self.add_to_collection(&paths, false);
    }

    /// `:replace_collection`: the collection becomes the selection (or a search's hits, or
    /// the command output's paths), after a question; the old list kept (U brings it back).
    pub(super) fn replace_collection(&mut self) {
        let Some(paths) = self.paths_to_collect() else { return };
        self.replace_collection_with(paths);
    }

    /// `:collect_copies`: the collection becomes the file shown and its copies elsewhere
    /// (the duplicate index found them), to sort out which to keep.
    pub(super) fn collect_copies(&mut self) {
        let Some(e) = self.focused().filter(|e| !e.is_dir) else { return self.fail("Copies: focus a file") };
        let path = e.path.clone();
        match self.copies.as_ref().filter(|(p, _)| *p == path) {
            Some((_, c)) if !c.is_empty() => {
                let paths: Vec<PathBuf> = std::iter::once(path).chain(c.iter().cloned()).collect();
                self.replace_collection_with(paths);
            }
            Some(_) => self.info("No copies of it are known (the duplicate index has none)"),
            None if self.dupes.is_none() => self.fail("The duplicate index is off (duplicates = false)"),
            None => self.info("Still looking for its copies: try again in a moment"),
        }
    }

    /// `:collect_missing`: with two panels, the files below this folder whose content is
    /// nowhere below the other one become the collection (found in the background).
    pub(super) fn collect_missing(&mut self) {
        let Some(to) = self.panel.as_ref().map(|p| p.dir.clone()) else {
            return self.fail("collect_missing compares two panels: open the other folder beside this one (Tab)");
        };
        if self.archive.is_some() || self.collection.is_some() || crate::collection::is_collection(&to) {
            return self.fail("collect_missing compares two folders");
        }
        let from = self.cwd.clone();
        if from.starts_with(&to) || to.starts_with(&from) {
            return self.fail("One folder is inside the other: nothing to compare");
        }
        let Some(d) = &self.dupes else { return self.fail("The duplicate index is off (duplicates = false)") };
        let tx = self.tx.clone();
        let t = to.clone();
        let reply = Box::new(move |checked, probable, missing| {
            let _ = tx.send(Msg::Missing(t, checked, probable, missing));
        });
        let _ = d.send(crate::dupes::Job::Missing { from: from.clone(), to: to.clone(), skip: self.cfg.search_skip.clone(), reply });
        self.info(format!("Looking for what {} has that {} doesn't… (in the background)", crate::ui::tilde(&from), crate::ui::tilde(&to)));
    }

    /// What `collect_missing` found: the collection, or that nothing is missing.
    pub(super) fn show_missing(&mut self, to: PathBuf, checked: usize, probable: usize, missing: Vec<PathBuf>) {
        let by_date = if probable > 0 { format!("; {probable} matched by size and date, not read") } else { String::new() };
        if missing.is_empty() {
            return self.info(format!("All {checked} files are in {} already{by_date}", crate::ui::tilde(&to)));
        }
        let n = missing.len();
        self.replace_collection_with(missing);
        if !matches!(self.mode, Mode::Confirm { .. }) {
            self.info(format!("{n} of {checked} files are missing in {}: they are the collection now (:collection shows it){by_date}", crate::ui::tilde(&to)));
        }
    }

    /// The collection becomes `paths`, after a question when it has some (U undoes).
    fn replace_collection_with(&mut self, paths: Vec<PathBuf>) {
        let Some(dir) = self.collections_dir.clone() else { return };
        let c = crate::collection::the(&dir);
        let had = crate::collection::count(&c);
        if had == 0 {
            // (nothing to lose: no question)
            let _ = crate::collection::write(&c, &[]);
            return self.add_to_collection(&paths, false);
        }
        let Some(expect) = ops::Stamp::of(&c) else { return self.fail("Can't read the collection") };
        for p in &paths {
            self.selection.remove(p);
        }
        let (n, s) = (paths.len(), if had == 1 { "" } else { "s" });
        let question = format!("Replace the collection ({had} path{s}) with these {n}? The files stay where they are; U brings the old list back.");
        self.mode = Mode::Confirm { question, request: Request::Write { path: c, content: crate::collection::text(&paths), expect }, dont_ask: false };
    }

    /// What `collect` takes: the selection, a search's hits, or the command output's paths.
    fn paths_to_collect(&mut self) -> Option<Vec<PathBuf>> {
        let paths: Vec<PathBuf> = if !self.selection.is_empty() {
            self.ordered_selection()
        } else if let Some(s) = self.search() {
            s.hits.iter().map(|&i| s.root.join(&s.paths[i].0)).collect()
        } else if let Some(run) = &self.cmd.run {
            run.lines.iter().filter_map(|l| output_path(l, &run.dir)).collect()
        } else {
            self.fail("Nothing to collect: select something (space), search, or run a command that lists paths");
            return None;
        };
        if paths.is_empty() {
            self.fail("No paths to collect");
            return None;
        }
        Some(paths)
    }

    /// `paths` added to the collection (those it has stay where they are); `open`: shown.
    pub(crate) fn add_to_collection(&mut self, paths: &[PathBuf], open: bool) {
        let Some(dir) = self.collections_dir.clone() else { return };
        let c = crate::collection::the(&dir);
        match crate::collection::add(&c, paths) {
            Ok(n) => {
                for p in paths {
                    self.selection.remove(p);
                }
                // shown (in either list): read again
                if self.panel.as_ref().is_some_and(|p| p.dir == c) {
                    self.refresh_panel();
                }
                if open && self.cwd != c {
                    self.go_to(&c);
                } else if self.cwd == c {
                    self.reload();
                }
                let all = crate::collection::count(&c);
                let had = paths.len() - n;
                self.info(match (n, had) {
                    (0, _) => format!("All {had} are in the collection already ({all} paths; :collection shows it)"),
                    (_, 0) => format!("Added {n} to the collection ({all} paths; :collection shows it)"),
                    _ => format!("Added {n} to the collection, {had} were in it ({all} paths; :collection shows it)"),
                });
            }
            Err(e) => self.fail(format!("Can't change the collection: {e}")),
        }
    }

    /// `:collection`: the collection, opened like a folder (empty until something is added).
    pub(super) fn open_collection(&mut self) {
        let Some(dir) = self.collections_dir.clone() else { return };
        let c = crate::collection::the(&dir);
        if !c.exists()
            && let Err(e) = crate::collection::write(&c, &[])
        {
            return self.fail(format!("Can't make the collection: {e}"));
        }
        if self.cwd != c {
            self.go_to(&c);
        }
        if crate::collection::count(&c) == 0 {
            self.info("The collection is empty: :collect adds the selection, a search's hits, a command's paths");
        }
    }

    /// `:drop_collection`: the collection emptied, after a question: its file goes to the
    /// trash (journaled: `U` brings it back). The files in it stay.
    pub(super) fn drop_collection(&mut self) {
        let Some(dir) = self.collections_dir.clone() else { return };
        let c = crate::collection::the(&dir);
        let n = crate::collection::count(&c);
        if n == 0 {
            return self.info("The collection is empty already");
        }
        let s = if n == 1 { "" } else { "s" };
        let question = format!("Drop the collection ({n} path{s})? The files stay where they are; U brings it back.");
        self.mode = Mode::Confirm { question, request: Request::Trash { paths: vec![c] }, dont_ask: false };
    }

    /// `:uncollect`: the selection (or the focused row) out of the collection shown.
    pub(super) fn uncollect(&mut self) {
        let Some(c) = self.collection.clone() else { return self.fail("Not in a collection") };
        let paths = self.targets();
        match crate::collection::remove(&c, &paths) {
            Ok(n) => {
                for p in &paths {
                    self.selection.remove(p);
                }
                self.reload();
                self.info(format!("Took {n} out of the collection (the files stay)"));
            }
            Err(e) => self.fail(format!("Can't change the collection: {e}")),
        }
    }

    /// `:journal`: what lazyfile did to files, in the command output (the newest last).
    pub(super) fn show_journal(&mut self) {
        let Some(p) = self.journal_path.clone() else { return self.fail("No journal is kept") };
        let lines = crate::audit::lines(&p, JOURNAL_OPS);
        let cwd = self.cwd.clone();
        self.cmd.show_text("journal", &cwd, lines);
    }

    /// `:find_duplicates`: the files in the focused folder (or this one) with the same
    /// content, found by the duplicate index's worker; the groups show as command output.
    pub(super) fn find_duplicates(&mut self) {
        if self.archive.is_some() {
            return self.fail("Inside an archive: nothing to look through");
        }
        let Some(d) = &self.dupes else { return self.fail("duplicates = false in the config") };
        let folder = self.focused().filter(|e| e.is_dir && !e.is_symlink).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        let tx = self.tx.clone();
        let at = folder.clone();
        let reply = Box::new(move |checked, groups| {
            let _ = tx.send(Msg::Duplicates(at, checked, groups));
        });
        let _ = d.send(crate::dupes::Job::Find { folder: folder.clone(), skip: self.cfg.search_skip.clone(), reply });
        self.info(format!("Looking for duplicates in {}… (in the background)", crate::ui::tilde(&folder)));
    }

    /// The groups found: as command output, one block per group (its size, how many, the
    /// paths).
    pub(super) fn show_duplicates(&mut self, folder: PathBuf, checked: usize, groups: Vec<Vec<PathBuf>>) {
        let size = |p: &PathBuf| std::fs::symlink_metadata(p).map_or(0, |m| m.len());
        let spare: u64 = groups.iter().map(|g| size(&g[0]) * (g.len() as u64 - 1)).sum();
        let mut lines = vec![if groups.is_empty() {
            format!("No duplicates among {checked} files in {}", crate::ui::tilde(&folder))
        } else {
            format!("{} groups of copies among {checked} files in {} ({} in the extra copies)", groups.len(), crate::ui::tilde(&folder), crate::listing::human_size(spare))
        }];
        for g in &groups {
            lines.push(String::new());
            lines.push(format!("{} × {}", crate::listing::human_size(size(&g[0])), g.len()));
            lines.extend(g.iter().map(|p| format!("  {}", crate::ui::tilde(p))));
        }
        for g in &groups {
            for p in g {
                self.has_copies.insert(p.clone());
            }
        }
        self.cmd.show_text("find_duplicates", &folder, lines);
        // (they can be collected too: `collect` makes a collection of the groups' paths)
        if matches!(self.mode, Mode::Normal) {
            self.open_command();
        } else {
            self.info(format!("{} groups of duplicates found (: shows them)", groups.len()));
        }
    }

    /// `:zip_each`: the selected folders (or the focused one) each into a zip beside it,
    /// checked; asked first whether the folders stay or go to the trash. Undoable.
    pub(super) fn zip_each(&mut self) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        if let Some((inner, outer)) = App::nested(&paths) {
            return self.fail(super::operations::nested_note(inner, outer));
        }
        if let Some(p) = paths.iter().find(|p| !std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())) {
            return self.fail(format!("{} isn't a folder: only folders are zipped", p.file_name().unwrap_or_default().to_string_lossy()));
        }
        let (question, what) = match paths.as_slice() {
            [one] => (format!("Zip {} into {}.zip?", one.file_name().unwrap_or_default().to_string_lossy(), one.file_name().unwrap_or_default().to_string_lossy()), "the folder"),
            many => (format!("Zip {} folders, each into its own zip?", many.len()), "the folders"),
        };
        self.mode = Mode::KeepOrTrash {
            question,
            keep: Some(Request::Zip { folders: paths.clone(), keep: true }),
            trash: Request::Zip { folders: paths, keep: false },
            answers: [format!("zip, keep {what}"), format!("zip, move {what} to the trash")],
        };
    }

    /// `:zip`: the selection (or the focused item), files and folders, into one new zip:
    /// asks its name; it goes where `C` would copy (the other list, else here). Enter
    /// keeps the originals, Ctrl+T moves them to the trash once the zip is checked.
    /// Undoable.
    pub(super) fn start_zip(&mut self) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        if let Some((inner, outer)) = App::nested(&paths) {
            return self.fail(super::operations::nested_note(inner, outer));
        }
        if self.archive.is_some() {
            return self.fail("Inside an archive: copy out first (C), then zip");
        }
        // where C would copy; that one read-only: the folder shown (the title says why)
        let mut dir = self.target_dir();
        if crate::drives::read_only(&dir) && dir != self.cwd && self.cwd.is_dir() && !crate::drives::read_only(&self.cwd) {
            dir = self.cwd.clone();
        }
        if !dir.is_dir() {
            return self.fail("The zip needs a folder to go to: open one as the other list (or zip from a folder)");
        }
        // one item: its name; several: the folder they are in
        let stem = match paths.as_slice() {
            [p] if p.is_dir() => p.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            [p] => p.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
            _ => self.cwd.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        };
        let mut name = format!("{stem}.zip");
        let mut n = 2;
        while ops::exists(&dir.join(&name)) {
            name = format!("{stem} ({n}).zip");
            n += 1;
        }
        // the whole path, the name selected: typing replaces the name, an arrow edits it all
        let folder = crate::ui::tilde(&dir);
        let full = format!("{}/{name}", folder.trim_end_matches('/'));
        let len = full.chars().count();
        let input = TextInput::with_selected(&full, len - name.chars().count(), len);
        self.mode = Mode::Input { kind: InputKind::Zip, input, target: Some(self.target_dir()) };
    }

    /// The zip a `:zip` prompt's text names: `~` and a path from the folder shown
    /// understood, `.zip` added when left out. Err: why it can't be one.
    pub(crate) fn zip_path(&self, text: &str) -> Result<PathBuf, String> {
        let text = text.trim();
        if text.is_empty() || text.ends_with(['/', '\\']) {
            return Err("name the zip".into());
        }
        let p = expand_tilde(text);
        let p = if p.is_absolute() { p } else { self.cwd.join(p) };
        let (Some(dir), Some(name)) = (p.parent(), p.file_name()) else { return Err("name the zip".into()) };
        if !dir.is_dir() {
            return Err(format!("no folder {}", crate::ui::tilde(dir)));
        }
        let name = name.to_string_lossy();
        Ok(if name.to_lowercase().ends_with(".zip") { p.clone() } else { dir.join(format!("{name}.zip")) })
    }

    /// `:extract`: the selected archives (or the focused one) each unpacked beside it;
    /// asked first whether the archives stay or go to the trash (inside an archive
    /// nothing can go: no question). Undoable.
    pub(super) fn extract(&mut self) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        let unpackable = |p: &PathBuf| ops::in_archive(p) || matches!(crate::archive::detect(p), Some(f) if f != crate::archive::Format::Snapshot);
        if let Some(p) = paths.iter().find(|p| !unpackable(p)) {
            return self.fail(format!("{} isn't an archive: zip (and .jar, .nupkg, …), tar and tar.gz unpack", p.file_name().unwrap_or_default().to_string_lossy()));
        }
        if paths.iter().any(|p| ops::in_archive(p)) {
            return self.send(Request::Unzip { archives: paths, keep: true });
        }
        let (question, what) = match paths.as_slice() {
            [one] => (format!("Extract {}?", one.file_name().unwrap_or_default().to_string_lossy()), "the archive"),
            many => (format!("Extract {} archives, each beside itself?", many.len()), "the archives"),
        };
        self.mode = Mode::KeepOrTrash {
            question,
            keep: Some(Request::Unzip { archives: paths.clone(), keep: true }),
            trash: Request::Unzip { archives: paths, keep: false },
            answers: [format!("extract, keep {what}"), format!("extract, move {what} to the trash")],
        };
    }

    /// `:index_drive`: an index for the drive of the shown folder (kept from now on,
    /// whenever the drive is plugged in), and the whole drive counted in the
    /// background to fill it.
    pub(super) fn index_drive(&mut self) {
        let Some(d) = self.drives.iter().find(|d| self.cwd.starts_with(&d.root)) else {
            return self.fail("Not on a drive: indexes are for drives in the sidebar");
        };
        let Some(dir) = self.index_dir.clone() else { return };
        let Some(uuid) = crate::drives::fs_uuid(&d.dev) else {
            return self.fail(format!("{}: can't tell this drive's file system id", d.label));
        };
        let (root, label) = (d.root.clone(), d.label.clone());
        if !self.indexed.contains(&root) {
            self.sizes.attach_index(root.clone(), dir.join(format!("{uuid}.gz")));
            self.indexed.push(root.clone());
        }
        self.sizes.count_all(&root);
        self.info(format!("Indexing {label}: counting it in the background (the folders you look at come first)"));
    }

    /// Run a named command (`:sort size`) from the list. Err: what was wrong, shown in
    /// the row.
    pub(super) fn run_named(&mut self, action: &'static crate::keymap::Action, args: &[String]) -> Result<(), String> {
        let arg = args.join(" ");
        match (action.name, args.is_empty()) {
            (_, true) => {
                let t = action.target().ok_or_else(|| format!("{} can't be run from here", action.name))?;
                self.do_target(t);
            }
            ("sort", false) => {
                use crate::listing::SortKey;
                let key = [SortKey::Name, SortKey::Modified, SortKey::Size, SortKey::Extension]
                    .into_iter()
                    .find(|k| k.label() == arg || matches!((k, arg.as_str()), (SortKey::Modified, "modified" | "time") | (SortKey::Extension, "extension" | "ext")))
                    .ok_or_else(|| format!("sort by name, date, size or type, not \"{arg}\""))?;
                self.sort.key = key;
                self.light(Lit::Sort);
                self.rebuild(None);
                self.info(format!("Sorted by {}", key.label()));
            }
            ("goto", false) => {
                let p = expand_tilde(&arg);
                let p = if p.is_absolute() { p } else { self.cwd.join(p) };
                if !ops::exists(&p) {
                    return Err(format!("{} doesn't exist", p.display()));
                }
                self.go_to(&p);
            }
            ("filter", false) => self.set_filter(arg),
            ("chmod", false) => self.chmod(args)?,
            (name, false) => return Err(format!("{name} takes no arguments")),
        }
        Ok(())
    }

    /// The command line has the focus and shows the list of commands (not the output of
    /// the last shell command): while typing a command, or when nothing ran yet.
    pub fn cmd_list_shown(&self) -> bool {
        if !matches!(self.mode, Mode::Command) {
            return false;
        }
        let text = self.cmd.input.text();
        let t = text.trim_start();
        if t.is_empty() { self.cmd.run.is_none() || self.cmd.listing } else { !t.starts_with('!') }
    }

    /// The command line has the focus and shows the last shell command's output.
    pub fn cmd_output_shown(&self) -> bool {
        matches!(self.mode, Mode::Command) && self.cmd.run.is_some() && !self.cmd_list_shown()
    }

    /// The facts that decide which commands fit the moment.
    pub fn context(&self) -> crate::keymap::Context {
        let focus = self.focused();
        let selected_elsewhere = self.selection.iter().any(|p| p.parent() != Some(self.cwd.as_path()));
        crate::keymap::Context {
            on_folder: focus.is_some_and(|e| e.is_dir),
            on_file: focus.is_some_and(|e| !e.is_dir),
            on_archive: focus.is_some_and(is_archive) || self.entries.iter().any(|e| self.selection.contains(&e.path) && is_archive(e)),
            selected: self.selection.len(),
            selected_elsewhere,
            two_panels: self.panel.is_some(),
            in_archive: self.archive.is_some(),
            reading: self.reading,
            in_collection: self.collection.is_some(),
            has_copies: focus.is_some_and(|e| self.has_copies.contains(&e.path)),
        }
    }

    /// What the list of commands shows: all, the matches of the name being typed, or the
    /// command whose arguments are being typed. Only the commands of [`Self::cmd_rows`]
    /// (what ↑↓ choose from); a command can be in it twice (recent, here, its area).
    #[cfg(test)]
    pub fn cmd_list(&self) -> Vec<&'static crate::keymap::Action> {
        self.cmd_rows().into_iter().filter_map(|r| if let CmdRow::Cmd(a) = r { Some(a) } else { None }).collect()
    }

    /// What ↑↓ choose from in the command panel: its commands and help topics, in order.
    pub fn cmd_choices(&self) -> Vec<CmdRow> {
        self.cmd_rows().into_iter().filter(|r| matches!(r, CmdRow::Cmd(_) | CmdRow::Topic(_))).collect()
    }

    /// The chosen row of the command panel, while choosing (from the list, or the matches
    /// of a name being typed).
    pub fn cmd_chosen(&self) -> Option<CmdRow> {
        let choosing = self.cmd.listing || crate::command::naming(&self.cmd.input.text()).is_some();
        choosing.then(|| self.cmd_choices().get(self.cmd.pick).copied()).flatten()
    }

    /// The command panel's rows. An empty line: the commands run last, those that fit the
    /// moment ([`Self::context`]), then every command by area with the notes of its area.
    /// Typing a name: the matching commands, best first, then the notes that match.
    /// Typing the arguments: that command.
    pub fn cmd_rows(&self) -> Vec<CmdRow> {
        let text = self.cmd.input.text();
        if text.trim().is_empty() {
            return self.panel_rows();
        }
        if let Some(name) = crate::command::naming(&text) {
            let recent = self.cmd.recent(usize::MAX, crate::command::now_secs());
            let mut rows: Vec<CmdRow> = crate::command::matches_used(name, &recent).into_iter().map(CmdRow::Cmd).collect();
            let topics = crate::help::matching(name);
            if !topics.is_empty() {
                rows.push(CmdRow::Head("help"));
                rows.extend(topics.into_iter().map(CmdRow::Topic));
            }
            let notes = crate::command::matching_notes(name);
            if !notes.is_empty() {
                rows.push(CmdRow::Head("notes"));
                rows.extend(notes.into_iter().map(CmdRow::Note));
            }
            return rows;
        }
        match crate::command::parse(&text) {
            crate::command::Parsed::Named(n, _) => crate::command::find(&n).map(CmdRow::Cmd).into_iter().collect(),
            _ => vec![],
        }
    }

    fn panel_rows(&self) -> Vec<CmdRow> {
        use crate::keymap::{ACTIONS, Area, NOTES};
        let mut rows = Vec::new();
        // F1 from a mode: its keys and its page first
        if let Some(m) = self.mode_help {
            rows.push(CmdRow::Head(m.title));
            rows.extend(m.keys.iter().map(|(k, w)| CmdRow::Key(k, w)));
            if let Some(t) = m.topic.and_then(|n| crate::help::TOPICS.iter().find(|t| t.name == n)) {
                rows.push(CmdRow::Topic(t));
            }
        }
        let used: Vec<_> = self.cmd.recent(RECENT, crate::command::now_secs()).iter().filter_map(|n| ACTIONS.iter().find(|a| a.name == n)).collect();
        if !used.is_empty() {
            rows.push(CmdRow::Head("recent"));
            rows.extend(used.into_iter().map(CmdRow::Cmd));
        }
        let ctx = self.context();
        let mut here: Vec<_> = ACTIONS.iter().filter(|a| a.fits(&ctx)).collect();
        here.sort_by_key(|a| a.area());
        if !here.is_empty() {
            rows.push(CmdRow::Head("here"));
            rows.extend(here.into_iter().map(CmdRow::Cmd));
        }
        // the pages for what needs more than a row (`→` opens one)
        rows.push(CmdRow::Head("help"));
        rows.extend(crate::help::TOPICS.iter().map(CmdRow::Topic));
        for area in Area::ALL {
            rows.push(CmdRow::Head(area.title()));
            // (one row for the nine bookmarks: its keys say 1…9)
            let browsed = |a: &&crate::keymap::Action| a.area() == area && !(a.name.starts_with("bookmark_") && a.name != "bookmark_1");
            rows.extend(ACTIONS.iter().filter(browsed).map(CmdRow::Cmd));
            rows.extend(NOTES.iter().filter(|n| n.area == area).map(CmdRow::Note));
        }
        rows
    }

    /// The commands matching the name being typed in the command line.
    pub fn cmd_matches(&self) -> Vec<&'static crate::keymap::Action> {
        let recent = self.cmd.recent(usize::MAX, crate::command::now_secs());
        crate::command::naming(&self.cmd.input.text()).map(|n| crate::command::matches_used(n, &recent)).unwrap_or_default()
    }

    /// A key in the list (or while reading a file), after the bindings and the vim keys.
    pub(super) fn on_normal_key(&mut self, k: KeyEvent) {
        if self.guard_holds_back(&k) {
            return;
        }
        if k.modifiers == KeyModifiers::ALT {
            match k.code {
                KeyCode::Left => return self.step_history(true),
                KeyCode::Right => return self.step_history(false),
                _ => {}
            }
        }
        if k.modifiers.contains(KeyModifiers::CONTROL) && !k.modifiers.contains(KeyModifiers::SHIFT) {
            match k.code {
                KeyCode::Left => return self.panel_key(true),
                KeyCode::Right => return self.panel_key(false),
                _ => {}
            }
        }
        if self.reading && self.on_reading_key(k) {
            return;
        }
        self.on_list_key(k);
    }

    /// keys = "vim": h j k l, gg, G, J K as the arrows, Home, End and Shift+arrows; `/`
    /// starts typing into the quick filter; the other letters are the Shift commands
    /// without Shift (`.`: hidden files), Shift+digits go to a bookmark. Returns the key to
    /// handle, or None if it was handled here. Only in the list (and reading).
    pub(super) fn vim_key(&mut self, k: KeyEvent) -> Option<KeyEvent> {
        let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let arrow = |code, shift: bool| KeyEvent::new(code, if shift { KeyModifiers::SHIFT } else { KeyModifiers::NONE });
        if !matches!(self.mode, Mode::Normal) {
            return Some(k);
        }
        let g = std::mem::take(&mut self.g_pending);
        if self.filtering {
            match k.code {
                // (`?` means nothing in a filter: the help)
                KeyCode::Char('?') if plain => self.open_help(),
                KeyCode::Char(c) if plain => self.set_filter(format!("{}{c}", self.filter)),
                KeyCode::Backspace if self.filter.is_empty() => self.filtering = false,
                KeyCode::Backspace => {
                    let mut f = self.filter.clone();
                    f.pop();
                    self.set_filter(f);
                }
                // done typing, and open the match (into the folder) in one go
                KeyCode::Enter => {
                    self.filtering = false;
                    return Some(k);
                }
                KeyCode::Esc => {
                    self.filtering = false;
                    self.set_filter(String::new());
                }
                _ => return Some(k),
            }
            return None;
        }
        // Alt+h l j: history back, forward, the list (as Alt+← → ↓); Ctrl+h j l can't be
        // told from Backspace, Enter and go-to in most terminals
        if k.modifiers == KeyModifiers::ALT {
            let code = match k.code {
                KeyCode::Char('h') => KeyCode::Left,
                KeyCode::Char('l') => KeyCode::Right,
                KeyCode::Char('j') => KeyCode::Down,
                _ => return Some(k),
            };
            return Some(KeyEvent::new(code, KeyModifiers::ALT));
        }
        // Ctrl+D U: half a page down and up (as in vim; ctrl-u clears the filter while
        // typing it)
        if k.modifiers == KeyModifiers::CONTROL && matches!(k.code, KeyCode::Char('d' | 'u')) {
            self.half_page(k.code == KeyCode::Char('d'));
            return None;
        }
        if !plain {
            return Some(k);
        }
        Some(match k.code {
            // H L: history back and forward (as in ranger)
            KeyCode::Char('H') => KeyEvent::new(KeyCode::Left, KeyModifiers::ALT),
            KeyCode::Char('L') => KeyEvent::new(KeyCode::Right, KeyModifiers::ALT),
            KeyCode::Char('j') => arrow(KeyCode::Down, false),
            KeyCode::Char('k') => arrow(KeyCode::Up, false),
            KeyCode::Char('h') => arrow(KeyCode::Left, false),
            KeyCode::Char('l') => arrow(KeyCode::Right, false),
            KeyCode::Char('J') => arrow(KeyCode::Down, true),
            KeyCode::Char('K') => arrow(KeyCode::Up, true),
            KeyCode::Char('G') => arrow(KeyCode::End, false),
            KeyCode::Char('g') if g => arrow(KeyCode::Home, false),
            KeyCode::Char('g') => {
                self.g_pending = true;
                return None;
            }
            KeyCode::Char('/') => {
                self.reading = false;
                self.filtering = true;
                return None;
            }
            // Shift+1…9: go to that bookmark (on a layout whose Shift gives the digits, only
            // with Shift reported)
            KeyCode::Char(c) if let Some(n) = self.space_digit(c, k.modifiers.contains(KeyModifiers::SHIFT)).filter(|_| !c.is_ascii_digit() || k.modifiers.contains(KeyModifiers::SHIFT)) => {
                self.jump_to_key(n as u8 + 1);
                return None;
            }
            // !: a shell command (as in ranger), unless Shift+1 goes to bookmark 1 (`:!`)
            KeyCode::Char('!') => {
                self.open_command();
                self.cmd.input.set("!");
                return None;
            }
            // w: long lines wrap or not (as Alt+Z; W pins, as in the commander scheme)
            KeyCode::Char('w') => KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT),
            // the Shift commands without Shift
            KeyCode::Char('.') => KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT),
            // ... but what changes files wants Shift (D M C R N T): a stray plain letter
            // says so and does nothing (keys = "vim-direct": it acts)
            KeyCode::Char(c) if c.is_ascii_lowercase() && !self.cfg.direct_keys() && let Some(a) = crate::keymap::ACTIONS.iter().find(|a| crate::keymap::direct_key(a.name) == Some(c.encode_utf8(&mut [0; 4]))) => {
                self.info(format!("{}: {} (what changes files needs Shift)", a.key, a.what));
                return None;
            }
            KeyCode::Char(c) if c.is_ascii_lowercase() => KeyEvent::new(KeyCode::Char(c.to_ascii_uppercase()), KeyModifiers::SHIFT),
            // 1…9 alone: nothing (the bookmarks are on Shift); free for counts later
            KeyCode::Char('1'..='9') if !k.modifiers.contains(KeyModifiers::SHIFT) => {
                self.info("Bookmarks are on Shift+1…9 (or ` then 1…9)");
                return None;
            }
            // -: back to the folder before, and again back (as `cd -`)
            KeyCode::Char('-') => {
                self.previous_place();
                return None;
            }
            _ => k,
        })
    }

    /// Half a page down or up: the cursor in the list, the text while reading a file.
    fn half_page(&mut self, down: bool) {
        let rows = if self.reading { self.hits.preview.height } else { self.hits.list.height };
        let d = (rows as isize / 2).max(1) * if down { 1 } else { -1 };
        if self.reading {
            self.scroll_preview_by(d);
        } else {
            self.move_cursor(d);
        }
    }

    pub(super) fn on_list_key(&mut self, k: KeyEvent) {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let page = (self.hits.list.height as isize - 1).max(1);
        if !shift {
            self.anchor = None;
        }
        match k.code {
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End if shift && !ctrl && !alt => {
                // started on an unselected row: selects; on a selected one: unselects
                let start = self.cursor;
                let selected = self.row(start).is_some_and(|e| self.selection.contains(&e.path));
                let (a, on) = *self.anchor.get_or_insert((start, !selected));
                match k.code {
                    KeyCode::Up => self.move_cursor(-1),
                    KeyCode::Down => self.move_cursor(1),
                    KeyCode::PageUp => self.move_cursor(-page),
                    KeyCode::PageDown => self.move_cursor(page),
                    KeyCode::Home => self.cursor_to_end(false),
                    _ => self.cursor_to_end(true),
                }
                // everything between the anchor and here
                self.select_range(a, self.cursor, on);
            }
            KeyCode::Up => self.move_cursor(-1),
            KeyCode::Down => self.move_cursor(1),
            KeyCode::PageUp => self.move_cursor(-page),
            KeyCode::PageDown => self.move_cursor(page),
            KeyCode::Home => self.cursor_to_end(false),
            KeyCode::End => self.cursor_to_end(true),
            KeyCode::Left => self.go_up(),
            KeyCode::Right => self.go_right(),
            KeyCode::Enter => self.open_focused(),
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
                } else if self.cmd_shown {
                    // a running command goes on; its end shows as a message
                    self.cmd_shown = false;
                } else if self.panel.is_some() {
                    self.close_panel();
                }
            }
            KeyCode::Char(' ') | KeyCode::Insert if !ctrl => {
                self.toggle_select(self.cursor);
                self.move_cursor(1);
            }
            KeyCode::Delete if shift => self.trash_targets(true),
            KeyCode::Delete => self.trash_targets(false),
            KeyCode::F(2) => self.rename(),
            KeyCode::F(5) => self.move_or_copy(false),
            KeyCode::F(6) => self.move_or_copy(true),
            KeyCode::F(7) => self.start_input(InputKind::NewFolder),
            KeyCode::F(8) => self.trash_targets(false),
            // Tab: two panels (this list on the right); with two, switch lists.
            KeyCode::Tab if self.panel_shown() => self.swap_panel(),
            KeyCode::Tab if self.panel.is_none() => self.open_two_panels(),
            KeyCode::Tab => self.reading = false,
            KeyCode::Char('x') if ctrl => self.swap_sides(),
            KeyCode::Char('y') if ctrl => self.redo_last(),
            KeyCode::Char('z') if ctrl => self.undo_last(),
            KeyCode::Char('l') if ctrl => self.start_input(InputKind::GoTo),
            KeyCode::Char('f') if ctrl => self.start_search(),
            KeyCode::Char('c') if ctrl && self.pending > 0 => {
                self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.info("Cancelling…");
            }
            KeyCode::Char('c') if ctrl => self.copy_files(),
            KeyCode::Char('v') if ctrl => self.paste_files(),
            KeyCode::Char('g') if ctrl => self.drag(),
            KeyCode::F(1) => self.open_help(),
            KeyCode::F(10) => self.request_quit(),
            KeyCode::Char('q') if ctrl => self.request_quit(),
            KeyCode::Char('r') if ctrl => {
                self.reload();
                self.info("Reloaded");
            }
            KeyCode::Char('u') if ctrl => self.set_filter(String::new()),
            KeyCode::Char('z') if alt => {
                self.wrap = !self.wrap;
                self.info(if self.wrap { "Long lines wrap" } else { "Long lines run on" });
            }
            // Shift+digit: go to that bookmark (the layout's shifted character, or the digit
            // with Shift reported)
            KeyCode::Char(c) if !ctrl && !alt && let Some(n) = self.space_digit(c, shift).filter(|_| !c.is_ascii_digit() || shift) => self.jump_to_key(n as u8 + 1),
            KeyCode::Char(c) if !ctrl && !alt => self.on_char(c),
            _ => {}
        }
    }

    /// Which space (0-based) a Shift+digit key means: the shifted character of the
    /// keyboard layout, or the digit itself with Shift held (kitty keyboard protocol).
    pub(super) fn space_digit(&self, c: char, shift: bool) -> Option<usize> {
        self.shift_digits.iter().position(|&d| d == c).or_else(|| ('1'..='9').contains(&c).then(|| c as usize - '1' as usize).filter(|_| shift))
    }

    pub(super) fn on_char(&mut self, c: char) {
        match c {
            '?' => self.open_help(),
            '/' => self.start_search(),
            c if c == self.jump_key && !self.backtick_echo() => self.open_jump(),
            c if c == self.jump_key => {}
            ':' => self.open_command(),
            '~' => {
                if let Some(h) = dirs::home_dir() {
                    self.go_to(&h);
                }
            }
            'A' => self.select_all(),
            'H' => {
                self.show_hidden = !self.show_hidden;
                self.light(Lit::Hidden);
                self.rebuild(None);
                self.info(if self.show_hidden { "Showing hidden files" } else { "Hiding hidden files" });
            }
            'S' => {
                self.sort.key = self.sort.key.next();
                self.light(Lit::Sort);
                self.rebuild(None);
                self.info(format!("Sorted by {}", self.sort.key.label()));
            }
            'I' => {
                self.sort.reverse = !self.sort.reverse;
                self.light(Lit::Sort);
                self.rebuild(None);
            }
            'O' => {
                if let Some(p) = self.focused().map(|e| e.path.clone()) {
                    self.open_external(&p);
                }
            }
            'Q' => self.request_quit(),
            'M' => self.move_or_copy(true),
            'C' => self.move_or_copy(false),
            'D' => self.trash_targets(false),
            'R' => self.rename(),
            'N' => self.start_input(InputKind::NewFolder),
            'T' => self.start_input(InputKind::NewFile),
            'U' => self.undo_last(),
            'Y' => self.redo_last(),
            'G' => self.start_input(InputKind::GoTo),
            'W' => self.bookmark_here(),
            'P' => self.copy_paths(),
            'X' => self.uncollect(),
            'E' => {
                if let Some(e) = self.focused().filter(|e| !e.is_dir) {
                    self.edit = Some(e.path.clone());
                }
            }
            c if filter::is_filter_char(c) => {
                let f = format!("{}{c}", self.filter);
                self.set_filter(f);
            }
            _ => {}
        }
    }

    /// Eject the drive at `root`: now, or when the running operations are done (they may
    /// still be writing to it).
    pub(super) fn eject_drive(&mut self, root: &Path) {
        let Some(d) = self.drives.iter().find(|d| d.root == root) else { return };
        if let Some(why) = crate::drives::cant_eject(d) {
            return self.fail(why);
        }
        let (root, label) = (d.root.clone(), d.label.clone());
        if self.pending > 0 {
            self.eject_after = Some(root);
            self.info(format!("Ejecting {label} when the copying is done"));
        } else {
            self.start_eject(&root);
        }
    }

    pub(super) fn start_eject(&mut self, root: &Path) {
        let Some(d) = self.drives.iter().find(|d| d.root == root).cloned() else { return };
        // don't stand on it
        if self.cwd.starts_with(&d.root) {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
            self.go_to(&home);
        }
        self.info(format!("Ejecting {}…", d.label));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = crate::drives::eject(&d);
            let _ = tx.send(Msg::Ejected(d.label.clone(), d.root.clone(), res));
        });
    }
}

/// The commands run last that the command panel lists first.
const RECENT: usize = 5;

/// A row of the command panel.
#[derive(Clone, Copy)]
pub enum CmdRow {
    /// A section's heading.
    Head(&'static str),
    Cmd(&'static crate::keymap::Action),
    /// Help that is no command (a key in one place, a fact).
    Note(&'static crate::keymap::Note),
    /// A key of the mode F1 came from, and what it does there.
    Key(&'static str, &'static str),
    /// A help topic: `→` (or Enter) opens its page in the panel.
    Topic(&'static crate::help::Topic),
}

/// A path in a line of command output (`./a/b`, one in your home, `/abs`, a bare relative one,
/// indented), when it exists.
fn output_path(line: &str, dir: &Path) -> Option<PathBuf> {
    let t = line.trim();
    if t.is_empty() {
        return None;
    }
    let p = crate::app::expand_tilde(t.strip_prefix("./").unwrap_or(t));
    let p = if p.is_absolute() { p } else { dir.join(p) };
    std::fs::symlink_metadata(&p).is_ok().then_some(p)
}

/// Operations `:journal` shows (the newest).
const JOURNAL_OPS: usize = 300;
