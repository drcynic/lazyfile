//! Folder contents (listing, reloading, watching) and moving between folders.
use super::*;

impl App {
    // ----- folder contents -----

    /// Drives that get an index (config `index`): plugged in, their index is used; gone,
    /// it is saved.
    pub(super) fn attach_indexes(&mut self) {
        let Some(dir) = self.index_dir.clone() else { return };
        let now: Vec<(PathBuf, String)> = self
            .drives
            .iter()
            .filter_map(|d| Some((d, crate::drives::fs_uuid(&d.dev)?)))
            // in the config, or indexed before (:index_drive): its index file is there
            .filter(|(d, uuid)| crate::index::wanted(&self.cfg.index, &d.root, &d.label) || dir.join(format!("{uuid}.gz")).exists() || self.indexed.contains(&d.root))
            .map(|(d, uuid)| (d.root.clone(), uuid))
            .collect();
        for gone in self.indexed.iter().filter(|r| !now.iter().any(|(n, _)| n == *r)) {
            self.sizes.detach_index(gone);
        }
        for (root, uuid) in &now {
            if !self.indexed.contains(root) {
                self.sizes.attach_index(root.clone(), dir.join(format!("{uuid}.gz")));
            }
        }
        self.indexed = now.into_iter().map(|(r, _)| r).collect();
    }

    /// Show `dir`, with the cursor on `focus` (a name) if given.
    pub fn load_dir(&mut self, dir: &Path, focus: Option<&str>) {
        // a link Windows won't list (C:\Programme, C:\Dokumente und Einstellungen: the
        // compatibility links to C:\Program Files, C:\Users): where it leads, instead of
        // "Access is denied" (before anything else, so history and back never hold it)
        let followed = denied_link_target(dir).map(|t| (dir.to_path_buf(), t));
        let dir = followed.as_ref().map_or(dir, |(_, t)| t.as_path());
        if let Some(e) = self.focused() {
            let name = e.name.clone();
            // (a cursor per folder visited: a long session's worth, then started over)
            if self.remembered.len() > 20_000 {
                self.remembered.clear();
            }
            self.remembered.insert(self.cwd.clone(), name);
        }
        let changed = dir != self.cwd;
        if changed {
            self.reading = false;
            // history: where we were (not on the first listing, nor when stepping in
            // it); passing through on the way (←→ steps, quick) is left out
            let dwelt = self.jumping || self.arrived.elapsed() >= DWELL;
            self.arrived = Instant::now();
            if (self.listed.is_some() || self.loading.is_some()) && !self.stepping && dwelt {
                self.back.retain(|p| p != &self.cwd);
                self.back.push(self.cwd.clone());
                if self.back.len() > HISTORY {
                    self.back.remove(0);
                }
                self.forward.clear();
            }
        }
        // into a folder (from the right) or out of it (from the left): the transition
        // (it starts when the listing is there: a slow one would leave nothing to slide)
        if changed && self.cfg.transitions && !self.list_shot.is_empty() && matches!(self.mode, Mode::Normal) {
            self.turn_from = Some((!self.cwd.starts_with(dir), self.cwd.clone(), std::mem::take(&mut self.list_shot)));
        }
        // a collection opened from a folder: ← goes back there (not to where it is kept)
        if changed && self.collection.is_none() && !dir.is_dir() && crate::collection::is_collection(dir) {
            self.collection_from = Some(self.cwd.clone());
        }
        self.cwd = dir.to_path_buf();
        self.archive = if dir.is_dir() { None } else { crate::archive::split(dir).map(|(a, _)| a) };
        self.collection = (self.archive.is_none() && !dir.is_dir() && crate::collection::is_collection(dir)).then(|| dir.to_path_buf());
        if changed {
            self.follow = true;
            self.filter.clear();
            self.filtering = false;
            self.offset = 0;
            self.cursor = 0;
            self.anchor = None;
        }
        let from_top = std::mem::take(&mut self.from_top);
        let focus = focus.map(|s| s.to_string()).or_else(|| if from_top { None } else { self.remembered.get(dir).cloned() });
        if self.archive.is_some() || self.collection.is_some() {
            // nothing to watch inside an archive (a collection is reloaded after each change)
            self.watcher = None;
        } else if changed || self.watcher.is_none() {
            self.watch_dir();
        }
        // read in a worker; a quick answer is used at once, a slow one arrives later
        let (rtx, rrx) = std::sync::mpsc::channel();
        let (tx, folder) = (self.tx.clone(), dir.to_path_buf());
        std::thread::spawn(move || {
            let r = listing::read_dir(&folder);
            if rtx.send(r).is_ok() {
                let _ = tx.send(Msg::Listed(folder));
            }
        });
        match rrx.recv_timeout(self.list_wait) {
            Ok(r) => {
                self.loading = None;
                self.listed_now(dir, r, focus.as_deref());
            }
            Err(_) => {
                if changed {
                    // not the old folder's items under the new folder's name
                    self.entries.clear();
                    self.view.clear();
                    self.matches.clear();
                    self.listed = None;
                    self.error = None;
                }
                self.loading = Some(Loading { dir: dir.to_path_buf(), focus, rx: rrx });
            }
        }
        if let Some((link, _)) = &followed {
            self.info(format!("{} is a link Windows doesn't list: this is where it leads", link.file_name().unwrap_or_default().to_string_lossy()));
        }
    }

    /// A slow listing arrived: show it if that folder is still the one wanted.
    pub(super) fn finish_loading(&mut self, dir: &Path) {
        let Some(l) = self.loading.take_if(|l| l.dir == dir) else { return };
        match l.rx.try_recv() {
            Ok(r) if self.cwd == dir => self.listed_now(dir, r, l.focus.as_deref()),
            Ok(_) => {}
            Err(_) => self.loading = Some(l),
        }
    }

    /// Show the listing of `dir` (the shown folder).
    pub(super) fn listed_now(&mut self, dir: &Path, listing: std::io::Result<Vec<Entry>>, focus: Option<&str>) {
        match listing {
            Ok(mut entries) => {
                // empty folders: known ones at once, the check in a worker (it can take
                // most of a second per big folder on exFAT)
                if self.listed.as_deref() == Some(dir) {
                    let was: HashSet<&Path> = self.entries.iter().filter(|e| e.empty).map(|e| e.path.as_path()).collect();
                    for e in &mut entries {
                        e.empty = was.contains(e.path.as_path());
                    }
                }
                // folders known not to be empty aren't asked: the one just left (it was
                // listed) and those the size scanner found files in
                let left = self.listed.clone().filter(|_| !self.entries.is_empty());
                let check: Vec<listing::Entry> = entries
                    .iter()
                    .filter(|e| self.archive.is_none() && e.is_dir && Some(&e.path) != left.as_ref() && self.sizes.files(&e.path).is_none_or(|n| n == 0))
                    .cloned()
                    .collect();
                // (each listing a number: the checks below stop once the list moved on)
                let generation = self.listing_gen.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let current = |g: &Arc<std::sync::atomic::AtomicU64>| {
                    let g = g.clone();
                    move || g.load(std::sync::atomic::Ordering::Relaxed) == generation
                };
                let (tx, folder, wanted) = (self.tx.clone(), dir.to_path_buf(), current(&self.listing_gen));
                std::thread::spawn(move || {
                    let _ = tx.send(Msg::Empty(folder, listing::empty_folders(&check, wanted)));
                });
                // which files open as folders (archives, snapshots): read from their
                // first bytes, in a worker; drawn with a `/`
                if self.archive.is_none() {
                    let maybe: Vec<Entry> = entries.iter().filter(|e| !e.is_dir && might_open(e)).cloned().collect();
                    let (tx, folder, wanted) = (self.tx.clone(), dir.to_path_buf(), current(&self.listing_gen));
                    if !maybe.is_empty() {
                        std::thread::spawn(move || {
                            let found = maybe
                                .iter()
                                .take_while(|_| wanted())
                                .filter_map(|e| if crate::collection::is_collection(&e.path) { Some((e.path.clone(), Some("collection"))) } else { is_archive(e).then(|| (e.path.clone(), opens_as(e))) })
                                .collect();
                            let _ = tx.send(Msg::Enterable(folder, found));
                        });
                    }
                }
                // new or changed entries flash; not on the first look at a folder
                if self.listed.as_deref() == Some(dir) {
                    let old: HashMap<&Path, Option<std::time::SystemTime>> = self.entries.iter().map(|e| (e.path.as_path(), e.modified)).collect();
                    let now = Instant::now();
                    for e in &entries {
                        if old.get(e.path.as_path()).is_none_or(|m| *m != e.modified) {
                            self.flash.insert(e.path.clone(), now);
                        }
                    }
                }
                if self.listed.as_deref() != Some(dir) {
                    self.enterable.clear();
                }
                // the folder index learns what's here (its subfolders, not followed links)
                if self.cfg.folder_index && self.folders_path.is_some() && self.archive.is_none() && self.collection.is_none() {
                    let subs: Vec<(PathBuf, u64)> = entries.iter().filter(|e| e.is_dir && !e.is_symlink).map(|e| (e.path.clone(), e.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs()))).collect();
                    let roots = self.folder_roots();
                    let skip = self.cfg.folder_index_skip.clone();
                    self.folder_index.correct(dir, &subs, &roots, &skip);
                }
                self.entries = entries;
                self.listed = Some(dir.to_path_buf());
                self.view.clear();
                self.error = None;
            }
            Err(e) => {
                self.listed = None;
                self.entries.clear();
                self.view.clear();
                self.error = Some(e.to_string());
            }
        }
        self.rebuild(focus);
        self.ask_git();
        if let Some(p) = self.edit_when_listed.take()
            && self.focused().is_some_and(|e| e.path == p)
        {
            self.start_edit();
        }
        if let Some((deeper, from, old)) = self.turn_from.take() {
            self.turn = Some(Turn { start: Instant::now(), deeper, from, old });
        }
    }

    /// How long a transition takes.
    pub fn turn_len(&self) -> Duration {
        Duration::from_millis(self.cfg.transition_ms.max(1))
    }

    /// The shown folder's git status, in a worker (one at a time: asked while one runs,
    /// it runs again after).
    pub(super) fn ask_git(&mut self) {
        let root = if self.cfg.git && self.archive.is_none() { crate::git::repo_root(&self.cwd) } else { None };
        let Some(root) = root else {
            self.git = None;
            return;
        };
        if self.git.as_ref().is_some_and(|g| g.root != root) {
            self.git = None;
        }
        if self.git_busy {
            self.git_again = true;
            return;
        }
        self.git_busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let s = crate::git::status(&root);
            let _ = tx.send(Msg::Git(root, s));
        });
    }

    pub(super) fn watch_dir(&mut self) {
        if !self.watch {
            return;
        }
        use notify::Watcher;
        let tx = self.tx.clone();
        let dir = self.cwd.clone();
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res
                && !matches!(ev.kind, notify::EventKind::Access(_))
            {
                let _ = tx.send(Msg::FsChanged(dir.clone()));
            }
        });
        self.watcher = match w {
            Ok(mut w) => w.watch(&self.cwd, notify::RecursiveMode::NonRecursive).ok().map(|_| w),
            Err(_) => None,
        };
    }

    /// Re-read the current folder, keeping the focused entry.
    pub fn reload(&mut self) {
        // the folder shown is gone: up to the nearest one still there, said
        if self.archive.is_none()
            && self.collection.is_none()
            && !super::listable(&self.cwd)
            && let Some((up, child)) = super::panels::nearest_existing(&self.cwd)
        {
            let gone = self.cwd.clone();
            self.load_dir(&up, child.as_deref());
            self.info(format!("{} is gone: up to {}", crate::ui::tilde(&gone), crate::ui::tilde(&up)));
            self.refresh_panel();
            return;
        }
        let focus = self.focused().map(|e| e.name.clone());
        let cwd = self.cwd.clone();
        self.load_dir(&cwd, focus.as_deref());
        self.refresh_panel();
    }

    /// Sort, apply hidden-file setting and filter; put the cursor on `focus` if given.
    pub fn rebuild(&mut self, focus: Option<&str>) {
        // what was focused, by the list as last built (the entries may have changed since)
        let focus = focus.map(|s| s.to_string()).or_else(|| self.last_view.get(self.cursor).cloned()).or_else(|| self.focused().map(|e| e.name.clone()));
        let sizes = &self.sizes;
        let in_archive = self.archive.is_some();
        listing::sort_entries(&mut self.entries, self.sort, &|e: &Entry| {
            if !e.is_dir {
                return None;
            }
            // inside an archive: the sizes come from its index
            if in_archive {
                return Some(e.size);
            }
            match sizes.get(&e.path) {
                crate::sizes::Size::Exact(b) | crate::sizes::Size::Estimate(b) => Some(b),
                _ => None,
            }
        });
        self.view = (0..self.entries.len()).filter(|&i| self.show_hidden || !self.entries[i].hidden).collect();
        let dirs: Vec<PathBuf> = self.view.iter().map(|&i| &self.entries[i]).filter(|e| e.is_dir && !e.is_symlink).map(|e| e.path.clone()).collect();
        if self.archive.is_none() {
            self.sizes.want(dirs);
        }
        self.refilter();
        // the focused item gone (trashed, moved away): the next one in the direction you
        // were going takes its place: the cursor keeps its row (the one below moved up into
        // it), or, going up, goes to the row above (the one before, at the end anyway)
        let found = focus.as_ref().and_then(|n| self.view.iter().position(|&i| self.entries[i].name == *n));
        let old_at = focus.as_ref().and_then(|n| self.last_view.iter().position(|o| o == n));
        self.cursor = match (found, old_at) {
            (Some(r), _) => r,
            // gone: the next item that's still there (going up: the one before), so
            // items moved away above it don't push the cursor further down
            (None, Some(k)) => {
                let rows: HashMap<&str, usize> = self.view.iter().enumerate().map(|(r, &i)| (self.entries[i].name.as_str(), r)).collect();
                let after = self.last_view[k + 1..].iter().find_map(|n| rows.get(n.as_str()).copied());
                let before = self.last_view[..k].iter().rev().find_map(|n| rows.get(n.as_str()).copied());
                let pick = if self.going_up { before.or(after) } else { after.or(before) };
                pick.unwrap_or(self.cursor)
            }
            (None, None) if focus.is_some() && self.going_up => self.cursor.saturating_sub(1),
            (None, None) => self.cursor,
        };
        self.clamp_cursor();
        self.last_view = self.view.iter().map(|&i| self.entries[i].name.clone()).collect();
    }

    pub(super) fn refilter(&mut self) {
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

    pub(super) fn clamp_cursor(&mut self) {
        if self.view.is_empty() {
            self.cursor = 0;
        } else if self.cursor >= self.view.len() {
            self.cursor = self.view.len() - 1;
        }
    }

    // ----- navigation -----

    pub fn go_up(&mut self) {
        // out of a collection: back to the folder it was opened from, on the row
        // focused if it is there
        if self.collection.is_some()
            && let Some(from) = self.collection_from.clone().filter(|p| *p != self.cwd && listable(p))
        {
            let here = self.focused().filter(|e| e.path.parent() == Some(from.as_path())).map(|e| e.name.clone());
            return self.load_dir(&from, here.as_deref());
        }
        if let Some(parent) = self.cwd.parent().map(|p| p.to_path_buf()) {
            let name = self.cwd.file_name().map(|n| n.to_string_lossy().into_owned());
            self.load_dir(&parent, name.as_deref());
        }
    }

    /// Right: into the focused folder, or read the focused file in a wide preview
    /// (never opens a file).
    pub fn go_right(&mut self) {
        match self.focused() {
            Some(e) if e.is_dir || is_archive(e) || crate::collection::is_collection(&e.path) => self.open_focused(),
            Some(_) => self.reading = true,
            None => {}
        }
    }

    /// Enter: into a folder or an archive; a file opens with its app (one inside an
    /// archive unpacked to a temporary file first).
    pub fn open_focused(&mut self) {
        let Some(e) = self.focused().cloned() else { return };
        if e.is_dir || is_archive(&e) || crate::collection::is_collection(&e.path) {
            self.load_dir(&e.path, None);
        } else if let Some((archive, inner)) = self.archive.as_ref().and_then(|_| crate::archive::split(&e.path)) {
            match crate::archive::extract_temp(&archive, &inner, OPEN_UNPACK_MAX) {
                Ok(tmp) => self.open_external(&tmp),
                Err(err) => self.fail(format!("Can't open {}: {err}", e.name)),
            }
        } else {
            self.open_external(&e.path);
        }
    }

    /// Show the folder holding `p`, with `p` focused (also when `p` is a folder).
    pub fn go_to_item(&mut self, p: &Path) {
        match p.parent() {
            Some(parent) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
                self.jumping = true;
                self.load_dir(parent, name.as_deref());
                self.jumping = false;
            }
            None => self.go_to(p),
        }
    }

    /// Jump to `dir` (a space, a path, …): the folder left counts as a visit.
    pub fn go_to(&mut self, dir: &Path) {
        let dir = dir.to_path_buf();
        self.jumping = true;
        if listable(&dir) {
            self.load_dir(&dir, None);
        } else if let Some(parent) = dir.parent() {
            let name = dir.file_name().map(|n| n.to_string_lossy().into_owned());
            self.load_dir(parent, name.as_deref());
        }
        self.jumping = false;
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
        // (explorer, not `cmd /C start`: cmd reads & | ^ in a file name as commands)
        let cmd = ("explorer", vec![path.as_os_str().to_owned()]);
        #[cfg(all(unix, not(target_os = "macos")))]
        let cmd = ("xdg-open", vec![path.as_os_str().to_owned()]);
        let res = std::process::Command::new(cmd.0)
            .args(&cmd.1)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        match res {
            Ok(child) => {
                reap(child);
                self.info(format!("Opened {}", path.file_name().unwrap_or_default().to_string_lossy()))
            }
            Err(e) => self.fail(format!("Can't open: {e}")),
        }
    }

    /// Move the cursor by `delta` rows; with a filter, only between matches.
    pub fn move_cursor(&mut self, delta: isize) {
        if self.view.is_empty() {
            return;
        }
        if delta != 0 {
            self.going_up = delta < 0;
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

    pub(super) fn cursor_to_end(&mut self, end: bool) {
        let rows: Vec<usize> = (0..self.view.len()).filter(|&r| self.filter.is_empty() || self.is_match(r)).collect();
        if let Some(&r) = if end { rows.last() } else { rows.first() } {
            self.cursor = r;
        }
    }
}

/// Where a link leads, when Windows denies listing the link itself (as for its
/// compatibility links); None for anything else, and anywhere but on Windows.
fn denied_link_target(dir: &Path) -> Option<PathBuf> {
    if !cfg!(windows) || !std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_type().is_symlink()) {
        return None;
    }
    if !std::fs::read_dir(dir).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
        return None;
    }
    crate::ops::real_path(dir).ok().filter(|t| t != dir && t.is_dir())
}
