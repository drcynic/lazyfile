//! File operations: copy, move, trash, rename, undo, …; asking first where it matters.
use super::*;

impl App {
    pub(super) fn send(&mut self, req: Request) {
        // archives: copying out works, nothing inside changes yet: said at once
        if let Some(why) = Self::archive_refusal(&req) {
            return self.fail(why);
        }
        // nothing is tried on a read-only drive: said at once, not as a failure later
        if let Some(d) = self.read_only_drive(&req) {
            let hint = if d.fs == "hfsplus" { " (Linux mounts journaled Mac drives read-only)" } else { "" };
            return self.fail(format!("{} is read-only ({}): nothing can be changed there{hint}", d.label, d.fs));
        }
        // to the trash: a search's rows go at once (also one waiting behind a question)
        if let Request::Trash { paths } | Request::Delete { paths } = &req
            && let Some(s) = self.search_mut()
        {
            s.removed(paths);
        }
        // moved out of the collection shown: the rows go with the files (see op_done)
        if let (Request::Move { sources, .. }, Some(c)) = (&req, &self.collection)
            && !sources.is_empty()
            && sources.iter().all(|s| self.entries.iter().any(|e| e.path == *s))
        {
            self.uncollecting.push((c.clone(), req.label(), sources.clone()));
        }
        // copied out of the collection shown: its rows follow the copies (see op_done), so
        // what was copied stays at hand (to rename and sort there)
        if let (Request::Copy { sources, .. }, Some(c)) = (&req, &self.collection)
            && !sources.is_empty()
            && sources.iter().all(|s| self.entries.iter().any(|e| e.path == *s))
        {
            self.recollecting.push((c.clone(), req.label(), sources.clone()));
        }
        // which lane: what is quick doesn't wait behind a long copy, unless it touches
        // what is queued there; whatever touches what the quick lane has follows it
        let touches = req.touches();
        let with_main = self.lane_main.iter().any(|t| ops::overlap(t, &touches));
        let with_quick = self.lane_quick.iter().any(|t| ops::overlap(t, &touches));
        let quick = !with_main && (with_quick || req.quick());
        if quick {
            if self.pending == 0 {
                self.progress = Some(ops::Progress { label: req.label(), ..Default::default() });
            }
            self.pending += 1;
            self.lane_quick.push_back(touches);
            self.busy_changed();
            let _ = self.quick.tx.send(req);
            return;
        }
        self.pending += 1;
        self.progress = Some(ops::Progress { label: req.label(), ..Default::default() });
        self.lane_main.push_back(touches);
        self.busy_changed();
        let _ = self.worker.tx.send(req);
    }

    /// Why a request can't be done because of an archive, if it can't: copying out of
    /// one into a real folder works; nothing inside one changes yet.
    pub(super) fn archive_refusal(req: &Request) -> Option<&'static str> {
        match req {
            Request::Copy { dest, .. } | Request::Move { dest, .. } if crate::archive::split(dest).is_some() => Some("An archive is read-only: nothing can be copied or moved into it yet"),
            Request::Move { sources, .. } if sources.iter().any(|s| ops::in_archive(s)) => Some("Moving out of an archive comes later: copy it out (C) instead"),
            // out of an archive: unpacked
            Request::Copy { .. } => None,
            Request::Unzip { archives, .. } if archives.iter().any(|a| ops::in_archive(a)) => Some("An archive inside an archive: copy it out first (C), then unpack it"),
            _ if req.touches().is_some_and(|ps| ps.iter().any(|p| ops::in_archive(p))) => Some("Inside an archive, nothing can be changed yet: copy it out (C) to work with it"),
            _ => None,
        }
    }

    /// The read-only drive a request would change something on, if any.
    pub(super) fn read_only_drive(&self, req: &Request) -> Option<&crate::drives::Drive> {
        let paths: Vec<&Path> = match req {
            Request::Copy { dest, .. } => vec![dest],
            Request::Move { sources, dest, .. } => sources.iter().map(PathBuf::as_path).chain([dest.as_path()]).collect(),
            Request::Trash { paths } | Request::Delete { paths } | Request::Chmod { paths, .. } => paths.iter().map(PathBuf::as_path).collect(),
            Request::Rename { pairs } => pairs.iter().map(|(a, _)| a.as_path()).collect(),
            Request::Create { path, .. } | Request::Write { path, .. } => vec![path],
            Request::Duplicate { target, .. } => vec![target],
            Request::Group { dir, sources } => sources.iter().map(PathBuf::as_path).chain([dir.as_path()]).collect(),
            Request::Pack { to, .. } => vec![to],
            Request::Zip { folders, .. } => folders.iter().map(PathBuf::as_path).collect(),
            Request::Unzip { archives, .. } => archives.iter().map(PathBuf::as_path).collect(),
            Request::Sync { copies, moves } => copies.iter().map(|c| c.to.as_path()).chain(moves.iter().flat_map(|m| [m.from.as_path(), m.to.as_path()])).collect(),
            Request::Undo(_) | Request::Redo(_) => vec![],
        };
        self.drives.iter().find(|d| d.read_only && paths.iter().any(|p| p.starts_with(&d.root)))
    }

    /// Copy or move into `dest`; asks first when names exist there.
    pub fn transfer(&mut self, dest: PathBuf, moving: bool) {
        // into the target panel: the selection or else the focused item; here: the
        // selection (the focused item is here already)
        let sources: Vec<PathBuf> = if self.panel.is_some() && dest != self.cwd { self.targets() } else { self.selection.iter().cloned().collect() };
        self.transfer_paths(sources, dest, moving);
    }

    pub fn transfer_paths(&mut self, sources: Vec<PathBuf>, dest: PathBuf, moving: bool) {
        // into a collection: the paths are added to it (no file moves)
        if crate::collection::is_collection(&dest) {
            return match crate::collection::add(&dest, &sources) {
                Ok(n) => {
                    for p in &sources {
                        self.selection.remove(p);
                    }
                    if self.collection.as_ref() == Some(&dest) {
                        self.reload();
                    }
                    self.info(format!("Added {n} to the collection {} (the files stay where they are)", crate::collection::name(&dest)));
                }
                Err(e) => self.fail(format!("Can't change the collection: {e}")),
            };
        }
        if sources.is_empty() {
            self.fail(format!("Select something first (space), then {} it here", if moving { "move" } else { "copy" }));
            return;
        }
        if moving && sources.iter().all(|s| s.parent() == Some(dest.as_path())) {
            self.info("Already here");
            return;
        }
        if let Some(s) = sources.iter().find(|s| dest.starts_with(s)) {
            self.fail(format!("Can't put {} into itself", s.file_name().unwrap_or_default().to_string_lossy()));
            return;
        }
        // one inside another: it would go twice (or be gone halfway); which is meant is yours
        if let Some((inner, outer)) = App::nested(&sources) {
            return self.fail(nested_note(inner, outer));
        }
        // from several folders: keep them, or all into one? asked (never guessed)
        if let Some(from) = ops::keep_from(&sources) {
            self.mode = Mode::KeepFolders { sources, dest, moving, from };
            return;
        }
        self.send_transfer(sources, dest, moving, None);
    }

    /// Copy or move, the clashes asked about first; `under`: the items keep their
    /// folders from there on.
    pub(super) fn send_transfer(&mut self, sources: Vec<PathBuf>, dest: PathBuf, moving: bool, under: Option<PathBuf>) {
        let clashes = ops::clashes(&sources, &dest, under.as_deref());
        let request = if moving {
            Request::Move { sources, dest, conflict: Conflict::Skip, names: ops::Names::Refuse, under }
        } else {
            Request::Copy { sources, dest, conflict: Conflict::Skip, names: ops::Names::Refuse, under }
        };
        if clashes.is_empty() {
            self.start_transfer(request);
        } else {
            self.mode = Mode::Conflict { request, clashes };
        }
    }

    pub(super) fn start_transfer(&mut self, request: Request) {
        self.selection.clear();
        self.send(request);
    }

    pub(super) fn resolve_conflict(&mut self, choice: Conflict) {
        let Mode::Conflict { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        let request = match request {
            Request::Copy { sources, dest, names, under, .. } => Request::Copy { sources, dest, conflict: choice, names, under },
            Request::Move { sources, dest, names, under, .. } => Request::Move { sources, dest, conflict: choice, names, under },
            r => r,
        };
        self.start_transfer(request);
    }

    /// Names the target can't hold, the choice made: sent again, those items left out or
    /// copied with `_` (a copy only); and collected, if asked.
    pub(super) fn resolve_names(&mut self, rule: ops::Names) {
        if matches!(&self.mode, Mode::Names { request: Request::Move { .. }, .. }) {
            return self.info("A move can't leave out or rename: copy instead (C), the originals stay");
        }
        let Mode::Names { request, bad, collect } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        if collect {
            self.add_to_collection(&bad, false);
        }
        if let Request::Copy { sources, dest, conflict, under, .. } = request {
            self.send(Request::Copy { sources, dest, conflict, names: rule, under });
        }
    }

    pub(super) fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            match arboard::Clipboard::new() {
                Ok(c) => self.clipboard = Some(c),
                Err(e) => {
                    self.fail(format!("No clipboard: {e}"));
                    return None;
                }
            }
        }
        self.clipboard.as_mut()
    }

    /// Shift+P: the paths of the selection (or the focused item) as text.
    pub fn copy_paths(&mut self) {
        let paths = self.targets();
        self.copy_paths_of(paths);
    }

    pub(super) fn copy_paths_of(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let text = paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join("\n");
        let n = paths.len();
        if cfg!(test) {
            self.info(format!("Copied {n} path(s)"));
            return;
        }
        if let Some(c) = self.clipboard() {
            match c.set_text(text) {
                Ok(()) => self.info(if n == 1 { "Copied the path".to_string() } else { format!("Copied {n} paths") }),
                Err(e) => self.fail(format!("Clipboard: {e}")),
            }
        }
    }

    /// Ctrl+C: the files themselves, to paste into another app or file manager.
    pub fn copy_files(&mut self) {
        let paths = self.targets();
        self.copy_files_of(paths);
    }

    pub(super) fn copy_files_of(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let n = paths.len();
        if cfg!(test) {
            return self.info(format!("{n} file{} on the clipboard", if n == 1 { "" } else { "s" }));
        }
        if let Some(c) = self.clipboard() {
            match c.set().file_list(&paths) {
                Ok(()) => self.info(format!("{n} file{} on the clipboard: paste into any app", if n == 1 { "" } else { "s" })),
                Err(e) => self.fail(format!("Clipboard: {e}")),
            }
        }
    }

    /// Ctrl+V: files from the clipboard (or pasted paths) are copied here.
    pub fn paste_files(&mut self) {
        if cfg!(test) {
            return;
        }
        let Some(c) = self.clipboard() else { return };
        let files = c.get().file_list().ok().filter(|f| !f.is_empty()).or_else(|| {
            let text = c.get_text().ok()?;
            let v: Vec<PathBuf> = text.lines().map(|l| PathBuf::from(l.trim().trim_start_matches("file://"))).filter(|p| p.is_absolute() && ops::exists(p)).collect();
            (!v.is_empty()).then_some(v)
        });
        match files {
            Some(f) => {
                let dest = self.cwd.clone();
                self.transfer_paths(f, dest, false);
            }
            None => self.info("No files on the clipboard"),
        }
    }

    /// Ctrl+G: a small window to drag the files into other apps (ripdrag or dragon-drop;
    /// on Windows one made with PowerShell, which every Windows has).
    pub fn drag(&mut self) {
        let paths = self.targets();
        self.drag_paths(paths);
    }

    pub(super) fn drag_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if cfg!(test) {
            let names: Vec<String> = paths.iter().map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned()).collect();
            return self.info(format!("Drag: {}", names.join(", ")));
        }
        #[cfg(windows)]
        {
            use base64::Engine;
            use std::os::windows::process::CommandExt;
            // the script as UTF-16LE base64 (no quoting to get wrong); the paths beside it
            // in the environment, so names with quotes or spaces need no escaping either
            let script: Vec<u8> = include_str!("drag.ps1").encode_utf16().flat_map(u16::to_le_bytes).collect();
            let list = paths.iter().map(|p| std::path::absolute(p).unwrap_or_else(|_| p.clone()).display().to_string()).collect::<Vec<_>>().join("\n");
            const CREATE_NO_WINDOW: u32 = 0x0800_0000; // no console of its own, and not ours
            let spawned = std::process::Command::new("powershell")
                .args(["-NoProfile", "-NonInteractive", "-STA", "-ExecutionPolicy", "Bypass", "-EncodedCommand"])
                .arg(base64::engine::general_purpose::STANDARD.encode(script))
                .env("LAZYFILE_DRAG", list)
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
            match spawned {
                Ok(child) => {
                    reap(child);
                    self.info("Drag the files from the small window (Esc closes it)");
                }
                Err(e) => self.fail(format!("No drag window: PowerShell didn't start ({e}). Ctrl+C copies the files instead")),
            }
        }
        #[cfg(not(windows))]
        {
            for (tool, args) in [("ripdrag", vec!["--and-exit"]), ("dragon-drop", vec!["--and-exit", "--all"]), ("dragon", vec!["--and-exit", "--all"])] {
                let spawned = std::process::Command::new(tool)
                    .args(&args)
                    .args(&paths)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
                if let Ok(child) = spawned {
                    reap(child);
                    self.info(format!("Drag the files from the {tool} window"));
                    return;
                }
            }
            self.fail("Install ripdrag or dragon-drop to drag files into other apps (or use Ctrl+C)");
        }
    }

    pub fn trash_targets(&mut self, permanent: bool) {
        let paths = self.targets();
        self.trash_paths(paths, permanent);
    }

    /// `paths` to the trash (or deleted for good), after a question where one is due.
    pub(super) fn trash_paths(&mut self, paths: Vec<PathBuf>, permanent: bool) {
        if paths.is_empty() {
            return;
        }
        // a trash folder can't go into the trash (into itself)
        if !permanent && let Some(t) = paths.iter().find(|p| is_trash_folder(p)) {
            let name = t.file_name().unwrap_or_default().to_string_lossy().into_owned();
            self.fail(format!("{name} is a trash folder: it can't go to the trash. Shift+Del deletes it for good"));
            return;
        }
        let elsewhere = paths.iter().filter(|p| p.parent() != Some(self.cwd.as_path())).count();
        let what = if paths.len() == 1 {
            paths[0].file_name().unwrap_or_default().to_string_lossy().into_owned()
        } else if elsewhere > 0 {
            format!("{} items ({elsewhere} in other folders)", paths.len())
        } else {
            format!("{} items", paths.len())
        };
        if permanent {
            self.mode = Mode::Confirm { question: format!("Delete {what} for good? This can't be undone."), request: Request::Delete { paths }, dont_ask: false };
            return;
        }
        // a folder (not a link to one) takes all inside it: asks first, unless told not to
        // (one without a single file below, hidden ones counted, takes nothing: no question)
        let folders = paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) && has_files_below(p)).count();
        // one inside another: asked always, saying the whole folder goes
        if let Some((inner, outer)) = App::nested(&paths) {
            let name = |q: &Path| q.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let question = format!("Move {what} to the trash? {} is inside {}: all of {} goes", name(inner), name(outer), name(outer));
            self.mode = Mode::Confirm { question, request: Request::Trash { paths }, dont_ask: false };
            return;
        }
        if !self.cfg.ask_trash(paths.len(), elsewhere > 0, folders > 0) {
            self.send(Request::Trash { paths });
            return;
        }
        let what = if paths.len() == 1 && folders == 1 { format!("the folder {what}") } else { what };
        // "don't ask again" only where folders are what made it ask
        let dont_ask = folders > 0 && !self.cfg.ask_trash(paths.len(), elsewhere > 0, false);
        self.mode = Mode::Confirm { question: format!("Move {what} to the trash?"), request: Request::Trash { paths }, dont_ask };
    }

    /// "Don't ask again" for folders going to the trash: from now on, and in the config
    /// (one line, so it can be turned back there).
    pub(super) fn dont_ask_for_folders(&mut self) {
        self.cfg.confirm_trash = "multiple".into();
        let Some(p) = self.config_path.clone() else { return };
        match crate::config::set_line(&p, "confirm_trash", "\"multiple\"") {
            Ok(()) => self.info(format!("Won't ask for folders again (confirm_trash = \"multiple\" in {}; \"folders\" asks again)", crate::ui::tilde(&p))),
            Err(e) => self.fail(format!("Won't ask again until lazyfile quits: {} can't be written ({e})", crate::ui::tilde(&p))),
        }
    }

    /// Quit; while operations run a popup asks first: wait for them, stop them, or stay.
    pub fn request_quit(&mut self) {
        if self.pending == 0 {
            self.quit = true;
        } else if self.quit_when_idle && self.quit_cancels {
            // asked again while stopping: go now
            self.quit = true;
        } else {
            self.mode = Mode::QuitBusy;
        }
    }

    /// The answer in the quit popup.
    pub(super) fn on_quit_busy_key(&mut self, k: KeyEvent) {
        self.mode = Mode::Normal;
        match k.code {
            KeyCode::Char('w') | KeyCode::Enter => {
                self.quit_when_idle = true;
                self.quit_cancels = false;
                self.info("Quitting when everything is done (q: ask again)");
            }
            KeyCode::Char('s') | KeyCode::Char('q') => {
                self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.quit_when_idle = true;
                self.quit_cancels = true;
                self.info("Stopping, then quitting (q again: quit now)");
            }
            _ => {
                self.quit_when_idle = false;
                self.info("Still running");
            }
        }
    }

    pub fn undo_last(&mut self) {
        match self.undo.pop() {
            Some(b) => {
                let label = b.label.clone();
                self.send(Request::Undo(b));
                self.info(format!("Undoing: {label}"));
            }
            None => self.info("Nothing to undo"),
        }
    }

    pub fn redo_last(&mut self) {
        match self.redo.pop() {
            Some(b) => self.send(Request::Redo(b)),
            None => self.info("Nothing to redo"),
        }
    }

    pub(super) fn op_done(&mut self, mut batch: Batch, error: Option<String>, kind: DoneKind) {
        self.pending = self.pending.saturating_sub(1);
        // two panels: what changed made known to the duplicate index again
        self.across_asked = None;
        // a search: rows trashed and brought back (undone) show again
        if let Some(s) = self.search_mut() {
            s.unremoved();
        }
        // a sync (or an undo) done or stopped: compared again, so the list shows what's left
        if let Mode::Compare(c) = &mut self.mode
            && c.syncing
        {
            c.syncing = false;
            self.run_compare();
        }
        // a new folder: likely where things go next
        if kind != DoneKind::Undo {
            for s in &batch.steps {
                if let ops::Step::Created { path, dir: true } = s {
                    self.made.retain(|p| p != path);
                    self.made.push(path.clone());
                }
            }
        }
        // moved out of the collection shown (M there): the rows leave with the files; the
        // batch remembers it, so undo brings them back and redo takes them out again
        let moved_from: Vec<PathBuf> = batch.steps.iter().filter_map(|s| if let ops::Step::Moved { from, .. } = s { Some(from.clone()) } else { None }).collect();
        if kind == DoneKind::Do
            && let Some(i) = self.uncollecting.iter().position(|(_, label, sources)| *label == batch.label && (moved_from.is_empty() || moved_from.iter().any(|f| sources.contains(f))))
        {
            let (c, _, _) = self.uncollecting.remove(i);
            if !moved_from.is_empty() {
                batch.collection = Some(c);
            }
        }
        // (an undone copy says Uncopied, from and to as they were)
        let copied: Vec<(PathBuf, PathBuf)> = batch
            .steps
            .iter()
            .filter_map(|s| match s {
                ops::Step::Copied { from, to, .. } | ops::Step::Uncopied { from, to } => Some((from.clone(), to.clone())),
                _ => None,
            })
            .collect();
        if kind == DoneKind::Do
            && !copied.is_empty()
            && let Some(i) = self.recollecting.iter().position(|(_, label, sources)| *label == batch.label && copied.iter().any(|(f, _)| sources.contains(f)))
        {
            let (c, _, _) = self.recollecting.remove(i);
            batch.collection = Some(c);
        }
        // copied from a collection: its rows are the copies now (undone: the originals again)
        if !copied.is_empty()
            && let Some(c) = batch.collection.clone()
        {
            for (from, to) in &copied {
                let _ = if kind == DoneKind::Undo { crate::collection::moved(&c, to, from) } else { crate::collection::moved(&c, from, to) };
            }
            if self.collection.as_ref() == Some(&c) {
                self.reload();
            }
        }
        // collections keep their files: rows follow what moved (every collection, the
        // ones shown in either list too); a list showing one is read again (nothing watches it)
        if !moved_from.is_empty() {
            let panel_c = self.panel.as_ref().map(|p| p.dir.clone()).filter(|d| crate::collection::is_collection(d));
            let mut all: Vec<PathBuf> = self.collections_dir.as_deref().map(crate::collection::list).unwrap_or_default();
            all.extend(self.collection.iter().chain(panel_c.iter()).filter(|c| !all.contains(c)).cloned().collect::<Vec<_>>());
            let source = batch.collection.clone();
            for c in all.iter().filter(|c| Some(*c) != source.as_ref()) {
                for s in &batch.steps {
                    if let ops::Step::Moved { from, to } = s {
                        let _ = crate::collection::moved(c, from, to);
                    }
                }
            }
            if let Some(c) = &source {
                let pairs = batch.steps.iter().filter_map(|s| if let ops::Step::Moved { from, to } = s { Some((from.clone(), to.clone())) } else { None });
                let _ = match kind {
                    // undone: the files are back where they were (the steps run backwards)
                    DoneKind::Undo => crate::collection::add(c, &pairs.rev().map(|(_, to)| to).collect::<Vec<_>>()),
                    _ => crate::collection::remove(c, &pairs.map(|(from, _)| from).collect::<Vec<_>>()),
                };
            }
            if self.collection.is_some() {
                self.reload();
            }
            if panel_c.is_some() {
                self.refresh_panel();
            }
        }
        // the collection shown was dropped (its file trashed): back where it was opened
        if self.collection.as_ref().is_some_and(|c| !c.exists()) {
            self.go_up();
        }
        if self.panel.as_ref().is_some_and(|p| p.dir.extension().is_some_and(|x| x == crate::collection::EXT)) {
            self.refresh_panel();
        }
        // the duplicate index follows what moved, was copied, went to the trash
        if let Some(d) = &self.dupes {
            for s in &batch.steps {
                let job = match s {
                    ops::Step::Moved { from, to } => crate::dupes::Job::Moved(from.clone(), to.clone()),
                    ops::Step::Copied { to, .. } if to.is_file() => crate::dupes::Job::Seen(vec![to.clone()]),
                    ops::Step::Trashed { path } | ops::Step::Deleted { path, .. } | ops::Step::Uncopied { to: path, .. } => crate::dupes::Job::Gone(path.clone()),
                    _ => continue,
                };
                let _ = d.send(job);
            }
            // the preview's copies asked again (one may have just gone or come)
            self.copies = None;
        }
        if self.quit_when_idle {
            // stopping: keep cancelling what was queued behind it
            if self.pending > 0 {
                if self.quit_cancels {
                    self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            } else {
                self.quit = true;
            }
        }
        if self.pending == 0 {
            self.progress = None;
            self.progress_clock = None;
            if let Some(root) = self.eject_after.take() {
                self.start_eject(&root);
            }
        }
        let n = batch.steps.len();
        if batch.undoable() {
            match kind {
                DoneKind::Do => {
                    self.undo.push(batch.clone());
                    self.redo.clear();
                    // the way back lights up for a moment
                    self.light(Lit::Undo);
                }
                DoneKind::Undo => self.redo.push(batch.clone()),
                DoneKind::Redo => self.undo.push(batch.clone()),
            }
            ops::save_undo(self.undo_path.as_deref(), &self.undo);
        }
        // a quick edit saved (or not)
        if let Mode::Edit(ed) = &mut self.mode {
            let saved = batch.steps.iter().find_map(|s| match s {
                ops::Step::Rewrote { path, stamp, .. } if *path == ed.path && kind == DoneKind::Do => Some(*stamp),
                _ => None,
            });
            if let Some(stamp) = saved {
                ed.saved(stamp);
                if ed.leave_after_save {
                    self.leave_edit();
                }
            } else if ed.saving {
                ed.saving = false;
                ed.leave_after_save = false;
            }
        }
        for s in &batch.steps {
            if let ops::Step::Moved { from, to } = s {
                self.bookmarks.moved(from, to);
            }
            match s {
                ops::Step::Moved { from, to } | ops::Step::Copied { from, to, .. } | ops::Step::Uncopied { from, to } | ops::Step::Packed { from, to, .. } => {
                    self.sizes.invalidate(from);
                    self.sizes.invalidate(to);
                }
                ops::Step::Trashed { path } | ops::Step::Restored { path } | ops::Step::Created { path, .. } | ops::Step::Removed { path, .. } | ops::Step::Deleted { path } | ops::Step::Rewrote { path, .. } | ops::Step::Archived { to: path, .. } => {
                    self.sizes.invalidate(path)
                }
                // (sizes stay; a folder you can't enter any more counts again)
                ops::Step::Chmoded { path, .. } => self.sizes.invalidate(path),
            }
        }
        let now = Instant::now();
        let results: Vec<PathBuf> = batch.steps.iter().filter_map(|s| s.result().map(|p| p.to_path_buf())).collect();
        for p in &results {
            self.flash.insert(p.clone(), now);
        }
        // items that are gone leave the selection (those inside an archive stay)
        self.selection.retain(|p| ops::exists(p) || crate::archive::split(p).is_some());
        let focus = self.focus_after.take().or_else(|| results.iter().find(|p| p.parent() == Some(self.cwd.as_path())).cloned());
        let name = focus.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned());
        let cwd = self.cwd.clone();
        self.load_dir(&cwd, name.as_deref());
        self.refresh_panel();
        let verb = match kind {
            DoneKind::Do => "",
            DoneKind::Undo => "Undone: ",
            DoneKind::Redo => "Redone: ",
        };
        // how to take it back (nothing to say for a permanent delete)
        let undoable = n > 0 && !batch.steps.iter().any(|s| matches!(s, ops::Step::Deleted { .. }));
        let hint = match (kind, undoable) {
            (_, false) => "",
            (DoneKind::Undo, true) => " · Y to redo",
            (_, true) => " · U to undo",
        };
        match error {
            Some(e) if n > 0 => self.fail(format!("{verb}{}: stopped after {n} steps: {e}{hint}", batch.label)),
            Some(e) => self.fail(format!("{verb}{}: {e}", batch.label)),
            None => {
                let note = batch.note.as_ref().map(|n| format!(" ({n})")).unwrap_or_default();
                self.info(format!("{verb}{}{note}{hint}", batch.label))
            }
        }
    }

    /// R: one item inline, several in the multi-rename dialog.
    pub(super) fn rename(&mut self) {
        if self.selection.len() > 1 {
            let items = self.ordered_selection();
            self.mode = Mode::MultiRename(Box::new(self.rename_dialog(items)));
        } else {
            self.start_input(InputKind::Rename);
        }
    }

    /// Rename these: one inline, several in the dialog.
    pub(super) fn rename_paths(&mut self, items: Vec<PathBuf>) {
        match items.as_slice() {
            [] => {}
            [one] => {
                let name = one.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.mode = Mode::Input { kind: InputKind::Rename, input: TextInput::for_rename(&name), target: Some(one.clone()) };
            }
            _ => self.mode = Mode::MultiRename(Box::new(self.rename_dialog(items))),
        }
    }

    /// The rename dialog, with the setups to recall: those used (newest first), then
    /// the built-in ones not among them.
    fn rename_dialog(&self, items: Vec<PathBuf>) -> crate::rename::Dialog {
        let mut d = crate::rename::Dialog::new(items);
        d.recall = self.rename_history.iter().rev().cloned().collect();
        for b in crate::rename::built_ins() {
            if !d.recall.contains(&b) {
                d.recall.push(b);
            }
        }
        d
    }

    /// Back to the search set aside for renaming.
    pub(super) fn unpark_search(&mut self) {
        if let Some(s) = self.parked_search.take() {
            self.reading = false;
            self.mode = Mode::Search(s);
        }
    }

    /// The search, also while set aside (to change it).
    pub fn search_mut(&mut self) -> Option<&mut crate::search::Search> {
        match (&mut self.mode, &mut self.parked_search, &mut self.mode_parked) {
            (Mode::Search(s), _, _) => Some(s),
            (_, Some(s), _) => Some(s),
            (_, _, Some((m, _))) => match &mut **m {
                Mode::Search(s) => Some(s),
                _ => None,
            },
            _ => None,
        }
    }

    /// A question asked from the search answered (or none asked): back to the search.
    pub(super) fn back_from_question(&mut self) {
        if matches!(self.mode, Mode::Normal)
            && matches!(&self.mode_parked, Some((m, _)) if matches!(**m, Mode::Search(_)))
            && let Some((m, shown)) = self.mode_parked.take()
        {
            self.mode = *m;
            self.cmd_shown = shown;
        }
    }

    /// The search, also while set aside.
    pub fn search(&self) -> Option<&crate::search::Search> {
        match (&self.mode, &self.parked_search, &self.mode_parked) {
            (Mode::Search(s), _, _) => Some(s),
            (_, Some(s), _) => Some(s),
            // (behind the command line opened from it)
            (_, _, Some((m, _))) => match &**m {
                Mode::Search(s) => Some(s),
                _ => None,
            },
            _ => None,
        }
    }

    /// The selection in list order (this folder), then others by path.
    pub fn ordered_selection(&self) -> Vec<PathBuf> {
        let pos = |p: &PathBuf| self.view.iter().position(|&i| self.entries[i].path == *p);
        let mut v: Vec<PathBuf> = self.selection.iter().cloned().collect();
        v.sort_by(|a, b| match (pos(a), pos(b)) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.parent().cmp(&b.parent()).then_with(|| listing::natural_cmp(&a.to_string_lossy(), &b.to_string_lossy())),
        });
        v
    }

    pub(super) fn apply_rename(&mut self, pairs: Vec<(PathBuf, PathBuf)>) {
        let pairs: Vec<(PathBuf, PathBuf)> = pairs.into_iter().filter(|(a, b)| a != b).collect();
        if pairs.is_empty() {
            self.info("No names changed");
            return;
        }
        // a search shows the new names at once
        if let Some(s) = self.parked_search.as_mut() {
            s.renamed(&pairs);
        }
        for (a, b) in &pairs {
            if self.selection.remove(a) {
                self.selection.insert(b.clone());
            }
        }
        if let Some(f) = self.focused().map(|e| e.path.clone())
            && let Some((_, b)) = pairs.iter().find(|(a, _)| *a == f)
        {
            self.focus_after = Some(b.clone());
        }
        self.send(Request::Rename { pairs });
    }

    /// The names came back from $EDITOR.
    pub fn finish_editor_rename(&mut self, items: Vec<PathBuf>, text: &str) {
        match crate::rename::from_editor(&items, text) {
            Ok(pairs) => self.apply_rename(pairs),
            Err(e) => self.fail(e),
        }
    }

    pub(super) fn on_multi_rename_key(&mut self, k: KeyEvent) {
        let Mode::MultiRename(d) = &mut self.mode else { return };
        // the list of names: a cursor, Space leaves the row out (or takes it back in);
        // with a modifier, keys do what they do in every field
        if d.field == crate::rename::LIST && k.modifiers.is_empty() {
            let rows = (self.hits.rename_preview.height as usize).max(1);
            match k.code {
                // (↑ on the first row: back to the fields)
                KeyCode::Up if d.row == 0 => d.next_field(true),
                KeyCode::Up => d.move_row(-1, rows),
                KeyCode::Down => d.move_row(1, rows),
                KeyCode::PageUp => d.move_row(-(rows as isize), rows),
                KeyCode::PageDown => d.move_row(rows as isize, rows),
                KeyCode::Home => d.move_row(isize::MIN / 2, rows),
                KeyCode::End => d.move_row(isize::MAX / 2, rows),
                KeyCode::Char(' ') => {
                    let i = d.row;
                    d.toggle_skip(i);
                    d.move_row(1, rows);
                }
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Esc | KeyCode::Enter => return self.multi_rename_common(k),
                // (nothing to type here)
                _ => {}
            }
            return;
        }
        self.multi_rename_common(k)
    }

    fn multi_rename_common(&mut self, k: KeyEvent) {
        let Mode::MultiRename(d) = &mut self.mode else { return };
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            // with Ctrl or Shift, in any field: the setups used before, and the built-in
            // ones (plain ↑↓ go from field to field)
            KeyCode::Up | KeyCode::Down if !alt && (ctrl || k.modifiers.contains(KeyModifiers::SHIFT)) => d.step_recall(k.code == KeyCode::Up),
            KeyCode::Tab | KeyCode::Down => d.next_field(false),
            KeyCode::BackTab | KeyCode::Up => d.next_field(true),
            KeyCode::PageUp => d.scroll = d.scroll.saturating_sub(10),
            KeyCode::PageDown => d.scroll += 10,
            KeyCode::Char('t') if alt => d.insert_time(),
            KeyCode::Char('p') if alt => d.insert_place(),
            KeyCode::Char('r') if alt => d.regex = !d.regex,
            KeyCode::Char('e') if alt => d.keep_ext = !d.keep_ext,
            KeyCode::Char('a') if alt => d.plain = !d.plain,
            KeyCode::Char('i') if alt => d.ignore_case = !d.ignore_case,
            KeyCode::Char('e') if ctrl => {
                let items = d.items.clone();
                self.mode = Mode::Normal;
                self.rename_in_editor = Some(items);
            }
            KeyCode::Enter => {
                if d.reading_dates() {
                    self.info("Still reading the dates…");
                    return;
                }
                let preview = d.preview();
                if let Some((p, _, Some(problem))) = preview.iter().find(|(_, _, pr)| pr.is_some()) {
                    let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    self.fail(format!("{name}: {problem}"));
                    return;
                }
                let pairs = preview.into_iter().map(|(p, n, _)| (p.clone(), p.with_file_name(n))).collect();
                // remembered for next time (not the do-nothing default)
                let setup = d.setup();
                if setup != crate::rename::Setup::default() {
                    self.rename_history.retain(|s| *s != setup);
                    self.rename_history.push(setup);
                    let over = self.rename_history.len().saturating_sub(crate::rename::SETUPS_KEPT);
                    self.rename_history.drain(..over);
                }
                self.mode = Mode::Normal;
                self.apply_rename(pairs);
            }
            // (the list of names has no text)
            _ if d.field == crate::rename::LIST => {}
            _ => {
                d.input().on_key(k);
                d.want_dates();
            }
        }
    }

    pub(super) fn start_input(&mut self, kind: InputKind) {
        let (input, target) = match kind {
            InputKind::Rename => match self.focused() {
                Some(e) => (TextInput::for_rename(&e.name), Some(e.path.clone())),
                None => return,
            },
            InputKind::GoTo => (TextInput::new(&crate::ui::tilde(&self.cwd)), None),
            // its own name to change, as in rename (the cursor before the extension)
            InputKind::Duplicate => match self.focused() {
                Some(e) if e.name != ".." => (TextInput::for_rename(&e.name), Some(e.path.clone())),
                _ => return,
            },
            // a selection: the folder to group it in, named as the names begin
            InputKind::NewFolder if !self.selection.is_empty() && self.collection.is_none() && self.archive.is_none() => {
                let names: Vec<String> = self.selection.iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                let start = shared_start(&names);
                let n = start.chars().count();
                self.mode = Mode::Input { kind: InputKind::GroupFolder, input: TextInput::with_selected(&start, 0, n), target: None };
                return;
            }
            _ => (TextInput::default(), None),
        };
        self.mode = Mode::Input { kind, input, target };
    }

    /// `trash`: Ctrl+T in the `:zip` prompt (the originals go once the zip is checked).
    pub(super) fn finish_input(&mut self, trash: bool) {
        let Mode::Input { kind, input, target } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        let text = input.text();
        let text = text.trim();
        if kind == InputKind::BookmarkName {
            return self.finish_bookmark_name(target, text);
        }
        if kind == InputKind::JumpFolder {
            return self.finish_jump_folder(target, text);
        }
        if text.is_empty() {
            return;
        }
        match kind {
            InputKind::GroupFolder => {
                let dir = self.cwd.join(text.trim_matches('/'));
                if ops::exists(&dir) && !dir.is_dir() {
                    return self.fail(format!("{} is a file", text.trim_matches('/')));
                }
                let mut sources: Vec<PathBuf> = self.selection.iter().cloned().collect();
                sources.sort();
                if let Some((inner, outer)) = App::nested(&sources) {
                    return self.fail(nested_note(inner, outer));
                }
                if let Some(s) = sources.iter().find(|s| dir.starts_with(s)) {
                    return self.fail(format!("{} can't go into itself", s.file_name().unwrap_or_default().to_string_lossy()));
                }
                // two of one name (from different folders), or one there already: which
                // stays is yours, nothing is skipped quietly
                let mut seen = std::collections::HashSet::new();
                for s in &sources {
                    let name = s.file_name().unwrap_or_default();
                    if !seen.insert(name.to_os_string()) {
                        return self.fail(format!("Two selected items are called {}: rename one first", name.to_string_lossy()));
                    }
                    if s.parent() != Some(dir.as_path()) && ops::exists(&dir.join(name)) {
                        return self.fail(format!("{} has a {} already", text.trim_matches('/'), name.to_string_lossy()));
                    }
                }
                let first = text.split('/').find(|s| !s.is_empty()).unwrap_or(text);
                self.focus_after = Some(self.cwd.join(first));
                self.selection.clear();
                self.send(Request::Group { dir, sources });
            }
            InputKind::NewFolder | InputKind::NewFile => {
                if self.collection.is_some() {
                    return self.fail("A collection holds no files of its own: make it in a folder");
                }
                if text.contains('/') && kind == InputKind::NewFile {
                    self.fail("A file name can't contain /");
                    return;
                }
                // "a/b/c" makes the folders of it that are missing (`a` may be there already),
                // journaled as one step: one undo removes them
                let path = self.cwd.join(text.trim_matches('/'));
                if ops::exists(&path) {
                    return self.fail(format!("{} exists already", text.trim_matches('/')));
                }
                let first = text.split('/').find(|s| !s.is_empty()).unwrap_or(text);
                self.focus_after = Some(self.cwd.join(first));
                self.send(Request::Create { path, dir: kind == InputKind::NewFolder });
            }
            InputKind::Rename => {
                let Some(from) = target else { return };
                if text.contains('/') {
                    self.fail("A name can't contain /");
                    return;
                }
                let to = from.with_file_name(text);
                self.apply_rename(vec![(from, to)]);
            }
            InputKind::Duplicate => {
                let Some(source) = target else { return };
                if text.contains('/') {
                    self.fail("A name can't contain /");
                    return;
                }
                let target = source.with_file_name(text);
                if ops::exists(&target) {
                    self.fail(format!("{text} exists already"));
                    return;
                }
                self.send(Request::Duplicate { source, target });
            }
            InputKind::Zip => {
                let to = match self.zip_path(text) {
                    Ok(to) => to,
                    Err(e) => return self.fail(format!("Can't zip: {e}")),
                };
                let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if to.parent().is_some_and(crate::drives::read_only) {
                    return self.fail(format!("{} is read-only: the zip can't go there", crate::ui::tilde(to.parent().unwrap_or(&to))));
                }
                if ops::exists(&to) {
                    return self.fail(format!("{name} exists already"));
                }
                let sources = self.targets();
                if sources.is_empty() {
                    return;
                }
                self.selection.clear();
                self.send(Request::Pack { sources, to, keep: !trash });
            }
            InputKind::BookmarkName | InputKind::JumpFolder => {}
            InputKind::GoTo => {
                let p = expand_tilde(text);
                let p = if p.is_absolute() { p } else { self.cwd.join(p) };
                if ops::exists(&p) {
                    self.go_to(&p);
                } else {
                    self.fail(format!("{} doesn't exist", p.display()));
                }
            }
        }
    }

    /// Whether `?` opens help in the mode at hand rather than being typed. Typed where it
    /// can mean something: in a search pattern (a glob: any one character), a shell command,
    /// quick edit, renaming several (patterns), a bookmark's name, and in file names and
    /// paths on Linux and macOS (allowed there; Windows refuses `?` in names).
    pub(super) fn question_is_help(&self) -> bool {
        match &self.mode {
            Mode::History(h) => !is_typed_path(&h.filter) || cfg!(windows),
            Mode::Search(s) => s.input.text().is_empty() && s.grep.text().is_empty(),
            Mode::Input { kind: InputKind::BookmarkName, .. } => false,
            Mode::Input { .. } => cfg!(windows),
            Mode::Compare(_) | Mode::Conflict { .. } | Mode::Names { .. } | Mode::KeepFolders { .. } | Mode::KeepOrTrash { .. } => true,
            _ => false,
        }
    }

    pub(super) fn on_mode_key(&mut self, k: KeyEvent) {
        // F1 in a mode: the command panel with its keys first
        if k.code == KeyCode::F(1) && !matches!(self.mode, Mode::Normal | Mode::Command | Mode::Confirm { .. } | Mode::QuitBusy) {
            return self.open_mode_help();
        }
        // `?` too, where it would mean nothing typed
        if k.code == KeyCode::Char('?') && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && self.question_is_help() {
            return self.open_mode_help();
        }
        match &mut self.mode {
            Mode::Normal => {}
            Mode::MultiRename(_) => self.on_multi_rename_key(k),
            Mode::Search(_) => self.on_search_key(k),
            Mode::Edit(_) => self.on_edit_key(k),
            Mode::History(_) => self.on_history_key(k),
            Mode::Command => self.on_command_key(k),
            Mode::Compare(_) => self.on_compare_key(k),
            Mode::Input { input, kind, .. } => match k.code {
                // (a new folder from the jump list: back to it)
                KeyCode::Esc => self.mode = self.jump_parked.take().map_or(Mode::Normal, Mode::History),
                KeyCode::Enter => self.finish_input(false),
                KeyCode::Char('t') if k.modifiers.contains(KeyModifiers::CONTROL) && *kind == InputKind::Zip => self.finish_input(true),
                KeyCode::Tab => {
                    // complete a path (go to)
                    let t = input.text();
                    if let Some(c) = complete_path(&t) {
                        input.set(&c);
                    }
                }
                _ => {
                    input.on_key(k);
                }
            },
            Mode::Confirm { .. } => {
                match k.code {
                    KeyCode::Char('a') if matches!(self.mode, Mode::Confirm { dont_ask: true, .. }) => {
                        if let Mode::Confirm { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) {
                            self.selection.clear();
                            self.send(request);
                        }
                        self.dont_ask_for_folders();
                    }
                    KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                        if let Mode::Confirm { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) {
                            if matches!(request, Request::Trash { .. } | Request::Delete { .. } | Request::Zip { .. } | Request::Unzip { .. }) {
                                self.selection.clear();
                            }
                            self.send(request);
                        }
                    }
                    _ => {
                        self.mode = Mode::Normal;
                        self.info("Cancelled");
                    }
                }
                // (asked from the search: back to it)
                self.back_from_question();
            }
            Mode::QuitBusy => self.on_quit_busy_key(k),
            Mode::KeepOrTrash { .. } => match k.code {
                KeyCode::Enter | KeyCode::Char('k' | 'K' | 't' | 'T') => {
                    let Mode::KeepOrTrash { keep, trash, .. } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                    if matches!(k.code, KeyCode::Char('t' | 'T')) {
                        self.selection.clear();
                        self.send(trash);
                    } else if let Some(keep) = keep {
                        self.selection.clear();
                        self.send(keep);
                    }
                }
                KeyCode::Esc | KeyCode::Char('c' | 'C' | 'q') => {
                    self.mode = Mode::Normal;
                    self.info("Cancelled");
                }
                _ => {}
            },
            Mode::KeepFolders { .. } => match k.code {
                KeyCode::Char('f' | 'F') | KeyCode::Enter | KeyCode::Char('o' | 'O') => {
                    let Mode::KeepFolders { sources, dest, moving, from } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                    let keep = matches!(k.code, KeyCode::Char('f' | 'F'));
                    self.send_transfer(sources, dest, moving, keep.then_some(from));
                }
                KeyCode::Esc | KeyCode::Char('c' | 'C') => {
                    self.mode = Mode::Normal;
                    self.info("Cancelled");
                }
                _ => {}
            },
            Mode::Names { .. } => match k.code {
                KeyCode::Char('s' | 'S') => self.resolve_names(ops::Names::Skip),
                KeyCode::Char('r' | 'R') => self.resolve_names(ops::Names::Replace),
                KeyCode::Char('l' | 'L') => {
                    if let Mode::Names { collect, .. } = &mut self.mode {
                        *collect = !*collect;
                    }
                }
                KeyCode::Esc | KeyCode::Char('c' | 'C') => {
                    let Mode::Names { bad, collect, .. } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                    if collect {
                        self.add_to_collection(&bad, false);
                    } else {
                        self.info("Cancelled: nothing copied");
                    }
                }
                _ => {}
            },
            Mode::Conflict { .. } => match k.code {
                KeyCode::Char('s') | KeyCode::Char('S') => self.resolve_conflict(Conflict::Skip),
                KeyCode::Char('o') | KeyCode::Char('O') => self.resolve_conflict(Conflict::Overwrite),
                // (a copy only: a move has nothing to go on with)
                KeyCode::Char('r') | KeyCode::Char('R') if matches!(&self.mode, Mode::Conflict { request: Request::Copy { .. }, .. }) => self.resolve_conflict(Conflict::Resume),
                KeyCode::Char('k') | KeyCode::Char('K') | KeyCode::Enter => self.resolve_conflict(Conflict::KeepBoth),
                KeyCode::Esc | KeyCode::Char('c') => {
                    self.mode = Mode::Normal;
                    self.info("Cancelled");
                }
                _ => {}
            },
        }
    }
}

impl App {
    /// The queues changed: what they touch, again.
    pub(super) fn busy_changed(&mut self) {
        self.busy_paths = self.lane_main.iter().chain(self.lane_quick.iter()).flatten().flatten().cloned().collect();
    }

    /// Whether an item is in a queued operation, itself or inside a folder that is:
    /// `Some(true)` it's being worked on now, `Some(false)` it waits; None: not (or done
    /// with already).
    pub fn busy(&self, path: &Path) -> Option<bool> {
        if self.busy_paths.is_empty() {
            return None;
        }
        // the queued item it is, or is in (a copy's source, or its target filling up)
        let item = path.ancestors().find(|a| self.busy_paths.contains(*a))?;
        let name = item.file_name()?.to_string_lossy();
        if self.busy_done.contains(name.as_ref()) {
            return None;
        }
        let now = self.progress.as_ref().filter(|p| p.current == name);
        let Ok(inside) = path.strip_prefix(item) else { return None };
        if inside.as_os_str().is_empty() {
            return Some(now.is_some());
        }
        // inside it: waiting until the copy gets there; on the way to the file being
        // copied, worked on; before it (by name, depth first), done
        let Some(p) = now else { return Some(false) };
        if p.within.as_os_str().is_empty() {
            return Some(false);
        }
        if p.within.starts_with(inside) {
            Some(true)
        } else if inside < p.within.as_path() {
            None
        } else {
            Some(false)
        }
    }
}

/// A selection with one item inside another, for actions that can't take both: which,
/// and how to choose.
pub(super) fn nested_note(inner: &Path, outer: &Path) -> String {
    let name = |q: &Path| q.file_name().unwrap_or_default().to_string_lossy().into_owned();
    format!("{} is inside {}, and both are selected: unselect one (Space) first", name(inner), name(outer))
}

/// Whether anything but folders is below `dir` (hidden files and links count; links are
/// not followed). Unreadable, or more than a few thousand folders: yes, to be safe.
fn has_files_below(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    let mut seen = 0;
    while let Some(d) = stack.pop() {
        seen += 1;
        if seen > 5000 {
            return true;
        }
        let Ok(rd) = std::fs::read_dir(&d) else { return true };
        for e in rd {
            let Ok(e) = e else { return true };
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                _ => return true,
            }
        }
    }
    false
}

/// The start the names share, as a folder name: cut back to a whole word, without the
/// separators it ends in (`2016-11-13 Berlin (8883).JPG`, `2016-11-13 Berlin (8886).JPG`:
/// `2016-11-13 Berlin`). Empty when they share none.
pub(super) fn shared_start(names: &[String]) -> String {
    let Some(first) = names.first() else { return String::new() };
    let mut n = first.chars().count();
    for other in &names[1..] {
        n = n.min(first.chars().zip(other.chars()).take_while(|(a, b)| a == b).count());
    }
    let mut start: String = first.chars().take(n).collect();
    // one name: without its extension
    if names.len() == 1
        && let Some((stem, _)) = start.rsplit_once('.').filter(|(s, _)| !s.is_empty())
    {
        start = stem.to_string();
    }
    // a word cut in half: back to its beginning (unless it's all there is)
    let whole = names.iter().all(|x| x.chars().nth(n).is_none_or(|c| !c.is_alphanumeric()));
    if !whole {
        let i = start.rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + 1);
        start.truncate(i);
    }
    start.trim_end_matches(|c: char| c.is_whitespace() || "-_.,(".contains(c)).to_string()
}

