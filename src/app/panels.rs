//! Two panels: the other list beside this one, Tab between them, M and C into it.
use super::*;

impl App {
    /// Where M and C put things: the other list's folder with two panels, else here. A
    /// selection made elsewhere (in the other list, or before coming here) comes here:
    /// it says what to bring, the list you're in where.
    pub fn target_dir(&self) -> PathBuf {
        match &self.panel {
            Some(p) if !self.selection_elsewhere() => p.dir.clone(),
            _ => self.cwd.clone(),
        }
    }
    /// Something is selected, and none of it is in this folder.
    /// Whether `p` is a row of the list shown: in this folder, or in the collection shown
    /// (whose rows come from anywhere).
    pub fn in_view(&self, p: &Path) -> bool {
        if self.collection.is_some() {
            return self.entries.iter().any(|e| e.path == p);
        }
        p.parent() == Some(self.cwd.as_path())
    }

    /// Something is selected, and all of it is in the list shown.
    pub fn selection_here(&self) -> bool {
        !self.selection.is_empty() && self.selection.iter().all(|p| self.in_view(p))
    }

    /// Something is selected, and none of it is in the list shown.
    pub fn selection_elsewhere(&self) -> bool {
        !self.selection.is_empty() && !self.selection.iter().any(|p| self.in_view(p))
    }

    /// Ctrl+← / Ctrl+→ (`left`): the other list on that side; the active list stays
    /// active. On a folder: that folder is the other list. On a file: with the other list
    /// on that side, move the selection (or the file) there; else open two panels where
    /// they were last (or here), or put the other list on that side.
    pub(super) fn panel_key(&mut self, left: bool) {
        // two panels: the folder goes the way the arrow points; toward the other list:
        // the focused folder there (on a file: this folder); toward this one: the other's
        // folder here. The active list
        // stays active, the cursor where it was
        if self.panel_shown() {
            let Some(other) = self.panel.as_ref().map(|p| p.dir.clone()) else { return };
            let toward_other = self.active_left != left;
            let name = |p: &Path| p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
            if toward_other {
                // the focused folder (or archive), else this folder
                let here = self.focused().filter(|e| e.is_dir || (self.archive.is_none() && is_archive(e))).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
                if other == here {
                    return self.info(format!("The other list shows {} already", name(&here)));
                }
                // a visit there: its old folder in its history (back after Tab brings it)
                if let Some(p) = self.panel.as_mut() {
                    let old = std::mem::replace(&mut p.dir, here.clone());
                    p.back.retain(|q| *q != old);
                    p.back.push(old);
                    p.forward.clear();
                    p.filter.clear();
                    p.offset = 0;
                    p.focus = None;
                }
                self.refresh_panel();
                self.info(format!("The other list shows {} too", name(&here)));
            } else {
                if other == self.cwd {
                    return self.info("Both lists show this folder already");
                }
                if !super::listable(&other) {
                    return self.fail(format!("{} is gone", crate::ui::tilde(&other)));
                }
                self.go_to(&other);
            }
            return;
        }
        let on_side = self.panel.is_some() && self.active_left != left;
        if let Some(d) = self.focused().filter(|e| e.is_dir || (self.archive.is_none() && is_archive(e))).map(|e| e.path.clone()) {
            self.open_panel(&d);
        } else if self.panel_shown() && on_side {
            // a file toward the other list: no move (too easy to press by accident)
            let (m, c) = if self.cfg.direct_keys() { ("m", "c") } else { ("M", "C") };
            return self.info(format!("{m} moves it to the other list, {c} copies"));
        } else if self.panel.is_none() {
            let dir = self.last_panel.clone().filter(|p| super::listable(p)).unwrap_or_else(|| self.cwd.clone());
            self.open_panel(&dir);
        }
        if self.panel.is_some() && self.active_left == left {
            self.active_left = !left;
        }
    }

    /// Tab with one list: a second beside it, in the focused folder (on a file: this
    /// folder), on the side the other list was when two panels were last closed (at first:
    /// the right); this list stays active.
    pub(super) fn open_two_panels(&mut self) {
        let dir = self.focused().filter(|e| e.is_dir || (self.archive.is_none() && is_archive(e))).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        self.open_panel(&dir);
    }


    pub fn open_panel(&mut self, dir: &Path) {
        if self.hits.width > 0 && self.hits.width < 80 {
            return self.fail("Too narrow for a second panel");
        }
        // a fresh pair: the sides as when two panels were last closed (`active_left` stays)
        self.panel = Some(Panel::at(dir));
        self.refresh_panel();
        self.reading = false;
    }

    pub fn close_panel(&mut self) {
        if let Some(p) = self.panel.take() {
            self.last_panel = Some(p.dir);
        }
    }

    /// Tab with two panels: the other list becomes the active one, with its folder,
    /// cursor, filter and history; this one becomes the target. The selection stays.
    /// Free and total bytes on the drive of the shown folder (inside an archive: of the
    /// archive's folder), as last read; read again every few seconds, in a thread.
    pub fn free_space(&mut self) -> Option<(u64, u64, bool)> {
        let dir = match &self.archive {
            Some(a) => a.parent().map(Path::to_path_buf).unwrap_or_else(|| self.cwd.clone()),
            None => self.cwd.clone(),
        };
        self.free_space_of(0, dir)
    }

    /// The same for the other list's folder (two panels).
    pub fn panel_free_space(&mut self) -> Option<(u64, u64, bool)> {
        let dir = self.panel.as_ref()?.dir.clone();
        self.free_space_of(1, dir)
    }

    fn free_space_of(&mut self, i: usize, dir: PathBuf) -> Option<(u64, u64, bool)> {
        let due = self.free_asked[i].as_ref().is_none_or(|(p, t)| *p != dir || t.elapsed() > FREE_EVERY);
        if due {
            self.free_asked[i] = Some((dir.clone(), Instant::now()));
            let slot = self.free_here[i].clone();
            let d = dir.clone();
            std::thread::spawn(move || {
                let space = crate::drives::space(&d).map(|(free, total)| (free, total, crate::drives::read_only(&d)));
                if let Ok(mut s) = slot.lock() {
                    *s = Some((d, space));
                }
            });
        }
        // the last answer, while it's for this folder's drive (a folder beside it shows
        // the same until the new answer comes)
        self.free_here[i].lock().ok().and_then(|s| s.as_ref().and_then(|(p, sp)| (*p == dir || crate::drives::same_fs(p, &dir)).then_some(*sp)).flatten())
    }

    /// `:compare`: the two panels' folders, the active list's on the left (with the right
    /// one active, the left becomes active first).
    pub fn start_compare(&mut self) {
        if self.panel.is_none() {
            return self.info("Compare only works in the two-panel layout");
        }
        if !self.active_left {
            self.swap_panel();
        }
        let Some(right) = self.panel.as_ref().map(|p| p.dir.clone()) else { return };
        let left = self.cwd.clone();
        // the selection: one folder on each side, those two compared; else a side with
        // items selected in it is only those
        let picked = |dir: &Path| -> Vec<PathBuf> { self.selection.iter().filter(|p| p.parent() == Some(dir)).cloned().collect() };
        let (ls, rs) = (picked(&left), picked(&right));
        let one_folder = |v: &[PathBuf]| matches!(v, [p] if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()));
        let names = |v: &[PathBuf]| (!v.is_empty()).then(|| v.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect::<Vec<_>>());
        let (left, right, only) = if one_folder(&ls) && one_folder(&rs) { (ls[0].clone(), rs[0].clone(), [None, None]) } else { (left, right, [names(&ls), names(&rs)]) };
        if left == right {
            return self.info("Both panels show the same folder");
        }
        self.mode = Mode::Compare(Box::new(CompareView {
            read_only: [crate::drives::read_only(&left), crate::drives::read_only(&right)],
            one_way: None,
            left,
            right,
            only,
            opts: crate::compare::Options::default(),
            outcome: None,
            found: None,
            show: self.compare_show,
            view: Vec::new(),
            cursor: 0,
            offset: 0,
            generation: 0,
            seen: Arc::default(),
            stop: Arc::default(),
            started: Instant::now(),
            diffs: HashMap::new(),
            diffs_asked: Default::default(),
            diff_gen: 0,
            diff_for: None,
            dirs: HashMap::new(),
            chosen: Default::default(),
            asking: None,
            auto_chosen: false,
            syncing: false,
            reading: false,
            diff_scroll: 0,
        }));
        self.run_compare();
    }

    /// (Re)compare in a worker; the outcome arrives as [`Msg::Compared`].
    pub(super) fn run_compare(&mut self) {
        let skip: Vec<String> = self.cfg.search_skip.iter().chain(&self.cfg.compare_skip).cloned().collect();
        let tx = self.tx.clone();
        // the two folders' sizes: how far along it is, and the time left
        if let Mode::Compare(c) = &self.mode {
            let dirs: Vec<PathBuf> = [&c.left, &c.right].into_iter().filter(|p| p.is_dir()).cloned().collect();
            self.sizes.want(dirs);
        }
        let Mode::Compare(c) = &mut self.mode else { return };
        c.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        c.generation += 1;
        c.outcome = None;
        c.found = None;
        c.view.clear();
        c.seen = Arc::default();
        c.stop = Arc::default();
        c.started = Instant::now();
        c.forget_diffs();
        c.dirs.clear();
        c.chosen.clear();
        let (l, r, only, opts, g, seen, stop) = (c.left.clone(), c.right.clone(), c.only.clone(), c.opts, c.generation, c.seen.clone(), c.stop.clone());
        std::thread::spawn(move || {
            let found_tx = tx.clone();
            let mut found = move |rows: Vec<crate::compare::Row>| {
                let _ = found_tx.send(Msg::CompareFound(g, rows));
            };
            if let Some(o) = crate::compare::compare_only(&l, &r, &only, opts, &skip, &seen, &|| stop.load(std::sync::atomic::Ordering::Relaxed), &mut found) {
                let _ = tx.send(Msg::Compared(g, o));
            }
        });
    }

    /// Work out the differences of the focused pair (two files that aren't the same) and
    /// of its neighbours, in workers; they arrive as [`Msg::Diffed`] and are kept.
    pub(super) fn ask_diff(&mut self) {
        let tx = self.tx.clone();
        let Mode::Compare(c) = &mut self.mode else { return };
        let Some(o) = c.outcome.as_ref().or(c.found.as_ref()) else { return };
        if let Some(r) = c.focused()
            && c.diff_for.as_deref() != Some(r.rel.as_str())
        {
            c.diff_for = Some(r.rel.clone());
            c.diff_scroll = 0;
        }
        // kept within bounds: past it, forgotten (and asked again as needed)
        if c.diffs_asked.len() > 200 {
            c.diffs.clear();
            c.diffs_asked.clear();
            c.diff_gen += 1;
        }
        let near = [0isize, 1, -1, 2, 3];
        for d in near {
            let Some(&i) = usize::try_from(c.cursor as isize + d).ok().and_then(|k| c.view.get(k)) else { continue };
            let r = &o.rows[i];
            if c.diffs_asked.contains(&r.rel) {
                continue;
            }
            let Some((l, rp)) = c.diff_paths(r) else { continue };
            let rel = r.rel.clone();
            c.diffs_asked.insert(rel.clone());
            let (g, tx) = (c.diff_gen, tx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Diffed(g, rel, crate::compare::diff(&l, &rp)));
            });
        }
    }

    pub(super) fn on_compare_key(&mut self, k: KeyEvent) {
        self.compare_key(k);
        self.ask_diff();
        self.ask_preview();
    }

    pub(super) fn compare_key(&mut self, k: KeyEvent) {
        // the sync asked about: y or Enter runs it, any other key doesn't
        if let Mode::Compare(c) = &mut self.mode
            && c.asking.take().is_some()
        {
            let auto = std::mem::take(&mut c.auto_chosen);
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                let (copies, moves) = (c.copies(), c.moves(false).into_iter().map(|(_, m)| m).collect::<Vec<_>>());
                if copies.is_empty() && moves.is_empty() {
                    return;
                }
                c.syncing = true;
                self.send(Request::Sync { copies, moves });
            } else if auto {
                // chosen only for this: as before
                c.chosen.clear();
            }
            return;
        }
        // long lines of the differences wrap or not (Alt+Z, as in the preview; w too)
        if (k.code == KeyCode::Char('z') && k.modifiers.contains(KeyModifiers::ALT)) || (k.code == KeyCode::Char('w') && k.modifiers.is_empty()) {
            self.wrap = !self.wrap;
            self.light(Lit::Wrap);
            return;
        }
        // quitting works here as in the list (q alone goes back)
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if matches!(k.code, KeyCode::Char('Q') | KeyCode::F(10)) || (ctrl && matches!(k.code, KeyCode::Char('q'))) {
            if let Mode::Compare(c) = &self.mode {
                c.stop.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            return self.request_quit();
        }
        let page = (self.hits.list.height as isize - 1).max(1);
        // reading a file on one side only: the arrows scroll its preview
        if matches!(&self.mode, Mode::Compare(c) if c.reading) && !k.modifiers.contains(KeyModifiers::SHIFT) && self.preview_entry().is_some() {
            let by = match k.code {
                KeyCode::Up | KeyCode::Char('k') => Some(-1),
                KeyCode::Down | KeyCode::Char('j') => Some(1),
                KeyCode::PageUp => Some(-(self.hits.preview.height as isize - 1).max(1)),
                KeyCode::PageDown => Some((self.hits.preview.height as isize - 1).max(1)),
                KeyCode::Home => Some(-(1 << 30)),
                _ => None,
            };
            if let Some(by) = by {
                return self.scroll_preview_by(by);
            }
        }
        let Mode::Compare(c) = &mut self.mode else { return };
        let n = c.view.len();
        let step = |c: &mut CompareView, d: isize| {
            if n > 0 {
                c.cursor = (c.cursor as isize + d).clamp(0, n as isize - 1) as usize;
            }
        };
        // reading the differences: the arrows scroll them, ⇧↑↓ goes to the next pair
        if c.reading {
            let shift = k.modifiers.contains(KeyModifiers::SHIFT);
            match k.code {
                KeyCode::Up if shift => step(c, -1),
                KeyCode::Down if shift => step(c, 1),
                KeyCode::Up | KeyCode::Char('k') => c.diff_scroll = c.diff_scroll.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => c.diff_scroll += 1,
                KeyCode::PageUp => c.diff_scroll = c.diff_scroll.saturating_sub(page as usize),
                KeyCode::PageDown => c.diff_scroll += page as usize,
                KeyCode::Home => c.diff_scroll = 0,
                KeyCode::Left | KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('h') => c.reading = false,
                _ => {}
            }
            return;
        }
        // still comparing: the rows can be looked at, not chosen or swapped yet (moves
        // are linked only at the end, and the walk keeps its sides)
        if c.outcome.is_none() && (matches!(k.code, KeyCode::Char('>' | '<' | ' ' | 'a' | 'c' | 'C')) || (ctrl && k.code == KeyCode::Char('x'))) {
            return self.info("Still comparing: choosing and syncing once it's done");
        }
        // a side in a snapshot or an archive: comparing only, nothing to sync
        if matches!(k.code, KeyCode::Char('>' | '<' | ' ' | 'a' | 'c' | 'C')) && (!c.left.is_dir() || !c.right.is_dir()) {
            return self.info("A snapshot or archive side is read-only: compare only, no syncing");
        }
        match k.code {
            KeyCode::Right | KeyCode::Enter | KeyCode::Char('l') => c.reading = true,
            // back to the two panels (← and Backspace too: back, as in the list)
            KeyCode::Esc | KeyCode::Char('q') | KeyCode::Left | KeyCode::Backspace | KeyCode::Char('h') => {
                c.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                self.mode = Mode::Normal;
            }
            KeyCode::Up | KeyCode::Char('k') => step(c, -1),
            KeyCode::Down | KeyCode::Char('j') => step(c, 1),
            KeyCode::PageUp => step(c, -page),
            KeyCode::PageDown => step(c, page),
            KeyCode::Home => c.cursor = 0,
            KeyCode::End => c.cursor = n.saturating_sub(1),
            // moved: to the other half (and back)
            KeyCode::Tab | KeyCode::BackTab => match c.other_half() {
                Some(v) => c.cursor = v,
                None => self.info("Not moved: no other half to go to"),
            },
            // only the rows going one way: ] to the right, [ to the left (again: both)
            KeyCode::Char(ch @ (']' | '[')) => {
                use crate::compare::Dir;
                let d = if ch == ']' { Dir::ToRight } else { Dir::ToLeft };
                c.one_way = if c.one_way == Some(d) { None } else { Some(d) };
                c.refilter();
            }
            // which rows: changed, changed + new, all
            KeyCode::Char('f') => {
                c.show = c.show.next();
                self.compare_show = c.show;
                c.refilter();
                self.light(Lit::CompareShown);
            }
            // b: by content (the start) or quick, by size and date; compared again
            // (not d, which is trash in the list)
            KeyCode::Char('b') => {
                c.opts.quick = !c.opts.quick;
                self.light(Lit::CompareDates);
                self.run_compare();
            }
            // F5 only: r renames in the list
            KeyCode::F(5) => self.run_compare(),
            // which way the focused row goes: > to the right, < to the left; chosen, and on
            // to the next row
            KeyCode::Char(ch @ ('>' | '<')) => {
                use crate::compare::Dir;
                let Some(r) = c.focused().cloned() else { return };
                let want = if ch == '>' { Dir::ToRight } else { Dir::ToLeft };
                if c.goes_to_read_only(want) {
                    return self.info(format!("The {} side is read-only: nothing goes there", if want == Dir::ToLeft { "left" } else { "right" }));
                }
                if !r.allows(want) {
                    let why = if r.left.as_ref().zip(r.right.as_ref()).is_some_and(|(a, b)| a.is_dir || b.is_dir) { "a file and a folder of the same name: nothing is replaced" } else { "nothing on that side to copy" };
                    return self.info(format!("Can't: {why}"));
                }
                if want == r.proposed() {
                    c.dirs.remove(&r.rel);
                } else {
                    c.dirs.insert(r.rel.clone(), want);
                }
                c.chosen.insert(r.rel.clone());
                step(c, 1);
            }
            // Space: the focused row chosen to sync or not, then on to the next
            KeyCode::Char(' ') => {
                let Some(r) = c.focused().cloned() else { return };
                if c.dir(&r) == crate::compare::Dir::Skip {
                    if r.moved.is_some() {
                        return self.info(if r.can_move() { "Moved: > or < says which side takes the other's place for it" } else { "Partly moved: < or > copies it across anyway" });
                    }
                    return self.info("Neither is newer: < or > says which way it goes");
                }
                if !c.chosen.remove(&r.rel) {
                    c.chosen.insert(r.rel.clone());
                }
                step(c, 1);
            }
            // a: every listed row that can go chosen (again: none)
            KeyCode::Char('a') => {
                let all: Vec<String> = c.movable().map(|r| r.rel.clone()).collect();
                if all.iter().all(|r| c.chosen.contains(r)) {
                    c.chosen.clear();
                } else {
                    c.chosen.extend(all);
                }
            }
            // undo (the last sync, or whatever was last), then compared again
            KeyCode::Char('u' | 'U') => {
                c.syncing = !self.undo.is_empty();
                self.undo_last();
            }
            // sync: armed and asked once, with the totals; nothing chosen: everything
            KeyCode::Char('c' | 'C') => {
                if c.chosen.is_empty() || c.to_sync().next().is_none() {
                    let all: Vec<String> = c.movable().map(|r| r.rel.clone()).collect();
                    c.auto_chosen = !all.is_empty();
                    c.chosen.extend(all);
                }
                let [(rn, rb, rr), (ln, lb, lr)] = c.plan(false);
                let moves = c.moves(false);
                let mr = moves.iter().filter(|(right, _)| *right).count();
                let ml = moves.len() - mr;
                if rn + ln + mr + ml == 0 {
                    return self.info("Nothing to sync: every row listed is left as it is");
                }
                let side = |n: usize, b: u64, rep: usize, arrow: &str| {
                    let replacing = if rep > 0 { format!(", {rep} replacing") } else { String::new() };
                    format!("{arrow} {n} item{} {}{replacing}", if n == 1 { "" } else { "s" }, crate::listing::human_size(b))
                };
                let mut parts = Vec::new();
                if rn > 0 {
                    parts.push(side(rn, rb, rr, "▶"));
                }
                if ln > 0 {
                    parts.push(side(ln, lb, lr, "◀"));
                }
                // moves: on the side where they happen
                if ml > 0 {
                    parts.push(format!("{ml} moved on the left"));
                }
                if mr > 0 {
                    parts.push(format!("{mr} moved on the right"));
                }
                let note = if rr + lr > 0 { " (what's replaced goes to the trash)" } else { "" };
                c.asking = Some(format!("Sync {}?{note}", parts.join(" · ")));
            }
            // the sides swap: here and in the two panels behind
            KeyCode::Char('x') if ctrl => {
                c.swap();
                self.active_left = !self.active_left;
            }
            _ => {}
        }
    }

    /// A label's state just changed: it lights up (see [`Lit`]).
    pub fn light(&mut self, l: Lit) {
        self.lit.retain(|(x, _)| *x != l);
        self.lit.push((l, Instant::now()));
    }

    /// How lit a label is: 1 just changed, fading to 0; None when not lit.
    pub fn lit(&self, l: Lit) -> Option<f32> {
        self.lit.iter().find(|(x, _)| *x == l).map(|(_, t)| t.elapsed()).filter(|e| *e < LIT_FOR).map(|e| 1.0 - e.as_secs_f32() / LIT_FOR.as_secs_f32())
    }

    /// Ctrl+X: the two lists change sides; the active one keeps its folder, cursor and
    /// selection, and stays active.
    pub fn swap_sides(&mut self) {
        if self.panel.is_none() {
            return self.info("One list: tab opens a second");
        }
        self.active_left = !self.active_left;
    }

    pub fn swap_panel(&mut self) {
        // (its folder gone: it climbs to the nearest one still there first; never stuck)
        if self.panel.as_ref().is_some_and(|p| !super::listable(&p.dir)) {
            self.refresh_panel();
        }
        let Some(p) = self.panel.take() else { return };
        let focus = self.focused().map(|e| e.name.clone());
        // (its scroll position too: it shows the same rows once it is the other list)
        let mine = Panel { filter: std::mem::take(&mut self.filter), back: std::mem::take(&mut self.back), forward: std::mem::take(&mut self.forward), focus, offset: self.offset, ..Panel::at(&self.cwd) };
        self.back = p.back;
        self.forward = p.forward;
        // not a visit: each list keeps its own history; and no folder transition: the lists
        // change sides (the layout eases that), the old rows mustn't fade out in the other
        // column. They are kept for the list that narrows: it is drawn from them meanwhile.
        self.across_shot = Some((std::mem::take(&mut self.list_shot), std::mem::take(&mut self.list_fixed)));
        self.stepping = true;
        self.load_dir(&p.dir, p.focus.as_deref());
        self.stepping = false;
        if !p.filter.is_empty() {
            self.set_filter(p.filter);
        }
        self.panel = Some(mine);
        self.refresh_panel();
        self.active_left = !self.active_left;
    }

    /// Read the panel's folder again (after operations, on reload).
    /// An item arrived in `dest` (a copy or move running): it's added to the target
    /// panel or the list showing `dest`, and glows as it lands. Only the item is read: a
    /// big folder on a slow drive isn't read again for every item.
    pub(super) fn arrived_in(&mut self, dest: &Path, name: &str) {
        let path = dest.join(name);
        let shown_in_panel = self.panel.as_ref().is_some_and(|p| p.dir == dest);
        if !shown_in_panel && self.cwd != dest {
            return;
        }
        let Some(e) = Entry::from_path(&path) else { return };
        if e.hidden && !self.show_hidden {
            return;
        }
        self.flash.insert(path.clone(), Instant::now());
        if shown_in_panel {
            let sort = self.sort;
            let p = self.panel.as_mut().expect("shown");
            p.entries.retain(|x| x.path != path);
            p.entries.push(e);
            listing::sort_entries(&mut p.entries, sort, &|_: &Entry| None);
        }
        if self.cwd == dest {
            // the list keeps its own state (view, filter, sizes): a reload soon, once
            self.reload_due.get_or_insert(Instant::now());
        }
    }

    pub fn refresh_panel(&mut self) {
        let show_hidden = self.show_hidden;
        let sort = self.sort;
        // its folder gone (a copy stopped and removed, a drive unplugged): up to the
        // nearest one still there, on the row it came from, and said
        if let Some(gone) = self.panel.as_ref().map(|p| p.dir.clone()).filter(|d| !super::listable(d))
            && let Some((up, child)) = nearest_existing(&gone)
        {
            if let Some(p) = self.panel.as_mut() {
                p.dir = up.clone();
                p.focus = child;
                p.offset = 0;
                p.filter.clear();
            }
            self.info(format!("{} is gone: the other list shows {}", crate::ui::tilde(&gone), crate::ui::tilde(&up)));
        }
        let Some(p) = self.panel.as_mut() else { return };
        match listing::read_dir(&p.dir) {
            Ok(mut entries) => {
                entries.retain(|e| show_hidden || !e.hidden);
                listing::sort_entries(&mut entries, sort, &|_: &Entry| None);
                p.entries = entries;
                p.error = None;
            }
            Err(e) => {
                p.entries.clear();
                p.error = Some(e.to_string());
            }
        }
        p.offset = p.offset.min(p.entries.len().saturating_sub(1));
    }


    /// Whether the panel is on screen (it steps aside while reading or searching).
    pub fn panel_shown(&self) -> bool {
        self.panel.is_some() && !self.reading && self.search().is_none()
    }

    /// The panel's name: its bookmark's or drive's when it shows one's folder, else the
    /// folder's.
    pub fn panel_name(&self) -> String {
        let Some(p) = &self.panel else { return String::new() };
        if let Some(i) = self.bookmarks.index_of(&p.dir) {
            return self.bookmarks.list[i].name();
        }
        if let Some(d) = self.drives.iter().find(|d| d.root == p.dir) {
            return d.label.clone();
        }
        p.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.dir.display().to_string())
    }

    /// W: bookmark the focused folder (on a file: this folder), at the end, without a number.
    pub(super) fn bookmark_here(&mut self) {
        let dir = self.focused().filter(|e| e.is_dir && e.name != "..").map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        if let Some(i) = self.bookmarks.index_of(&dir) {
            let b = &self.bookmarks.list[i];
            let n = b.key.map(|k| format!(" {k}")).unwrap_or_default();
            return self.info(format!("{} is bookmark{n} already", b.name()));
        }
        let i = self.bookmarks.add(&dir);
        let k = self.jump_key;
        self.info(format!("Bookmarked {} ({k} lists it; there, ⇧1-9 gives it a number)", self.bookmarks.list[i].name()));
    }
}

/// The nearest folder above `gone` that is still there, and the name of the one below it
/// on the way (to put the cursor on, if it's there after all).
pub(super) fn nearest_existing(gone: &Path) -> Option<(PathBuf, Option<String>)> {
    let mut child = gone.file_name().map(|n| n.to_string_lossy().into_owned());
    for a in gone.ancestors().skip(1) {
        if a.is_dir() {
            return Some((a.to_path_buf(), child));
        }
        child = a.file_name().map(|n| n.to_string_lossy().into_owned());
    }
    None
}

