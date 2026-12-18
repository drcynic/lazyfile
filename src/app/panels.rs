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
    pub fn selection_elsewhere(&self) -> bool {
        !self.selection.is_empty() && self.selection_dirs().iter().all(|d| *d != self.cwd)
    }

    /// Ctrl+← / Ctrl+→ (`left`): the other list on that side; the active list stays
    /// active. On a folder: that folder is the other list. On a file: with the other list
    /// on that side, move the selection (or the file) there; else open two panels where
    /// they were last (or here), or put the other list on that side.
    pub(super) fn panel_key(&mut self, left: bool) {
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
            // just opened: it slides open (on that side); else the wide list moves across
            if !self.slide.is_some_and(|(t, k)| k == Slide::Open && t.elapsed() < SLIDE) {
                self.slide = Some((Instant::now(), Slide::Across));
            }
        }
    }

    /// Tab with one list: a second beside it, in the focused folder (on a file: this
    /// folder), on the right; this list stays on the left, active.
    pub(super) fn open_two_panels(&mut self) {
        let dir = self.focused().filter(|e| e.is_dir || (self.archive.is_none() && is_archive(e))).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        // (a fresh pair has the active list on the left)
        self.open_panel(&dir);
    }

    /// Open space or drive `slot` (where you were last in it) as the panel.
    pub(super) fn open_panel_slot(&mut self, slot: usize) {
        self.mode = Mode::Normal;
        let dir = self.spaces.get(slot).map(|s| s.target()).or_else(|| self.slot_root(slot));
        match dir {
            Some(d) => self.open_panel(&d),
            None => self.fail(format!("Space {} is empty", slot + 1)),
        }
    }

    pub fn open_panel(&mut self, dir: &Path) {
        if self.hits.width > 0 && self.hits.width < 80 {
            return self.fail("Too narrow for a second panel");
        }
        // a fresh pair: the active list on the left; the layout slides open
        if self.panel.is_none() {
            self.active_left = true;
            self.slide = Some((Instant::now(), Slide::Open));
        }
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
    pub fn free_space(&mut self) -> Option<(u64, u64)> {
        let dir = match &self.archive {
            Some(a) => a.parent().map(Path::to_path_buf).unwrap_or_else(|| self.cwd.clone()),
            None => self.cwd.clone(),
        };
        let due = self.free_asked.as_ref().is_none_or(|(p, t)| *p != dir || t.elapsed() > FREE_EVERY);
        if due {
            self.free_asked = Some((dir.clone(), Instant::now()));
            let slot = self.free_here.clone();
            let d = dir.clone();
            std::thread::spawn(move || {
                let space = crate::drives::space(&d);
                if let Ok(mut s) = slot.lock() {
                    *s = Some((d, space));
                }
            });
        }
        // the last answer, while it's for this folder's drive (a folder beside it shows
        // the same until the new answer comes)
        self.free_here.lock().ok().and_then(|s| s.as_ref().and_then(|(p, sp)| (*p == dir || crate::drives::same_fs(p, &dir)).then_some(*sp)).flatten())
    }

    /// `:compare`: the two panels' folders, the active list's on the left (with the right
    /// one active, the left becomes active first).
    pub fn start_compare(&mut self) {
        if self.panel.is_none() {
            return self.info("Compare only works in the two-panel layout");
        }
        if !self.active_left {
            self.swap_panel();
            self.slide = None;
        }
        let Some(right) = self.panel.as_ref().map(|p| p.dir.clone()) else { return };
        let left = self.cwd.clone();
        if left == right {
            return self.info("Both panels show the same folder");
        }
        self.mode = Mode::Compare(Box::new(CompareView {
            left,
            right,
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
        let skip = self.cfg.search_skip.clone();
        let tx = self.tx.clone();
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
        let (l, r, opts, g, seen, stop) = (c.left.clone(), c.right.clone(), c.opts, c.generation, c.seen.clone(), c.stop.clone());
        std::thread::spawn(move || {
            let found_tx = tx.clone();
            let mut found = move |rows: Vec<crate::compare::Row>| {
                let _ = found_tx.send(Msg::CompareFound(g, rows));
            };
            if let Some(o) = crate::compare::compare(&l, &r, opts, &skip, &seen, &|| stop.load(std::sync::atomic::Ordering::Relaxed), &mut found) {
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
                KeyCode::Left | KeyCode::Esc | KeyCode::Char('h') => c.reading = false,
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
            KeyCode::Esc | KeyCode::Char('q') => {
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
            KeyCode::Char('?') => self.help = true,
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
        self.slide = Some((Instant::now(), Slide::Across));
    }

    pub fn swap_panel(&mut self) {
        let Some(p) = self.panel.take() else { return };
        // (an archive or snapshot shown as a folder is a file: still there)
        if !super::listable(&p.dir) {
            self.fail(format!("{} is gone", crate::ui::tilde(&p.dir)));
            self.panel = Some(p);
            return;
        }
        let focus = self.focused().map(|e| e.name.clone());
        let mine = Panel { filter: std::mem::take(&mut self.filter), back: std::mem::take(&mut self.back), forward: std::mem::take(&mut self.forward), focus, ..Panel::at(&self.cwd) };
        self.back = p.back;
        self.forward = p.forward;
        // not a visit: each list keeps its own history
        self.stepping = true;
        self.load_dir(&p.dir, p.focus.as_deref());
        self.stepping = false;
        if !p.filter.is_empty() {
            self.set_filter(p.filter);
        }
        self.panel = Some(mine);
        self.refresh_panel();
        self.active_left = !self.active_left;
        self.slide = Some((Instant::now(), Slide::Across));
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

    /// The space or drive the panel's folder belongs to.
    pub fn panel_slot(&self) -> Option<usize> {
        let p = self.panel.as_ref()?;
        self.spaces.containing(&p.dir).or_else(|| self.drives.iter().find(|d| p.dir.starts_with(&d.root)).and_then(|d| d.slot))
    }

    /// Whether the panel is on screen (it steps aside while reading or searching).
    pub fn panel_shown(&self) -> bool {
        self.panel.is_some() && !self.reading && self.search().is_none()
    }

    /// The panel's name: its space's or drive's, else the folder's.
    pub fn panel_name(&self) -> String {
        let Some(p) = &self.panel else { return String::new() };
        let slot = self.spaces.slot_of(&p.dir).or_else(|| self.drives.iter().find(|d| d.root == p.dir).and_then(|d| d.slot));
        match slot {
            Some(s) => self.slot_name(s),
            None => p.dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.dir.display().to_string()),
        }
    }

    /// What the picker's cursor goes over: the spaces' numbers, then the drives'.
    pub fn picker_slots(&self) -> Vec<usize> {
        let mut v = self.spaces.used();
        v.extend(self.drives.iter().filter_map(|d| d.slot));
        v
    }

    /// The folder of space or drive `slot`.
    pub(super) fn slot_root(&self, slot: usize) -> Option<PathBuf> {
        self.spaces.get(slot).map(|s| s.root.clone()).or_else(|| self.drives.iter().find(|d| d.slot == Some(slot)).map(|d| d.root.clone()))
    }

    pub(super) fn slot_name(&self, slot: usize) -> String {
        self.spaces.get(slot).map(|s| s.name()).or_else(|| self.drives.iter().find(|d| d.slot == Some(slot)).map(|d| d.label.clone())).unwrap_or_default()
    }

    /// Give each drive a free space number, counting down from 9 (spaces count up from 1,
    /// so the two don't interleave): the one it had before when that is free. New ones are
    /// numbered from the last drive back, so the numbers go up with the list (C: 8, D: 9).
    pub(super) fn number_drives(&mut self) {
        let mut taken: Vec<usize> = self.spaces.used();
        let mut slots: Vec<Option<usize>> = vec![None; self.drives.len()];
        for (i, d) in self.drives.iter().enumerate() {
            if let Some(n) = self.drive_memory.get(&d.root).copied().filter(|n| !taken.contains(n)) {
                taken.push(n);
                slots[i] = Some(n);
            }
        }
        let unnumbered: Vec<usize> = (0..self.drives.len()).rev().filter(|&i| slots[i].is_none()).collect();
        for i in unnumbered {
            let free = |n: &usize| !taken.contains(n);
            // not in a gap the user made, while there is another free number
            let gaps = &self.spaces.gaps;
            let slot = (0..crate::spaces::SLOTS).rev().find(|n| free(n) && !gaps.contains(n)).or_else(|| (0..crate::spaces::SLOTS).rev().find(free));
            if let Some(n) = slot {
                taken.push(n);
                self.drive_memory.insert(self.drives[i].root.clone(), n);
            }
            slots[i] = slot;
        }
        for (d, s) in self.drives.iter_mut().zip(slots) {
            d.slot = s;
        }
    }

    /// Go to space `slot`, where you were last in it; already in it: to its root.
    pub fn activate_space(&mut self, slot: usize) {
        let here = self.spaces.containing(&self.cwd) == Some(slot);
        let drive = self.drives.iter().find(|d| d.slot == Some(slot)).map(|d| d.root.clone());
        match self.spaces.get(slot).map(|s| if here { s.root.clone() } else { s.target() }).or(drive) {
            Some(p) => {
                self.mode = Mode::Normal;
                self.go_to(&p);
            }
            None => self.fail(format!("Space {} is empty", slot + 1)),
        }
    }

    pub(super) fn open_spaces(&mut self) {
        let used = self.picker_slots();
        if used.is_empty() {
            self.info("No spaces yet: W adds this folder; folders you move or copy into join");
            return;
        }
        // on the one after where you are (a space, or a drive)
        let here = self.spaces.containing(&self.cwd).or_else(|| self.drives.iter().find(|d| self.cwd.starts_with(&d.root)).and_then(|d| d.slot));
        let cursor = here.and_then(|a| used.iter().position(|&i| i == a)).map(|p| (p + 1) % used.len()).unwrap_or(0);
        self.mode = Mode::Spaces { cursor, then: None };
    }

    pub(super) fn on_spaces_key(&mut self, k: KeyEvent) {
        // Shift+digit inside the picker: same as outside (go there; with Ctrl or Alt, move)
        if let KeyCode::Char(c) = k.code
            && let Some(n) = self.space_digit(c, k.modifiers.contains(KeyModifiers::SHIFT))
            && (k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) || !c.is_ascii_digit())
        {
            if k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) {
                self.mode = Mode::Normal;
                self.send_to_space(n, None);
            } else {
                self.activate_space(n);
            }
            return;
        }
        // a digit, also with only drives listed
        if let (KeyCode::Char(d @ '1'..='9'), Mode::Spaces { then, .. }) = (k.code, &mut self.mode) {
            let n = d as usize - '1' as usize;
            match then.take() {
                Some('e') => {
                    self.mode = Mode::Normal;
                    self.eject_slot(n);
                }
                Some(op) => {
                    self.mode = Mode::Normal;
                    self.send_to_space(n, Some(op == 'm'));
                }
                None => self.activate_space(n),
            }
            return;
        }
        // the cursor goes over the spaces, then the drives
        let used = self.picker_slots();
        let Mode::Spaces { cursor, then } = &mut self.mode else { return };
        if used.is_empty() {
            match k.code {
                KeyCode::Char('m') | KeyCode::Char('M') => *then = Some('m'),
                KeyCode::Char('c') | KeyCode::Char('C') => *then = Some('c'),
                KeyCode::Char('e') | KeyCode::Char('E') => *then = Some('e'),
                _ => self.mode = Mode::Normal,
            }
            return;
        }
        *cursor = (*cursor).min(used.len() - 1);
        let slot = used[*cursor];
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            // Shift+↑↓ / K J: move the space up or down (its number changes)
            KeyCode::Up | KeyCode::Down | KeyCode::Char('K') | KeyCode::Char('J') if shift || matches!(k.code, KeyCode::Char(_)) => {
                if self.spaces.get(slot).is_none() {
                    return; // a drive: its number isn't the user's to move
                }
                let dir = if matches!(k.code, KeyCode::Up | KeyCode::Char('K')) { -1 } else { 1 };
                if let Some(to) = self.spaces.shift(slot, dir) {
                    let used = self.spaces.used();
                    if let Mode::Spaces { cursor, .. } = &mut self.mode {
                        *cursor = used.iter().position(|&i| i == to).unwrap_or(0);
                    }
                }
            }
            KeyCode::Char('u') | KeyCode::Char('U') => match self.spaces.undo_remove() {
                Some(i) => {
                    let used = self.spaces.used();
                    if let Mode::Spaces { cursor, .. } = &mut self.mode {
                        *cursor = used.iter().position(|&u| u == i).unwrap_or(0);
                    }
                    self.info(format!("Space {} back", i + 1));
                }
                None => self.info("Nothing removed to bring back"),
            },
            KeyCode::Char(d @ '1'..='9') => {
                let n = d as usize - '1' as usize;
                match then.take() {
                    Some(op) => {
                        self.mode = Mode::Normal;
                        self.send_to_space(n, Some(op == 'm'));
                    }
                    None => self.activate_space(n),
                }
            }
            KeyCode::Tab | KeyCode::Down => *cursor = (*cursor + 1) % used.len(),
            KeyCode::BackTab | KeyCode::Up => *cursor = (*cursor + used.len() - 1) % used.len(),
            KeyCode::Enter => self.activate_space(slot),
            // → (or Ctrl+→): this space beside the list, opening the panel or in its place
            KeyCode::Right => self.open_panel_slot(slot),
            KeyCode::Char('m') | KeyCode::Char('M') => *then = Some('m'),
            KeyCode::Char('c') | KeyCode::Char('C') => *then = Some('c'),
            // on a drive: eject it; else wait for the drive's number
            KeyCode::Char('e') | KeyCode::Char('E') if self.spaces.get(slot).is_none() => {
                self.mode = Mode::Normal;
                self.eject_slot(slot);
            }
            KeyCode::Char('e') | KeyCode::Char('E') => *then = Some('e'),
            KeyCode::Char('p') | KeyCode::Char('P') => {
                if let Some(root) = self.spaces.get(slot).map(|s| s.root.clone()) {
                    self.spaces.toggle_pin(&root);
                }
            }
            KeyCode::Char('x') | KeyCode::Char('X') | KeyCode::Delete if self.spaces.get(slot).is_some() => {
                let name = self.spaces.get(slot).map(|s| s.name()).unwrap_or_default();
                self.spaces.remove(slot);
                self.info(format!("Space {} ({name}) removed · u brings it back", slot + 1));
                let left = self.picker_slots().len();
                if left == 0 {
                    self.mode = Mode::Normal;
                } else if let Mode::Spaces { cursor, .. } = &mut self.mode {
                    *cursor = (*cursor).min(left - 1);
                }
            }
            _ => {}
        }
    }

    /// W: make the focused folder (on a file: this folder) a space, or pin / unpin it.
    pub(super) fn toggle_pin(&mut self) {
        let dir = self.focused().filter(|e| e.is_dir).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        let name = dir.file_name().map_or_else(|| crate::ui::tilde(&dir), |n| n.to_string_lossy().into_owned());
        let (go, send) = if self.cfg.vim_keys() { ("", "Shift+") } else { ("Shift+", "Ctrl+Shift+") };
        match self.spaces.toggle_pin(&dir) {
            PinState::Added(i) => self.info(format!("{name} is space {n} ({go}{n}: go there, {send}{n}: send the selection there)", n = i + 1)),
            PinState::Pinned(i) => self.info(format!("Space {} pinned: never replaced", i + 1)),
            PinState::Unpinned(i) => self.info(format!("Space {} unpinned", i + 1)),
            PinState::Full => self.fail("All nine spaces are pinned: unpin one first (Shift+Tab, p)"),
        }
    }
}
