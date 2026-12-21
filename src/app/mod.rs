//! App state and input handling.
use crate::config::Config;
use crate::filter;
use crate::input::TextInput;
use crate::listing::{self, Entry, Sort};
use crate::ops::{self, Batch, Conflict, DoneKind, Request, TrashBin};
use std::sync::Arc;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

mod folder;
mod history;
mod keys;
pub use keys::{CmdRow, paste_runs};
mod messages;
mod mouse;
mod operations;
mod panels;

/// Messages from background workers to the UI thread.
pub enum Msg {
    /// Something changed in a watched folder.
    FsChanged(PathBuf),
    /// The duplicate index's answer: a previewed file and its copies elsewhere.
    Copies(PathBuf, Vec<PathBuf>),
    /// `:find_duplicates` done: the folder, how many files were checked, the groups.
    Duplicates(PathBuf, usize, Vec<Vec<PathBuf>>),
    /// `:collect_missing` done: the other folder, checked, matched by size and date, the
    /// missing files.
    Missing(PathBuf, usize, usize, Vec<PathBuf>),
    /// The folder index, read from its file (false) or walked (true).
    Folders(crate::folders::FolderIndex, bool),
    /// From the file operation worker.
    Ops(ops::Event),
    /// From the quick lane (new items, renames, moves on one drive).
    QuickOps(ops::Event),
    Preview(Arc<crate::preview::Preview>),
    /// A folder total is known.
    Sizes,
    /// Paths found by a search (generation, paths, done).
    Found(u64, Vec<crate::search::Item>, bool),
    /// Content search batches: generation, hits, done.
    Grep(u64, Vec<crate::search::GrepHit>, bool),
    /// The mounted drives changed.
    Drives(Vec<crate::drives::Drive>),
    /// A comparison finished (its run).
    Compared(u64, crate::compare::Outcome),
    /// Rows a comparison found so far (its run).
    CompareFound(u64, Vec<crate::compare::Row>),
    /// The differences inside a pair of files (for which sides, its relative path).
    Diffed(u64, String, crate::compare::Diff),
    /// Something to tell from a worker (e.g. a phone that couldn't be mounted).
    Note(String),
    /// A drive was ejected (its name; powered off too) or couldn't be.
    Ejected(String, PathBuf, Result<bool, String>),
    /// Output or the end of a command from the command line (its run id).
    Cmd(u64, crate::command::Event),
    /// A slow folder listing is ready (see [`Loading`]).
    Listed(PathBuf),
    /// The empty folders of a listed folder (checked in a worker).
    Empty(PathBuf, Vec<PathBuf>),
    /// The files of a folder that open as folders (archives, snapshots).
    Enterable(PathBuf, HashMap<PathBuf, Option<&'static str>>),
    /// The git status of a repository (its root), when there is one.
    Git(PathBuf, Option<crate::git::Status>),
}

/// A folder listing taking longer than [`LIST_WAIT`]: it arrives as [`Msg::Listed`].
pub struct Loading {
    pub dir: PathBuf,
    focus: Option<String>,
    rx: std::sync::mpsc::Receiver<std::io::Result<Vec<Entry>>>,
}

/// Showing a folder waits this long for its listing; then the list says "reading…" and
/// the UI goes on (exFAT needs over a second for a folder of 5000 files).
const LIST_WAIT: Duration = Duration::from_millis(60);

/// Where operations keep their state; tests use a temporary folder and a folder trash.
pub struct Env {
    pub trash: Arc<dyn TrashBin>,
    pub journal: Option<PathBuf>,
    pub undo: Option<PathBuf>,
    pub bookmarks: Option<PathBuf>,
    pub sizes: Option<PathBuf>,
    /// Where drive indexes are kept (one file per file system).
    pub index_dir: Option<PathBuf>,
    /// Watch the shown folder for changes.
    pub watch: bool,
    /// The config file ("don't ask again" writes to it).
    pub config: Option<PathBuf>,
    /// The session (toggles, history, two panels) between runs.
    pub session: Option<PathBuf>,
    /// The folder index (None: none, as in the tests: it would walk home).
    pub folders: Option<PathBuf>,
    /// The duplicate index (None: kept in memory only, as in the tests).
    pub hashes: Option<PathBuf>,
    /// Where collections are kept.
    pub collections: Option<PathBuf>,
}

impl Env {
    pub fn system() -> Env {
        Env { trash: Arc::new(ops::SystemTrash), journal: ops::Journal::default_path(), undo: ops::undo_path(), bookmarks: crate::bookmarks::Bookmarks::default_path(), sizes: crate::sizes::Sizes::default_cache(), index_dir: dirs::cache_dir().map(|d| d.join("lazyfile").join("index")), watch: true, config: Some(crate::config::path()), session: crate::session::Session::default_path(), folders: crate::folders::FolderIndex::default_path(), hashes: crate::dupes::HashIndex::default_path(), collections: dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("collections")) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    NewFolder,
    /// `N` with a selection: a folder here, the selected items moved into it.
    GroupFolder,
    NewFile,
    Rename,
    GoTo,
    /// F7 / Ctrl+N in the jump list: a folder in the one under the cursor (the list waits
    /// in `jump_parked`, and comes back inside the new folder).
    JumpFolder,
    /// Shift+F5: a copy beside the focused item, under the name typed.
    Duplicate,
    /// F2 in the jump popup: a bookmark's own name (empty: the folder's again).
    BookmarkName,
    /// `:pack`: the name of the new zip, in the folder `target`.
    Zip,
}

/// `/` while reading a file: the text looked for (any case), whether it is being typed,
/// and the match shown (the file, its shown line).
pub struct ReadFind {
    pub input: TextInput,
    pub typing: bool,
    pub current: Option<(PathBuf, usize)>,
}

/// What a confirmation does on "yes".
pub enum Mode {
    Normal,
    Input { kind: InputKind, input: TextInput, target: Option<PathBuf> },
    /// A question before an operation; `dont_ask`: `a` answers yes and stops asking for
    /// folders (the trash).
    Confirm { question: String, request: Request, dont_ask: bool },
    /// Quit asked while operations run: wait for them, stop them, or keep working.
    QuitBusy,
    /// Names exist in the target folder: skip, overwrite or keep both.
    Conflict { request: Request, clashes: Vec<PathBuf> },
    /// A copy or move refused for names the target can't hold (nothing was copied):
    /// the request, to send again with a rule, those items, and whether to collect them.
    Names { request: Request, bad: Vec<PathBuf>, collect: bool },
    /// A copy or move of items from several folders: keep their folders (from `from` on)
    /// or all into one?
    KeepFolders { sources: Vec<PathBuf>, dest: PathBuf, moving: bool, from: PathBuf },
    /// Zip or extract, the originals kept (Enter) or to the trash afterwards (`t`): the
    /// question, the two requests, and how each answer reads.
    /// (`keep`: None: keeping does nothing, as for a copy stopped part way.)
    KeepOrTrash { question: String, keep: Option<Request>, trash: Request, answers: [String; 2] },
    /// Renaming several items.
    MultiRename(Box<crate::rename::Dialog>),
    /// Searching below the shown folder.
    Search(Box<crate::search::Search>),
    /// Quick edit of a text file in the preview.
    Edit(Box<crate::editor::Editor>),
    /// `` ` ``: the jump list (bookmarks, drives, history) in the panel column; typing filters,
    /// the list shows the one under the cursor.
    History(Box<History>),
    /// `:`: typing in the command line (its output in the preview area).
    Command,
    /// `:compare`: the two panels' folders compared, in a view of their own.
    Compare(Box<CompareView>),
}

/// The compare view (`:compare`): two folders, their differences as one list.
pub struct CompareView {
    pub left: PathBuf,
    pub right: PathBuf,
    /// A side narrowed to the items selected in it (their names; None: all of it).
    pub only: [Option<Vec<String>>; 2],
    /// A side on a drive mounted read-only: nothing goes there.
    pub read_only: [bool; 2],
    /// Only the rows going one way (`]` to the right, `[` to the left); None: both.
    pub one_way: Option<crate::compare::Dir>,
    pub opts: crate::compare::Options,
    /// None while comparing.
    pub outcome: Option<crate::compare::Outcome>,
    /// While comparing: the rows found so far (no moves linked yet).
    pub found: Option<crate::compare::Outcome>,
    /// Which states are listed (the same ones are not, at first).
    pub show: Show,
    /// The rows listed: indices into the outcome's rows.
    pub view: Vec<usize>,
    pub cursor: usize,
    pub offset: usize,
    /// Which run the arriving outcome belongs to.
    pub generation: u64,
    /// How far the run got (items, bytes), and a way to stop it.
    pub seen: Arc<crate::compare::Progress>,
    pub stop: Arc<std::sync::atomic::AtomicBool>,
    pub started: Instant,
    /// The differences of pairs worked out (by relative path): the focused one and its
    /// neighbours, asked ahead so moving on finds them ready.
    pub diffs: HashMap<String, crate::compare::Diff>,
    diffs_asked: std::collections::HashSet<String>,
    /// Bumped when the sides or the run change: answers for an older one are dropped.
    diff_gen: u64,
    /// The pair the differences were last shown for (a new one scrolls to the top).
    diff_for: Option<String>,
    /// Directions set by hand (by relative path); the rest as proposed.
    pub dirs: HashMap<String, crate::compare::Dir>,
    /// The rows chosen to sync (`Space`, `a`, `<` `>`), by relative path.
    pub chosen: std::collections::HashSet<String>,
    /// `c`: the sync armed, asked about in the footer (y or Enter runs it).
    pub asking: Option<String>,
    /// `c` with nothing chosen chose every row: cancelling unchooses them again.
    auto_chosen: bool,
    /// A sync sent: once it's done, compared again.
    pub syncing: bool,
    /// `→`: the differences wide, scrolled this far.
    pub reading: bool,
    pub diff_scroll: usize,
}

impl CompareView {
    /// The rows: the comparison's outcome, or while comparing, the rows found so far.
    pub fn rows(&self) -> Option<&crate::compare::Outcome> {
        self.outcome.as_ref().or(self.found.as_ref())
    }

    /// List the rows whose state is shown; keep the cursor on its row if it still is.
    pub fn refilter(&mut self) {
        let at = self.focused().map(|r| r.rel.clone());
        self.refilter_at(at);
    }

    /// List the rows whose state is shown, the cursor on `at` if it's listed (the rows
    /// may have been replaced since the view was made).
    pub fn refilter_at(&mut self, at: Option<String>) {
        self.view = match self.rows() {
            Some(o) => (0..o.rows.len()).filter(|&i| self.show.lists(&o.rows[i]) && self.one_way.is_none_or(|d| self.dir(&o.rows[i]) == d)).collect(),
            None => Vec::new(),
        };
        let rows = self.rows().map(|o| &o.rows);
        self.cursor = at.and_then(|a| self.view.iter().position(|&i| rows.is_some_and(|r| r[i].rel == a))).unwrap_or(0).min(self.view.len().saturating_sub(1));
    }

    pub fn focused(&self) -> Option<&crate::compare::Row> {
        let o = self.rows()?;
        self.view.get(self.cursor).and_then(|&i| o.rows.get(i))
    }

    /// The two files whose differences a row shows: a pair of files that aren't the
    /// same, or a file probably moved (not read: its two paths). A move found by content
    /// has none (the same bytes).
    pub fn diff_paths(&self, r: &crate::compare::Row) -> Option<(PathBuf, PathBuf)> {
        use crate::compare::path_of;
        let file = |m: &Option<crate::compare::Meta>| m.as_ref().is_some_and(|m| !m.is_dir);
        if let Some(m) = &r.moved {
            if m.sure {
                return None;
            }
            // probably moved: the two files under their two paths
            let (l, rt) = match (&r.left, &r.right) {
                (Some(_), Some(_)) => (r.rel.as_str(), m.path.as_str()),
                (Some(_), None) => (r.rel.as_str(), m.path.as_str()),
                _ => (m.path.as_str(), r.rel.as_str()),
            };
            let either = if r.left.is_some() { file(&r.left) } else { file(&r.right) };
            return either.then(|| (path_of(&self.left, l), path_of(&self.right, rt)));
        }
        (file(&r.left) && file(&r.right) && r.state != crate::compare::State::Same).then(|| (path_of(&self.left, &r.rel), path_of(&self.right, &r.rel)))
    }

    /// The view position of the focused row's other half (moved; a rename is its own
    /// other half), if it's listed.
    pub fn other_half(&self) -> Option<usize> {
        let o = self.outcome.as_ref()?;
        let r = self.focused()?;
        let m = r.moved.as_ref().filter(|m| m.row != r.rel)?;
        self.view.iter().position(|&k| o.rows[k].rel == m.row)
    }

    /// The two sides swapped: folders, rows mirrored, the differences worked out again.
    /// A rename's row takes the other name (the left one is its path).
    pub fn swap(&mut self) {
        use crate::compare::State;
        std::mem::swap(&mut self.left, &mut self.right);
        self.only.swap(0, 1);
        self.read_only.swap(0, 1);
        self.one_way = self.one_way.map(|d| d.mirrored());
        self.dirs.values_mut().for_each(|d| *d = d.mirrored());
        let mut renamed = Vec::new();
        for r in self.outcome.iter_mut().flat_map(|o| o.rows.iter_mut()) {
            std::mem::swap(&mut r.left, &mut r.right);
            r.state = match r.state {
                State::Left => State::Right,
                State::Right => State::Left,
                s => s,
            };
            if r.left.is_some()
                && r.right.is_some()
                && let Some(m) = r.moved.as_mut()
            {
                std::mem::swap(&mut r.rel, &mut m.path);
                m.row = r.rel.clone();
                renamed.push((m.path.clone(), r.rel.clone()));
            }
        }
        for (old, new) in renamed {
            if let Some(d) = self.dirs.remove(&old) {
                self.dirs.insert(new.clone(), d);
            }
            if self.chosen.remove(&old) {
                self.chosen.insert(new);
            }
        }
        self.forget_diffs();
        self.diff_scroll = 0;
    }

    /// Which way a row goes: as set by hand, else as proposed.
    /// Nothing goes to a read-only side.
    pub fn dir(&self, r: &crate::compare::Row) -> crate::compare::Dir {
        let d = self.dirs.get(&r.rel).copied().filter(|d| r.allows(*d)).unwrap_or_else(|| r.proposed());
        if self.goes_to_read_only(d) { crate::compare::Dir::Skip } else { d }
    }

    /// Whether `d` goes to a side that is read-only.
    pub fn goes_to_read_only(&self, d: crate::compare::Dir) -> bool {
        match d {
            crate::compare::Dir::ToRight => self.read_only[1],
            crate::compare::Dir::ToLeft => self.read_only[0],
            crate::compare::Dir::Skip => false,
        }
    }

    /// The rows listed that have a direction (that can be chosen).
    pub fn movable(&self) -> impl Iterator<Item = &crate::compare::Row> {
        self.view.iter().filter_map(|&i| self.outcome.as_ref().map(|o| &o.rows[i])).filter(|r| self.dir(r) != crate::compare::Dir::Skip)
    }

    /// The rows a sync would copy: listed, with a direction, chosen.
    fn to_sync(&self) -> impl Iterator<Item = &crate::compare::Row> {
        self.movable().filter(|r| self.chosen.contains(&r.rel))
    }

    /// What a sync would do: (to the right: items, bytes, of which replacing), (to the
    /// left: the same); over the chosen rows, or with `all` over every one that could be.
    pub fn plan(&self, all: bool) -> SyncPlan {
        use crate::compare::Dir;
        let mut out = [(0, 0, 0); 2];
        let rows: Vec<&crate::compare::Row> = if all { self.movable().collect() } else { self.to_sync().collect() };
        for r in rows.into_iter().filter(|r| !r.can_move()) {
            let (k, from, to) = match self.dir(r) {
                Dir::ToRight => (0, &r.left, &r.right),
                Dir::ToLeft => (1, &r.right, &r.left),
                Dir::Skip => continue,
            };
            out[k].0 += 1;
            out[k].1 += from.as_ref().map_or(0, |m| m.size);
            out[k].2 += usize::from(to.is_some());
        }
        out
    }

    /// The sync as copies, each with both sides as compared.
    pub fn copies(&self) -> Vec<ops::SyncCopy> {
        use crate::compare::{Dir, Meta, path_of};
        let stamp = |m: &Meta| {
            if m.is_dir {
                ops::Stamp { size: u64::MAX, mtime_ms: 0 }
            } else {
                ops::Stamp { size: m.size, mtime_ms: m.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64) }
            }
        };
        let mut out = Vec::new();
        for r in self.to_sync().filter(|r| !r.can_move()) {
            let (from_root, to_root, from, to) = match self.dir(r) {
                Dir::ToRight => (&self.left, &self.right, &r.left, &r.right),
                Dir::ToLeft => (&self.right, &self.left, &r.right, &r.left),
                Dir::Skip => continue,
            };
            let Some(from) = from else { continue };
            out.push(ops::SyncCopy { from: path_of(from_root, &r.rel), to: path_of(to_root, &r.rel), from_was: stamp(from), to_was: to.as_ref().map(stamp) });
        }
        out
    }

    /// The moves a sync would make (rows that moved, synced by moving on one side), once
    /// each (two halves of a move may both be chosen); with whether it's on the right.
    pub fn moves(&self, all: bool) -> Vec<(bool, ops::SyncMove)> {
        use crate::compare::{Dir, path_of};
        let rows: Vec<&crate::compare::Row> = if all { self.movable().collect() } else { self.to_sync().collect() };
        let o = self.outcome.as_ref();
        let mut out: Vec<(bool, ops::SyncMove)> = Vec::new();
        for r in rows {
            let d = self.dir(r);
            let Some((from, to)) = r.move_for(d) else { continue };
            let root = if d == Dir::ToRight { &self.right } else { &self.left };
            // as compared: this row's own item, or the other half's when that's its row
            let on_right = d == Dir::ToRight;
            // (a rename: its own row holds both sides)
            let meta = if r.renamed().is_some() { if on_right { r.right.as_ref() } else { r.left.as_ref() } } else { o.and_then(|o| o.rows.iter().find(|x| x.rel == from)).and_then(|x| if on_right { x.right.as_ref() } else { x.left.as_ref() }) };
            let from_was = meta.map(|m| {
                if m.is_dir { ops::Stamp { size: u64::MAX, mtime_ms: 0 } } else { ops::Stamp { size: m.size, mtime_ms: m.modified.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis() as i64) } }
            });
            let mv = ops::SyncMove { from: path_of(root, from), to: path_of(root, to), from_was };
            if !out.iter().any(|(_, x)| x.from == mv.from && x.to == mv.to) {
                out.push((on_right, mv));
            }
        }
        out
    }

    /// The differences worked out so far no longer hold (sides swapped, compared again).
    pub fn forget_diffs(&mut self) {
        self.diffs.clear();
        self.diffs_asked.clear();
        self.diff_gen += 1;
        self.diff_for = None;
    }

    /// The counts as the top line shows them: only left, only right, on both sides but
    /// different (and of those: newer left, newer right), the same. Being different comes
    /// first; the date only says which way a different file would go.
    pub fn tally(&self) -> Tally {
        use crate::compare::State;
        let mut t = Tally::default();
        for r in self.rows().iter().flat_map(|o| &o.rows) {
            match (r.left.is_some(), r.right.is_some(), r.state) {
                (_, _, State::Same) => t.same += 1,
                // moved: not new; counted once, from the left
                (l, _, _) if r.moved.is_some() => t.moved += usize::from(l),
                (true, false, _) => t.only_left += 1,
                (false, true, _) => t.only_right += 1,
                (_, _, s) => {
                    t.differ += 1;
                    t.newer_left += usize::from(s == State::Left);
                    t.newer_right += usize::from(s == State::Right);
                }
            }
        }
        t
    }
}

/// Which rows the compare view lists (`s` cycles).
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Show {
    /// Files on both sides that differ.
    Changed,
    /// Those, and what's on one side only (what a sync would do).
    #[default]
    ChangedNew,
    /// Everything, the same too.
    All,
    /// What moved: on one side only, and found under another path on the other.
    Moved,
}

impl Show {
    pub fn next(self) -> Show {
        match self {
            Show::ChangedNew => Show::All,
            Show::All => Show::Changed,
            Show::Changed => Show::Moved,
            Show::Moved => Show::ChangedNew,
        }
    }

    /// As kept in the session.
    pub fn key(self) -> &'static str {
        match self {
            Show::Changed => "changed",
            Show::ChangedNew => "changed_new",
            Show::All => "all",
            Show::Moved => "moved",
        }
    }

    pub fn from_key(k: &str) -> Option<Show> {
        [Show::Changed, Show::ChangedNew, Show::All, Show::Moved].into_iter().find(|s| s.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Show::Changed => "changed",
            Show::ChangedNew => "changed + new",
            Show::All => "all",
            Show::Moved => "moved",
        }
    }

    pub fn lists(self, r: &crate::compare::Row) -> bool {
        let same = r.state == crate::compare::State::Same;
        match self {
            Show::All => true,
            Show::ChangedNew => !same,
            Show::Changed => !same && r.left.is_some() && r.right.is_some(),
            Show::Moved => r.moved.is_some(),
        }
    }
}

/// What a sync would do each way: (items, bytes, of which replacing) to the right, then
/// to the left.
pub type SyncPlan = [(usize, u64, usize); 2];

/// The compare view's counts (see [`CompareView::tally`]).
#[derive(Default, Debug, PartialEq)]
pub struct Tally {
    pub only_left: usize,
    pub only_right: usize,
    pub differ: usize,
    pub newer_left: usize,
    pub newer_right: usize,
    pub same: usize,
    /// Rows on the left that moved (on the right under another path).
    pub moved: usize,
}

/// The jump popup (`` ` ``): where you are, the bookmarks, the drives, the history.
pub struct History {
    pub cursor: usize,
    pub filter: String,
    /// The history, taken when opened (the list shows each folder as the cursor moves).
    pub items: Vec<PathBuf>,
    pub origin: PathBuf,
    /// Opened by `M` / `C` (one panel): Enter moves or copies these there instead of
    /// going there.
    pub send: Option<Send>,
    /// `→` went into these folders (the last is shown: it and its subfolders); `←` back.
    pub drill: Vec<Drill>,
}

/// A folder the jump list went into, and the filter and cursor before (back on `←`).
#[derive(Clone, Debug, PartialEq)]
pub struct Drill {
    pub dir: PathBuf,
    pub filter: String,
    pub cursor: usize,
}

/// The command panel opened by F1 in a mode: that mode's name, its keys (the footer's)
/// and its help page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModeHelp {
    pub title: &'static str,
    pub keys: &'static [(&'static str, &'static str)],
    pub topic: Option<&'static str>,
}

/// What the jump list sends where Enter is pressed (`M` / `C` with one panel).
#[derive(Clone, Debug, PartialEq)]
pub struct Send {
    pub moving: bool,
    pub sources: Vec<PathBuf>,
}

impl Send {
    /// "Move photo.jpg", "Copy 3 items": the title's start.
    pub fn title(&self) -> String {
        let verb = if self.moving { "Move" } else { "Copy" };
        match self.sources.as_slice() {
            [one] => format!("{verb} {} to", one.file_name().unwrap_or_default().to_string_lossy()),
            many => format!("{verb} {} items to", many.len()),
        }
    }
}

/// What a row of the jump popup is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JumpKind {
    /// Where the popup was opened.
    Here,
    /// The bookmark with this index.
    Bookmark(usize),
    Drive,
    /// From the history.
    Recent,
    /// A typed path, or a folder it could go on to.
    Typed,
    /// From the folder index: a folder whose name matches what's typed.
    Found,
    /// A collection (`collection.rs`), the newest first.
    Collection,
    /// `→` went into this folder: the first row while it is shown.
    Drilled,
    /// A subfolder of the folder gone into.
    Sub,
}

/// A row of the jump popup.
#[derive(Clone, Debug)]
pub struct JumpRow {
    /// The folder shown (and matched by the filter).
    pub path: PathBuf,
    /// Where going there leads (a drive: where you last were on it).
    pub go: PathBuf,
    pub kind: JumpKind,
    /// A bookmark's number.
    pub key: Option<u8>,
    /// The name shown: a bookmark's own name, a drive's label, else the folder's name.
    pub label: String,
}

impl JumpRow {
    fn plain(path: PathBuf, kind: JumpKind) -> JumpRow {
        let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string());
        JumpRow { go: path.clone(), path, kind, key: None, label }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageMode {
    /// No images (tests, or `image_protocol = "none"`).
    None,
    /// Through ratatui-image (kitty, sixel, iTerm2, half blocks).
    Protocol,
    /// Kitty graphics placed by lazyfile (Konsole).
    Direct,
}

/// The other list of the two (the target): its folder as shown, and its own state,
/// kept while it isn't the active one (Tab swaps it with the list).
pub struct Panel {
    pub dir: PathBuf,
    pub entries: Vec<Entry>,
    pub offset: usize,
    pub error: Option<String>,
    pub filter: String,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    /// The name under its cursor.
    pub focus: Option<String>,
}

impl Panel {
    pub fn at(dir: &Path) -> Panel {
        Panel { dir: dir.to_path_buf(), entries: Vec::new(), offset: 0, error: None, filter: String::new(), back: Vec::new(), forward: Vec::new(), focus: None }
    }
}

/// What a scrollbar scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrolls {
    List,
    RenameNames,
    Search,
    /// (moves its cursor: the pairs follow it)
    Compare,
}

/// A scrollbar as drawn: its column, what it scrolls, rows in all and rows shown.
#[derive(Clone, Copy, Debug)]
pub struct ScrollBar {
    pub at: Rect,
    pub scrolls: Scrolls,
    pub total: usize,
    pub view: usize,
}

/// Screen areas of the last frame, for the mouse.
#[derive(Default)]
pub struct Hits {
    pub list: Rect,
    /// The rows of the list of commands (a click runs one).
    pub commands: Vec<(Rect, &'static str)>,
    /// The help topics' rows in the command panel (by name).
    pub topics: Vec<(Rect, &'static str)>,
    /// The command panel: the line of each row ↑↓ choose from, and (lines, rows shown).
    pub cmd_lines: Vec<usize>,
    pub cmd_view: (usize, usize),
    /// The preview text's last row is in view (wrapping: scrolling down stops there).
    pub preview_end: bool,
    /// First visible row of the list.
    pub list_offset: usize,
    /// The target panel's rows (a click swaps, the wheel scrolls it).
    pub panel: Rect,
    /// The × in the panel's title.
    pub panel_close: Rect,
    /// The search's hidden-row chips: (where, which word after `|`).
    pub hidden_chips: Vec<(Rect, usize)>,
    /// "· n hidden" in the search's bottom border (opens the list of what hides).
    pub hidden_count: Option<Rect>,
    /// The jump list's shown rows: (where, which row) (a click goes there).
    pub jump_rows: Vec<(Rect, usize)>,
    /// "ctrl-c stop" beside the progress in the footer.
    pub stop: Rect,
    /// The width of the screen at the last frame (0 before the first).
    pub width: u16,
    /// The text body of the preview (the wheel there scrolls it), and its line count.
    pub preview: Rect,
    pub preview_lines: usize,
    /// Extension and size rows of a folder's preview (a click searches for them).
    pub preview_facets: Vec<(Rect, Facet)>,
    /// The preview list of the rename dialog (the wheel scrolls it).
    pub rename_preview: Rect,
    /// Clickable rows of the rename dialog: fields 0-2, keep extension 3, regex 4.
    pub rename_fields: Vec<(Rect, usize)>,
    /// The scrollbars drawn this frame: their column, what they scroll, how many rows
    /// there are and how many show.
    pub scrollbars: Vec<ScrollBar>,
    /// (row rect, folder) in the path panel.
    /// Folder rows of the selection panel.
    pub folders: Vec<(Rect, PathBuf)>,
    /// Clickable rows of the search summary.
    pub facets: Vec<(Rect, Facet)>,
    /// The search summary in the sidebar (the wheel there scrolls its extensions).
    pub summary: Rect,
    /// Extension rows shown in it.
    pub ext_rows: usize,
}

/// A trash folder, or a folder inside one: `.Trash`, `.Trash-1000` (a drive's) or the home
/// trash (`~/.local/share/Trash`).
pub fn is_trash_folder(p: &Path) -> bool {
    let named = p.ancestors().any(|a| {
        a.file_name().map(|n| n.to_string_lossy()).is_some_and(|n| n == ".Trash" || n.strip_prefix(".Trash-").is_some_and(|u| !u.is_empty() && u.chars().all(|c| c.is_ascii_digit())))
    });
    named || dirs::data_dir().is_some_and(|d| p.starts_with(d.join("Trash")))
}

/// What a preview was asked for: path, mtime, pixel size, PDF page.
type PreviewKey = (PathBuf, Option<std::time::SystemTime>, (u32, u32), u32);

/// A jump list row matches what's typed by its folder's name, never by the folders it is
/// in: a match there may not show, as `~` stands for home (typing a `/` makes it a path).
fn history_match(p: &Path, f: &str) -> bool {
    let name = p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
    filter::matches(&name, f).is_some()
}

/// Where a history row's folder is, as shown: `~/dev/` (ends in `/`).
/// Whether what's typed in the jump list is a path (`..`, `~/x`, `/mnt`, `a/b`), not a
/// filter.
pub fn is_typed_path(t: &str) -> bool {
    t.starts_with('.') || t.starts_with('~') || t.starts_with('/') || t.contains('/')
}

/// A typed path from `origin`: `~` is home, `..` goes up, nothing touches the disk.
pub fn resolve_typed(origin: &Path, t: &str) -> PathBuf {
    let joined = if t == "~" || t.starts_with("~/") {
        dirs::home_dir().unwrap_or_default().join(t.trim_start_matches('~').trim_start_matches('/'))
    } else {
        origin.join(t)
    };
    let mut out = PathBuf::new();
    for c in joined.components() {
        match c {
            std::path::Component::ParentDir => {
                if out.parent().is_some() {
                    out.pop();
                }
            }
            std::path::Component::CurDir => {}
            c => out.push(c),
        }
    }
    out
}

pub fn history_parent(p: &Path) -> String {
    p.parent()
        .map(|q| {
            let t = crate::ui::tilde(q);
            if t.ends_with('/') { t } else { format!("{t}/") }
        })
        .unwrap_or_default()
}

/// Folders kept in the history.
const HISTORY: usize = 300;
/// A folder to show: one on disk, an archive, or a folder inside one.
fn listable(p: &Path) -> bool {
    p.is_dir() || crate::collection::is_collection(p) || crate::archive::split(p).is_some_and(|(a, inner)| inner.is_empty() || crate::archive::index(&a).is_ok_and(|l| crate::archive::children(&l, &inner).is_some()))
}

/// Files inside an archive opened with their app are unpacked first, up to this size.
const OPEN_UNPACK_MAX: u64 = 2 * 1024 * 1024 * 1024;

/// A file to go into like a folder: named like an archive and one by its content (a
/// `.docx` is a zip too, but opens with its app).
/// A program started and left to run: waited for in a thread, so it doesn't linger as a
/// zombie when it ends.
fn reap(mut child: std::process::Child) {
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// Zips by another name, opened as archives.
const ZIPS: [&str; 8] = ["jar", "nupkg", "whl", "apk", "aar", "war", "vsix", "crx"];

/// A file that may open as a folder, by its name: an archive, a zip by another name, or
/// JSON (a snapshot). Whether it does needs its first bytes ([`is_archive`]).
fn might_open(e: &Entry) -> bool {
    let ext = e.name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
    e.kind == crate::theme::Kind::Archive || ZIPS.contains(&ext.as_str()) || ext == "json" || ext == crate::collection::EXT
}

/// What a file that opens as a folder is, when its name doesn't say: a snapshot (named
/// .json), a zip by another name (.nupkg, .jar, …).
fn opens_as(e: &Entry) -> Option<&'static str> {
    let ext = e.name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
    match crate::archive::detect(&e.path)? {
        crate::archive::Format::Snapshot => Some("snapshot"),
        _ if ZIPS.contains(&ext.as_str()) => Some("zip"),
        _ => None,
    }
}

pub(crate) fn is_archive(e: &Entry) -> bool {
    let ext = e.name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
    if e.is_dir {
        return false;
    }
    let format = crate::archive::detect(&e.path);
    // a snapshot opens as the folder it describes, whatever its name
    format == Some(crate::archive::Format::Snapshot) || ((e.kind == crate::theme::Kind::Archive || ZIPS.contains(&ext.as_str())) && format.is_some())
}
/// Staying this long in a folder makes it a visit, also when only passing through.
const DWELL: Duration = Duration::from_millis(700);
/// The last free-space reading: the folder, and its drive's (free, total) bytes.
type FreeHere = Arc<std::sync::Mutex<Option<(PathBuf, Option<(u64, u64, bool)>)>>>;

/// How often the free space of the shown folder's drive is read again.
const FREE_EVERY: Duration = Duration::from_secs(5);

/// How long a label that just changed stays lit (see [`Lit`]).
pub const LIT_FOR: Duration = Duration::from_millis(2500);

/// A label showing a state that just changed: lit up the same way everywhere (orange,
/// bold, fading back over [`LIT_FOR`]), so a key that changes something shows where.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lit {
    /// The undo hint, after an operation.
    Undo,
    /// The order ("by name"), in the list and in the search.
    Sort,
    /// Hidden files shown or not ("hidden shown" and the count).
    Hidden,
    /// The search's way of matching (text / fuzzy / regex).
    Matching,
    /// Wrapping long lines (quick edit's "wrap").
    Wrap,
    /// The compare view's "dates" option.
    CompareDates,
    /// Which states the compare view lists.
    CompareShown,
}
/// A change of folder being shown: the old list's rows (fading out) and which way the
/// new one comes in (deeper: from the right).
pub struct Turn {
    pub start: Instant,
    pub deeper: bool,
    /// The folder shown before (the path in the title slides from it).
    pub from: PathBuf,
    pub old: Vec<ratatui::text::Line<'static>>,
}


/// A click in the search summary.
#[derive(Clone, Debug, PartialEq)]
pub enum Facet {
    Ext(String),
    Size(usize),
    /// Show every extension / only the most common.
    MoreExts,
}

pub struct App {
    pub cfg: Config,
    pub cwd: PathBuf,
    /// All entries of `cwd`, sorted (hidden ones included).
    pub entries: Vec<Entry>,
    /// Indexes into `entries` that are shown (hidden files removed unless shown).
    pub view: Vec<usize>,
    /// The names of `view` as last built: where the cursor was, after the entries change.
    last_view: Vec<String>,
    /// For each row of `view`: the filter's match ranges, or None if it doesn't match.
    pub matches: Vec<Option<Vec<(usize, usize)>>>,
    /// Row in `view`.
    pub cursor: usize,
    pub offset: usize,
    pub filter: String,
    pub selection: BTreeSet<PathBuf>,
    /// Anchor of a Shift+arrow range selection.
    /// Shift+moves: the row they started on, and whether they select (it wasn't
    /// selected) or unselect (it was).
    anchor: Option<(usize, bool)>,
    pub show_hidden: bool,
    pub sort: Sort,
    /// The focused name per folder, to come back to it.
    remembered: HashMap<PathBuf, String>,
    /// The list scrolls to keep the cursor in view; off after the mouse wheel scrolled.
    pub follow: bool,
    /// Folders visited before / after the shown one (Alt+← / Alt+→).
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    /// Going back or forward: the move isn't recorded as a new visit.
    stepping: bool,
    /// A jump (space, go to, search, …): the folder left always counts as a visit.
    jumping: bool,
    /// When the shown folder was entered (passing through quickly isn't a visit).
    arrived: Instant,
    pub error: Option<String>,
    pub message: Option<(String, bool, Instant)>,
    pub quit: bool,
    /// Whether the terminal window has the focus (as the terminal reports it; one that
    /// doesn't report it always counts as focused). Without it everything is drawn dimmed.
    pub focused: bool,
    /// Quit once the running operation has stopped.
    quit_when_idle: bool,
    /// ... and stop what runs (else let it finish).
    quit_cancels: bool,
    /// Folders made in this session, newest last: the jump list offers them first.
    made: Vec<PathBuf>,
    pub hits: Hits,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    /// Last left click (time, row), for double clicks.
    last_click: Option<(Instant, usize)>,
    /// A scrollbar being dragged.
    pub(crate) dragging: Option<ScrollBar>,
    /// Shift+digit characters on this keyboard layout.
    shift_digits: Vec<char>,
    pub mode: Mode,
    worker: ops::Worker,
    /// New items, renames and moves on one drive: instant, so they don't wait behind a
    /// long copy (unless they touch what it touches).
    quick: ops::Worker,
    /// What the requests in each lane touch, oldest first (popped as each is done).
    lane_main: std::collections::VecDeque<Option<Vec<PathBuf>>>,
    lane_quick: std::collections::VecDeque<Option<Vec<PathBuf>>>,
    /// What the queued operations touch (both lanes), for the marks in the lists.
    busy_paths: HashSet<PathBuf>,
    /// Names the running batch is done with: no longer marked.
    busy_done: HashSet<String>,
    pub undo: Vec<Batch>,
    pub redo: Vec<Batch>,
    undo_path: Option<PathBuf>,
    /// Requests sent to the worker and not finished yet.
    pub pending: usize,
    pub progress: Option<ops::Progress>,
    /// When the running batch started (its label and total): for the time left.
    pub progress_clock: Option<((String, u64), Instant)>,
    /// The rename dialog's setups that ran, the last one last (kept in the session).
    pub rename_history: Vec<crate::rename::Setup>,
    /// Paths that appeared or changed, and since when (they flash).
    pub flash: HashMap<PathBuf, Instant>,
    /// The list's rows as last drawn (what a [`Turn`] fades out).
    pub list_shot: Vec<ratatui::text::Line<'static>>,
    /// The width of each of those rows' right columns (size, bar, date).
    pub list_fixed: Vec<usize>,
    /// Tab: the list that was active as last drawn (rows, right-column widths); it is
    /// drawn from this while it narrows into the other list.
    pub across_shot: Option<(Vec<ratatui::text::Line<'static>>, Vec<usize>)>,
    /// Into or out of a folder: the transition running.
    pub turn: Option<Turn>,
    /// A transition waiting for the new folder's listing: which way, from where, the old rows.
    turn_from: Option<(bool, PathBuf, Vec<ratatui::text::Line<'static>>)>,
    /// The folder `entries` were read from (None before the first listing).
    listed: Option<PathBuf>,
    watcher: Option<notify::RecommendedWatcher>,
    watch: bool,
    /// The config file ("don't ask again" writes to it).
    config_path: Option<PathBuf>,
    /// A file to open in quick edit once its folder is listed (`:config`).
    edit_when_listed: Option<PathBuf>,
    /// The config's previewers, for the preview worker.
    pub previewers: Arc<Vec<crate::previewers::Previewer>>,
    /// Counts listings: background checks of one stop when a newer one is there.
    listing_gen: Arc<std::sync::atomic::AtomicU64>,
    /// The files in the list that open as folders (archives, snapshots): drawn with a `/`,
    /// and what they open as when the name doesn't say ("snapshot", "zip").
    pub enterable: HashMap<PathBuf, Option<&'static str>>,
    /// Where the session is kept.
    session_path: Option<PathBuf>,
    /// The search's list of what's hidden was opened (stays so for the next searches).
    search_hidden_open: bool,
    reload_due: Option<Instant>,
    /// The shown folder's repository: its git status (None outside one, or without git).
    pub git: Option<Arc<crate::git::Status>>,
    /// A `git status` running; asked again meanwhile: run once more after it.
    git_busy: bool,
    git_again: bool,
    /// A folder being read in a worker, slower than `list_wait` (slow drives).
    pub loading: Option<Loading>,
    /// Where drive indexes are kept, and the drives (mount points) using one now.
    index_dir: Option<PathBuf>,
    indexed: Vec<PathBuf>,
    /// How long showing a folder waits for its listing before showing "reading…".
    pub list_wait: Duration,
    /// A file to open in $EDITOR (the main loop does it).
    pub edit: Option<PathBuf>,
    /// Items whose names to edit in $EDITOR (the main loop does it).
    pub rename_in_editor: Option<Vec<PathBuf>>,
    /// The config's key bindings.
    pub keymap: crate::keymap::Keymap,
    /// Labels that just changed, and when (see [`Lit`]).
    pub lit: Vec<(Lit, Instant)>,
    /// The last cursor step went up: when the focused item goes, the one above takes the
    /// focus (as a photo app goes on in the direction you were browsing).
    going_up: bool,
    /// Free and total bytes of the drive holding the shown folder: for which folder, when
    /// asked, the answer (read in a thread: a hung network mount doesn't stop the UI).
    /// The free space of the active list's drive [0] and of the other list's [1].
    free_here: [FreeHere; 2],
    free_asked: [Option<(PathBuf, Instant)>; 2],
    /// keys = "vim": typing into the quick filter after `/` (Enter keeps it, Esc clears).
    pub filtering: bool,
    /// keys = "vim": the first `g` of `gg`.
    g_pending: bool,
    /// The last weighty command (trash, move, …) and when: the keyboard guard.
    last_weighty: Option<(&'static str, Instant)>,
    /// When `` ` `` last opened or closed the jump list: a second one right after is a
    /// dead key's echo (US-International sends two), not a press.
    backtick_at: Option<Instant>,
    /// The jump list's key (`Config::jump_key`).
    pub jump_key: char,
    /// Which of the guard's remarks comes next.
    quip: usize,
    /// The command line (`:`): shown from the first `:` until Esc hides it.
    pub cmd: crate::command::CmdLine,
    pub cmd_shown: bool,
    /// A command to run with the terminal handed over, and where (the main loop does it).
    pub shell: Option<(String, PathBuf)>,
    /// Name to focus when the next operation finishes.
    focus_after: Option<PathBuf>,
    pub bookmarks: crate::bookmarks::Bookmarks,
    /// Every folder below home and the bookmarks, to find one by name (`folders.rs`).
    pub folder_index: crate::folders::FolderIndex,
    /// The folder index's matches for the jump list's filter (computed once per filter).
    pub(crate) found_cache: std::cell::RefCell<Option<(String, Vec<PathBuf>)>>,
    pub(crate) folders_path: Option<PathBuf>,
    /// A walk of the folder index running: set to stop it.
    pub(crate) folders_walk: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// When the folder index was last checked for being stale.
    folders_checked: Option<Instant>,
    /// Removable drives mounted now (from the drives watcher).
    pub drives: Vec<crate::drives::Drive>,
    /// The first list of drives came (later ones say what was plugged in).
    drives_seen: bool,
    /// Eject this drive when the running operations are done.
    eject_after: Option<PathBuf>,
    /// Long lines wrap in the preview and in quick edit (Alt+Z, for this session).
    pub wrap: bool,
    preview_tx: Sender<crate::preview::Job>,
    /// What was last asked of the preview worker (path, mtime, pixel size).
    preview_asked: Option<PreviewKey>,
    pub preview: Option<Arc<crate::preview::Preview>>,
    /// How far the preview text is scrolled, for the file it was scrolled in.
    /// How far the preview text is scrolled: the first line shown and, wrapping, how many
    /// of its rows are above the view.
    pub preview_scroll: Option<(PathBuf, usize, usize)>,
    /// Reading a file: the preview is wide and ↑↓ scroll it (→ on a file, ← back).
    pub reading: bool,
    /// `/` while reading: what is looked for in the text.
    pub read_find: Option<ReadFind>,
    /// Two panels: the other list (the target), where M and C send things.
    pub panel: Option<Panel>,
    /// The shown folder is inside this archive (a virtual folder).
    pub archive: Option<PathBuf>,
    /// The shown "folder" is this collection (a list of real paths, `collection.rs`).
    pub collection: Option<PathBuf>,
    /// Where the collection shown was opened from: ← goes back there.
    pub(crate) collection_from: Option<PathBuf>,
    /// The next folder shown starts on its top row, not where you were in it (picked in
    /// the jump list: why that row had the focus is long forgotten).
    pub(crate) from_top: bool,
    /// Where collections are made.
    pub(crate) collections_dir: Option<PathBuf>,
    /// Moves sent from the collection shown (collection, the label, the items): their rows
    /// leave it once moved.
    pub(crate) uncollecting: Vec<(PathBuf, String, Vec<PathBuf>)>,
    /// Copies under way out of the collection shown: (collection, label, sources).
    pub(crate) recollecting: Vec<(PathBuf, String, Vec<PathBuf>)>,
    /// The journal of operations (`:journal` reads it).
    pub(crate) journal_path: Option<PathBuf>,
    /// With two panels: the active list is the left one. Kept when they close: they open
    /// on the same sides again.
    pub active_left: bool,
    /// Eases the panels into place when the layout changes (`ui/layout.rs`).
    pub anim: crate::ui::layout::Animator,
    /// The other list's folder when two panels were closed (they open there again).
    last_panel: Option<PathBuf>,
    /// What the compare view lists (`f`), as last chosen.
    compare_show: Show,
    /// A search set aside while renaming one of its hits (it comes back after).
    pub parked_search: Option<Box<crate::search::Search>>,
    /// The duplicate index's worker (None: `duplicates = false`).
    pub(crate) dupes: Option<Sender<crate::dupes::Job>>,
    /// The previewed file's copies elsewhere, once the worker found them (same content).
    pub copies: Option<(PathBuf, Vec<PathBuf>)>,
    /// Files the duplicate index found a copy of (marked in the list).
    pub has_copies: std::collections::HashSet<PathBuf>,
    /// Two panels: for which folders (and how many rows each) their files were made known
    /// to the duplicate index.
    pub across_asked: Option<(PathBuf, PathBuf, usize, usize)>,
    /// The jump list while F7 asks for a new folder's name.
    pub(crate) jump_parked: Option<Box<History>>,
    /// F1 in a mode: the mode (and whether the command row showed) while the command panel
    /// shows its keys; Esc brings it back.
    pub(crate) mode_parked: Option<(Box<Mode>, bool)>,
    /// What the command panel shows first for the parked mode.
    pub(crate) mode_help: Option<ModeHelp>,
    /// Asked for a preview that hasn't come yet.
    pub preview_waiting: bool,
    /// Since when (for how long the picture before may stay, see [`App::picture_before`]).
    pub preview_waiting_since: std::time::Instant,
    /// The folder whose stats were last asked of the size scanner.
    stats_asked: Option<PathBuf>,
    /// The preview panel in pixels (images are scaled to it).
    pub preview_px: (u32, u32),
    /// The terminal's image protocol (None: no images, e.g. in tests).
    pub picker: Option<ratatui_image::picker::Picker>,
    pub image_mode: ImageMode,
    /// Encoded images for ratatui-image, most recent last.
    pub images: Vec<(PathBuf, ratatui_image::protocol::StatefulProtocol)>,
    /// Where this frame wants a directly placed image (kitty without placeholders).
    pub image_slot: Option<(PathBuf, Rect)>,
    pub sizes: crate::sizes::Sizes,
    /// Kept alive: on Linux the clipboard content belongs to this process.
    clipboard: Option<arboard::Clipboard>,
    /// What quick edit copied last (used when there's no system clipboard, and in tests).
    edit_clip: String,
    /// Re-sort by size once new totals came in (throttled).
    resort_due: Option<Instant>,
}

pub const FLASH: Duration = Duration::from_millis(1600);

impl App {
    pub fn new(cfg: Config, start: PathBuf, env: Env) -> App {
        let (tx, rx) = std::sync::mpsc::channel();
        let wtx = tx.clone();
        let worker = ops::Worker::spawn(env.trash.clone(), ops::Journal::at(env.journal.clone()), move |e| {
            let _ = wtx.send(Msg::Ops(e));
        });
        let qtx = tx.clone();
        let quick = ops::Worker::spawn(env.trash.clone(), ops::Journal::at(env.journal.clone()), move |e| {
            let _ = qtx.send(Msg::QuickOps(e));
        });
        let mut app = App {
            mode: Mode::Normal,
            worker,
            quick,
            lane_main: Default::default(),
            lane_quick: Default::default(),
            busy_paths: HashSet::new(),
            busy_done: HashSet::new(),
            undo: ops::load_undo(env.undo.as_deref()),
            redo: Vec::new(),
            undo_path: env.undo.clone(),
            pending: 0,
            progress: None,
            progress_clock: None,
            rename_history: Vec::new(),
            flash: HashMap::new(),
            list_shot: Vec::new(),
            list_fixed: Vec::new(),
            across_shot: None,
            turn: None,
            turn_from: None,
            preview_scroll: None,
            reading: false,
            read_find: None,
            panel: None,
            archive: None,
            active_left: true,
            anim: Default::default(),
            last_panel: None,
            compare_show: Show::default(),
            back: Vec::new(),
            forward: Vec::new(),
            stepping: false,
            jumping: false,
            arrived: Instant::now(),
            parked_search: None,
            jump_parked: None,
            collection: None,
            collection_from: None,
            from_top: false,
            collections_dir: env.collections.clone(),
            uncollecting: Vec::new(),
            recollecting: Vec::new(),
            journal_path: env.journal.clone(),
            dupes: cfg.duplicates.then(|| {
                let dtx = tx.clone();
                crate::dupes::spawn(env.hashes.clone(), move |p, c| {
                    let _ = dtx.send(Msg::Copies(p, c));
                })
            }),
            copies: None,
            has_copies: Default::default(),
            across_asked: None,
            mode_parked: None,
            mode_help: None,
            listed: None,
            watcher: None,
            watch: env.watch,
            config_path: env.config.clone(),
            edit_when_listed: None,
            enterable: HashMap::new(),
            previewers: Arc::new(cfg.previewers.clone()),
            listing_gen: Arc::default(),
            session_path: env.session.clone(),
            folder_index: Default::default(),
            found_cache: Default::default(),
            folders_path: env.folders.clone(),
            folders_walk: None,
            folders_checked: None,
            search_hidden_open: false,
            reload_due: None,
            git: None,
            git_busy: false,
            git_again: false,
            loading: None,
            index_dir: env.index_dir.clone(),
            indexed: Vec::new(),
            // tests: wait, so a busy machine doesn't make them flaky
            list_wait: if cfg!(test) { Duration::from_secs(10) } else { LIST_WAIT },
            edit: None,
            rename_in_editor: None,
            lit: Vec::new(),
            going_up: false,
            free_here: Default::default(),
            free_asked: [None, None],
            keymap: crate::keymap::Keymap::new(&cfg.bindings, &cfg.unbind, cfg.vim_keys(), cfg.direct_keys()),
            filtering: false,
            g_pending: false,
            last_weighty: None,
            backtick_at: None,
            jump_key: cfg.jump_key(),
            quip: 0,
            cmd: Default::default(),
            cmd_shown: false,
            shell: None,
            focus_after: None,
            bookmarks: crate::bookmarks::Bookmarks::load(env.bookmarks.clone()),
            drives: Vec::new(),
            drives_seen: false,
            eject_after: None,
            wrap: cfg.wrap,
            preview_tx: {
                let ptx = tx.clone();
                crate::preview::spawn(move |p: Arc<crate::preview::Preview>| {
                    let _ = ptx.send(Msg::Preview(p));
                })
            },
            sizes: {
                let stx = tx.clone();
                crate::sizes::Sizes::start(cfg.folder_sizes, cfg.scan_network, env.sizes.clone(), move || {
                    let _ = stx.send(Msg::Sizes);
                })
            },
            resort_due: None,
            clipboard: None,
            edit_clip: String::new(),
            preview_asked: None,
            preview: None,
            preview_waiting: false,
            preview_waiting_since: std::time::Instant::now(),
            stats_asked: None,
            preview_px: (0, 0),
            picker: None,
            image_mode: ImageMode::None,
            images: Vec::new(),
            image_slot: None,
            show_hidden: cfg.show_hidden,
            shift_digits: cfg.shift_digits(),
            cfg,
            cwd: start.clone(),
            entries: Vec::new(),
            view: Vec::new(),
            last_view: Vec::new(),
            matches: Vec::new(),
            cursor: 0,
            offset: 0,
            filter: String::new(),
            selection: BTreeSet::new(),
            anchor: None,
            sort: Sort::default(),
            remembered: HashMap::new(),
            follow: true,
            error: None,
            message: None,
            quit: false,
            focused: true,
            quit_when_idle: false,
            quit_cancels: false,
            made: Vec::new(),
            hits: Hits::default(),
            tx,
            rx,
            last_click: None,
            dragging: None,
        };
        app.restore_session();
        // the unpinned spaces, read once into the bookmarks, go into the history (oldest end)
        for p in std::mem::take(&mut app.bookmarks.from_spaces).into_iter().rev() {
            if !app.back.contains(&p) {
                app.back.insert(0, p);
            }
        }
        // started where it was left: that isn't a step back
        app.back.retain(|p| *p != start);
        app.load_dir(&start, None);
        if app.panel.is_some() {
            app.refresh_panel();
        }
        app
    }

    /// The session as left last time (before the first listing).
    fn restore_session(&mut self) {
        let s = crate::session::Session::load(self.session_path.as_deref());
        if let Some(v) = s.show_hidden {
            self.show_hidden = v;
        }
        if let Some(v) = s.sort {
            self.sort = v;
        }
        if let Some(v) = s.wrap {
            self.wrap = v;
        }
        self.search_hidden_open = s.search_hidden_open;
        self.last_panel = s.last_panel;
        if let Some(l) = s.last_active_left {
            self.active_left = l;
        }
        if let Some(v) = s.compare_show.as_deref().and_then(Show::from_key) {
            self.compare_show = v;
        }
        // (sessions from before the counts: each command once, in the order run)
        if s.command_runs.is_empty() {
            for (i, n) in s.commands.iter().enumerate() {
                self.cmd.ran(n, i as u64);
            }
        } else {
            self.cmd.runs = s.command_runs;
        }
        self.cmd.used = s.commands;
        self.cmd.history = s.command_history;
        self.rename_history = s.rename_history;
        let mut history = s.history;
        history.truncate(HISTORY);
        self.back = history;
        if let Some(p) = s.panel.filter(|p| p.dir.is_dir()) {
            self.active_left = p.active_left;
            self.panel = Some(Panel { filter: p.filter, back: p.back, forward: p.forward, ..Panel::at(&p.dir) });
        }
    }

    /// Keep the session for next time (on quit).
    pub fn save_session(&self) {
        let Some(f) = &self.session_path else { return };
        // the history ends where lazyfile was left
        let mut history: Vec<PathBuf> = self.back.iter().filter(|p| **p != self.cwd).cloned().collect();
        history.push(self.cwd.clone());
        // other lazyfiles may have saved since this one started: their folders are kept,
        // this one's come after (newer), none twice
        let saved = crate::session::Session::load(Some(f));
        let mut merged: Vec<PathBuf> = saved.history.into_iter().filter(|p| !history.contains(p)).collect();
        merged.append(&mut history);
        let mut history = merged;
        let skip = history.len().saturating_sub(HISTORY);
        // the command line's history too: the others' lines first, this one's after
        let mut commands: Vec<String> = saved.command_history.into_iter().filter(|c| !self.cmd.history.contains(c)).collect();
        commands.extend(self.cmd.history.iter().cloned());
        // the counts: another lazyfile's newer or larger ones win, none lost
        let mut runs = saved.command_runs;
        for u in &self.cmd.runs {
            match runs.iter_mut().find(|r| r.name == u.name) {
                Some(r) => {
                    r.count = r.count.max(u.count);
                    r.last = r.last.max(u.last);
                }
                None => runs.push(u.clone()),
            }
        }
        // and the rename setups, the same way
        let mut renames: Vec<crate::rename::Setup> = saved.rename_history.into_iter().filter(|r| !self.rename_history.contains(r)).collect();
        renames.extend(self.rename_history.iter().cloned());
        let s = crate::session::Session {
            show_hidden: Some(self.show_hidden),
            sort: Some(self.sort),
            wrap: Some(self.wrap),
            history: history.split_off(skip),
            search_hidden_open: self.search_hidden_open,
            panel: self.panel.as_ref().map(|p| crate::session::PanelState { dir: p.dir.clone(), filter: p.filter.clone(), back: p.back.clone(), forward: p.forward.clone(), active_left: self.active_left }),
            last_panel: self.panel.as_ref().map(|p| p.dir.clone()).or_else(|| self.last_panel.clone()),
            last_active_left: Some(self.active_left),
            compare_show: Some(self.compare_show.key().to_string()),
            commands: self.cmd.used.clone(),
            command_runs: runs,
            command_history: commands.split_off(commands.len().saturating_sub(crate::command::HISTORY_KEPT)),
            rename_history: renames.split_off(renames.len().saturating_sub(crate::rename::SETUPS_KEPT)),
        };
        let _ = s.save(f);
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
                self.selection.insert(p.clone());
                // selected inside a selected folder (or a folder holding selected items):
                // said, since every action takes the whole folder
                let name = |q: &Path| q.file_name().unwrap_or_default().to_string_lossy().into_owned();
                if let Some(outer) = self.selected_through(&p) {
                    let outer = name(outer);
                    self.info(format!("{} is inside {outer}, which is selected too: actions take all of {outer}", name(&p)));
                } else if self.has_selection_below(&p) {
                    let n = self.selection.iter().filter(|q| **q != p && q.starts_with(&p)).count();
                    self.info(format!("{} holds {n} selected item{}: actions take all of {}", name(&p), if n == 1 { "" } else { "s" }, name(&p)));
                }
            }
        }
    }

    /// The selected folder `p` is inside (not `p` itself), if any.
    pub fn selected_through(&self, p: &Path) -> Option<&Path> {
        p.ancestors().skip(1).find_map(|a| self.selection.get(a)).map(PathBuf::as_path)
    }

    /// Two of `paths` where one is inside the other (the inner one, the outer one).
    pub fn nested(paths: &[PathBuf]) -> Option<(&PathBuf, &PathBuf)> {
        paths.iter().find_map(|p| paths.iter().find(|q| *q != p && p.starts_with(q)).map(|q| (p, q)))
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

    /// The rows shown here (the filter's matches, if one is typed) swap: selected ones
    /// unselected, the others selected. What's selected in other folders stays.
    pub fn invert_selection(&mut self) {
        let rows: Vec<PathBuf> =
            (0..self.view.len()).filter(|&r| self.filter.is_empty() || self.is_match(r)).filter_map(|r| self.row(r).map(|e| e.path.clone())).collect();
        let (mut on, mut off) = (0, 0);
        for p in rows {
            if self.selection.remove(&p) {
                off += 1;
            } else {
                self.selection.insert(p);
                on += 1;
            }
        }
        let elsewhere = if self.selection_elsewhere() { " (the selection in other folders stays)" } else { "" };
        self.info(format!("Inverted: {on} selected, {off} unselected{elsewhere}"));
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

}

/// "~/x" → home/x.
pub fn expand_tilde(s: &str) -> PathBuf {
    if let (Some(rest), Some(h)) = (s.strip_prefix('~'), dirs::home_dir()) {
        return h.join(rest.trim_start_matches('/'));
    }
    PathBuf::from(s)
}

/// Complete the last part of a typed path to the longest common prefix of the matches.
pub fn complete_path(typed: &str) -> Option<String> {
    let (dir_part, prefix) = match typed.rfind('/') {
        Some(i) => (&typed[..=i], &typed[i + 1..]),
        None => ("", typed),
    };
    let dir = expand_tilde(if dir_part.is_empty() { "." } else { dir_part });
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.to_lowercase().starts_with(&prefix.to_lowercase()))
        .collect();
    names.sort();
    let first = names.first()?.clone();
    if names.len() == 1 {
        return Some(format!("{dir_part}{first}/"));
    }
    let common: String = first
        .chars()
        .enumerate()
        .take_while(|(i, c)| names.iter().all(|n| n.chars().nth(*i).map(|x| x.to_lowercase().eq(c.to_lowercase())).unwrap_or(false)))
        .map(|(_, c)| c)
        .collect();
    (common.len() > prefix.len() || common != prefix).then(|| format!("{dir_part}{common}"))
}

#[cfg(test)]
pub mod tests;
