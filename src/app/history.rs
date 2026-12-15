//! The folder history: Alt+← / Alt+→ through it, the Alt+↓ list (also where M and C send things).
use super::*;

impl App {
    /// Alt+← / Alt+→: the folder before (or after) in the history.
    pub(super) fn step_history(&mut self, back: bool) {
        let (from, to) = if back { (&mut self.back, &mut self.forward) } else { (&mut self.forward, &mut self.back) };
        // folders gone since are skipped
        while let Some(p) = from.pop() {
            if listable(&p) {
                to.push(self.cwd.clone());
                self.look_at(&p);
                return;
            }
        }
        self.info(if back { "Nothing before this in the history" } else { "Nothing after this in the history" });
    }

    /// Show `dir` without it counting as a visit.
    pub(super) fn look_at(&mut self, dir: &Path) {
        self.stepping = true;
        self.go_to(dir);
        self.stepping = false;
    }

    /// The history, newest first, each folder once, not the shown one; folders made in
    /// this session lead. Picking a target (M/C), the spaces follow.
    pub(super) fn history_items(&self, sending: bool) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        // folders just made first (newest first, a few)
        for p in self.made.iter().rev().filter(|p| **p != self.cwd && p.is_dir()).take(3) {
            out.push(p.clone());
        }
        let spaces: Vec<PathBuf> = if sending { self.spaces.used().iter().filter_map(|&i| self.spaces.get(i).map(|s| s.root.clone())).collect() } else { Vec::new() };
        for p in self.back.iter().rev().chain(self.forward.iter().rev()).chain(spaces.iter()) {
            if *p != self.cwd && !out.contains(p) && p.is_dir() {
                out.push(p.clone());
            }
        }
        out
    }

    /// What the history list shows with its filter (matched on the path, `~` for home).
    /// A typed path instead: where it leads first, then the folders it could go on to
    /// (what `Tab` completes).
    pub fn history_shown(&self) -> Vec<PathBuf> {
        let Mode::History(h) = &self.mode else { return Vec::new() };
        if is_typed_path(&h.filter) {
            let dest = resolve_typed(&h.origin, &h.filter);
            let mut out = vec![dest.clone()];
            out.extend(self.typed_completions(&h.origin, &h.filter));
            out.retain(|p| !h.sources.contains(p));
            out.dedup();
            return out;
        }
        h.items.iter().filter(|p| history_match(p, &h.filter)).cloned().collect()
    }

    /// The folders a typed path could go on to: in the folder it names when it ends in
    /// `/`, else beside its last part, starting like it (hidden ones when typed with `.`).
    pub(super) fn typed_completions(&self, origin: &Path, typed: &str) -> Vec<PathBuf> {
        let dest = resolve_typed(origin, typed);
        let last = typed.rsplit('/').next().unwrap_or("");
        let (dir, prefix) = if typed.ends_with('/') || last == ".." || last == "." || last == "~" { (dest.clone(), String::new()) } else { (dest.parent().map(Path::to_path_buf).unwrap_or_default(), last.to_lowercase()) };
        let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out: Vec<PathBuf> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.starts_with(&prefix) && (!n.starts_with('.') || prefix.starts_with('.') || self.show_hidden)
            })
            .map(|e| e.path())
            .filter(|p| *p != dest)
            .collect();
        out.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        out.truncate(200);
        out
    }

    /// Tab in the history list on a typed path: the row under the cursor, or the one
    /// completion there is, or as much as all of them share.
    pub(super) fn complete_typed(&mut self) {
        let shown = self.history_shown();
        let Mode::History(h) = &mut self.mode else { return };
        if !is_typed_path(&h.filter) {
            return;
        }
        let names: Vec<String> = if h.cursor > 0 {
            shown.get(h.cursor).into_iter().filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
        } else {
            shown.iter().skip(1).filter_map(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).collect()
        };
        let Some(first) = names.first() else { return };
        let keep = h.filter.rfind('/').map_or("", |i| &h.filter[..=i]).to_string();
        let keep = if keep.is_empty() && matches!(h.filter.as_str(), ".." | "~") { format!("{}/", h.filter) } else { keep };
        let text = if names.len() == 1 {
            format!("{keep}{first}/")
        } else {
            // the part all share (by characters, any case: as typed by the first)
            let mut n = first.chars().count();
            for other in &names[1..] {
                n = n.min(first.chars().zip(other.chars()).take_while(|(a, b)| a.to_lowercase().eq(b.to_lowercase())).count());
            }
            format!("{keep}{}", first.chars().take(n).collect::<String>())
        };
        if text.chars().count() >= h.filter.chars().count() {
            h.filter = text;
            h.cursor = 0;
        }
    }

    /// The folder under the history list's cursor.
    pub fn history_focused(&self) -> Option<PathBuf> {
        let Mode::History(h) = &self.mode else { return None };
        self.history_shown().get(h.cursor).cloned()
    }

    /// M/C with the selection here and the cursor on a folder not selected: that folder,
    /// offered first among where to send it (Enter confirms: nothing moves unseen).
    pub fn offered_folder(&self) -> Option<PathBuf> {
        if self.selection.is_empty() || !self.selection_dirs().iter().all(|d| *d == self.cwd) {
            return None;
        }
        let e = self.focused().filter(|e| e.is_dir && e.name != ".." && !self.selection.contains(&e.path))?;
        // not into something it's in (a selected folder above it)
        (!self.selection.iter().any(|s| e.path.starts_with(s))).then(|| e.path.clone())
    }

    /// Alt+↓ (`send`: None), or M/C picking a target (Some(moving)). The list starts with
    /// where you are; moving through it shows each folder in the list right away.
    pub(super) fn open_history(&mut self, send: Option<bool>) {
        let mut items = self.history_items(send.is_some());
        // M/C opens anyway: a path can be typed
        if items.is_empty() && send.is_none() {
            return self.info(if send.is_some() { "Nowhere to send it yet: the folders you visit and your spaces show up here" } else { "No history yet: the folders you visit gather here" });
        }
        let sources = if send.is_some() { self.targets() } else { Vec::new() };
        // the folder under the cursor first, then the history and the spaces
        if let Some(f) = send.and(self.offered_folder()) {
            items.retain(|p| *p != f);
            items.insert(0, f);
        }
        items.insert(0, self.cwd.clone());
        self.reading = false;
        // picking a target starts on the first one
        let cursor = usize::from(send.is_some() && items.len() > 1);
        self.mode = Mode::History(Box::new(History { cursor, filter: String::new(), send, items, origin: self.cwd.clone(), sources }));
        self.history_follow();
    }

    /// The list shows the folder under the cursor (not a visit).
    pub(super) fn history_follow(&mut self) {
        if let Some(p) = self.history_focused().filter(|p| *p != self.cwd && p.is_dir()) {
            self.look_at(&p);
        }
    }

    /// `:`: into the command line (shown from now on, until Esc hides it).
    pub fn open_command(&mut self) {
        self.cmd_shown = true;
        self.mode = Mode::Command;
    }

    pub(super) fn on_command_key(&mut self, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let page = (self.hits.preview.height as usize).saturating_sub(2).max(1);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Char('c') if ctrl => {
                if self.cmd.running() {
                    self.cmd.stop();
                } else if self.cmd.listing {
                    self.cmd.listing = false;
                } else if !self.cmd.input.chars.is_empty() {
                    self.cmd.input.set("");
                    self.cmd.back = None;
                } else {
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Enter => {
                let text = self.cmd.input.text();
                let command = match crate::command::parse(&text) {
                    // choosing from the list (↓ on an empty line): that one
                    crate::command::Parsed::Empty => {
                        let Some(a) = self.cmd.listing.then(|| self.cmd_list().get(self.cmd.pick).copied()).flatten() else { return };
                        self.cmd.listing = false;
                        self.cmd.pick = 0;
                        if crate::command::usage(a.name).is_some() {
                            self.cmd.input.set(&format!("{} ", a.name));
                            return;
                        }
                        self.cmd.input.set(a.name);
                        return self.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
                    }
                    crate::command::Parsed::Named(name, args) => {
                        // the name typed, else the chosen match (while still typing the name)
                        let action = match crate::command::find(&name) {
                            Some(a) => a,
                            None => match self.cmd_matches().get(self.cmd.pick) {
                                Some(a) if args.is_empty() => a,
                                _ => return self.fail(format!("No command \"{name}\" (! runs a shell command)")),
                            },
                        };
                        self.mode = Mode::Normal;
                        match self.run_named(action, &args) {
                            Ok(()) => {
                                self.cmd.used(action.name);
                                self.cmd.remember(text.trim());
                                self.cmd.input.set("");
                                self.cmd.pick = 0;
                                // as in vim: the row goes once a command ran (also when it
                                // opened a view of its own, like :compare)
                                if !self.cmd.running() && !matches!(self.mode, Mode::Command) {
                                    self.cmd_shown = false;
                                }
                            }
                            Err(e) => {
                                self.mode = Mode::Command;
                                self.fail(e);
                            }
                        }
                        return;
                    }
                    crate::command::Parsed::Shell(c) => c,
                };
                if command.is_empty() {
                    return;
                }
                // Alt+Enter: the program gets the terminal (vim, htop, a shell)
                let terminal = alt;
                if !terminal && self.cmd.running() {
                    return self.info("A command is still running (ctrl-c stops it)");
                }
                self.cmd.remember(text.trim());
                self.cmd.input.set("");
                if terminal {
                    self.shell = Some((command, self.cwd.clone()));
                } else {
                    let tx = std::sync::Mutex::new(self.tx.clone());
                    self.cmd.start(&command, &self.cwd, move |id, e| {
                        let _ = tx.lock().unwrap_or_else(|e| e.into_inner()).send(Msg::Cmd(id, e));
                    });
                }
            }
            KeyCode::Char('z') if alt => {
                self.cmd.wrap = !self.cmd.wrap;
                self.info(if self.cmd.wrap { "Output lines wrap" } else { "Output lines run on" });
            }
            // the list of matching commands, while typing a name; else the history
            // going through the history: on through it (what's recalled may match commands)
            KeyCode::Up | KeyCode::Down if self.cmd.back.is_some() => self.cmd.browse(k.code == KeyCode::Up),
            // an empty line: ↓ goes into the list of commands (the last used first), ↑
            // back out of it at the top, else into the history
            KeyCode::Down if self.cmd.input.chars.is_empty() && self.cmd.back.is_none() => {
                if self.cmd.listing {
                    self.cmd.pick = (self.cmd.pick + 1).min(self.cmd_list().len().saturating_sub(1));
                } else {
                    self.cmd.listing = true;
                    self.cmd.pick = 0;
                }
            }
            KeyCode::Up if self.cmd.listing => {
                if self.cmd.pick == 0 {
                    self.cmd.listing = false;
                } else {
                    self.cmd.pick -= 1;
                }
            }
            KeyCode::Up | KeyCode::Down | KeyCode::BackTab if !self.cmd_matches().is_empty() => {
                let n = self.cmd_matches().len();
                self.cmd.pick = if k.code == KeyCode::Down { (self.cmd.pick + 1) % n } else { (self.cmd.pick + n - 1) % n };
            }
            KeyCode::Tab => {
                if let Some(a) = self.cmd_matches().get(self.cmd.pick) {
                    let space = if crate::command::usage(a.name).is_some() { " " } else { "" };
                    self.cmd.input.set(&format!("{}{space}", a.name));
                    self.cmd.pick = 0;
                }
            }
            KeyCode::Up => self.cmd.browse(true),
            KeyCode::Down => self.cmd.browse(false),
            KeyCode::PageUp | KeyCode::PageDown => {
                if let Some(r) = &mut self.cmd.run {
                    let max = r.lines.len().saturating_sub(page);
                    r.scroll = if k.code == KeyCode::PageUp { (r.scroll + page).min(max) } else { r.scroll.saturating_sub(page) };
                }
            }
            _ => {
                self.cmd.input.on_key(k);
                self.cmd.pick = 0;
                // edited: no longer going through the history or the list
                self.cmd.back = None;
                self.cmd.listing = false;
            }
        }
    }

    pub(super) fn on_history_key(&mut self, k: KeyEvent) {
        let n = self.history_shown().len();
        let Mode::History(h) = &mut self.mode else { return };
        let before = h.cursor;
        match k.code {
            KeyCode::Esc if !h.filter.is_empty() => {
                h.filter.clear();
                h.cursor = 0;
            }
            // back where the list was opened
            KeyCode::Esc => {
                let origin = h.origin.clone();
                self.mode = Mode::Normal;
                if origin != self.cwd {
                    self.look_at(&origin);
                }
                return;
            }
            KeyCode::Up => h.cursor = h.cursor.saturating_sub(1),
            KeyCode::Down if k.modifiers == KeyModifiers::ALT => return self.mode = Mode::Normal,
            KeyCode::Down => h.cursor = (h.cursor + 1).min(n.saturating_sub(1)),
            KeyCode::PageUp | KeyCode::Home => h.cursor = 0,
            KeyCode::PageDown | KeyCode::End => h.cursor = n.saturating_sub(1),
            KeyCode::Tab => {
                self.complete_typed();
                self.history_follow();
                return;
            }
            KeyCode::Enter | KeyCode::Right if is_typed_path(&h.filter) => {
                let Some(dest) = self.history_focused() else { return };
                return self.history_go_typed(dest);
            }
            KeyCode::Enter | KeyCode::Right => {
                let Mode::History(h) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
                match h.send {
                    // M/C: into the folder shown, then back where you were
                    Some(moving) => {
                        let dest = self.cwd.clone();
                        self.look_at(&h.origin);
                        if dest != h.origin {
                            self.transfer_paths(h.sources, dest, moving);
                        }
                    }
                    // stay here: that is a visit, and where the list was opened is before it
                    None if self.cwd != h.origin => {
                        self.back.retain(|p| *p != h.origin);
                        self.back.push(h.origin);
                        self.forward.clear();
                    }
                    None => {}
                }
                return;
            }
            KeyCode::Backspace => {
                h.filter.pop();
                h.cursor = 0;
            }
            // a space only in a path (a filter has none)
            KeyCode::Char(c) if !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) && (c != ' ' || is_typed_path(&h.filter)) => {
                h.filter.push(c);
                h.cursor = 0;
            }
            _ => {}
        }
        let changed = matches!(&self.mode, Mode::History(h) if h.cursor != before) || matches!(k.code, KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Esc);
        if changed {
            self.history_follow();
        }
    }

    /// Enter on a typed path in the history list: M/C send there (making the folder when
    /// only its last part is new), Alt+↓ goes there.
    pub(super) fn history_go_typed(&mut self, dest: PathBuf) {
        let Mode::History(h) = &self.mode else { return };
        let (send, origin) = (h.send, h.origin.clone());
        let exists = dest.is_dir();
        if !exists && (send.is_none() || !dest.parent().is_some_and(Path::is_dir)) {
            return self.fail(format!("No folder {}", crate::ui::tilde(&dest)));
        }
        let Mode::History(h) = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        match send {
            Some(moving) => {
                if self.cwd != origin {
                    self.look_at(&origin);
                }
                if !exists {
                    // made first (journaled, undoable); what goes in waits for it
                    self.send(Request::Create { path: dest.clone(), dir: true });
                }
                self.transfer_paths(h.sources, dest, moving);
            }
            None => self.go_to(&dest),
        }
    }

    /// M / C: to the other list with two panels; else here, when the selection is
    /// elsewhere; else (nothing to bring here) pick where it goes from the history.
    pub(super) fn move_or_copy(&mut self, moving: bool) {
        let here = self.panel.is_none() && (self.selection.is_empty() || self.selection_dirs().iter().all(|d| *d == self.cwd));
        if !here {
            return self.transfer(self.target_dir(), moving);
        }
        if !self.targets().is_empty() {
            self.open_history(Some(moving));
        }
    }
}
