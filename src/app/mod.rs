//! App state and input handling.
use crate::config::Config;
use crate::filter;
use crate::input::TextInput;
use crate::listing::{self, Entry, Sort};
use crate::ops::{self, Batch, Conflict, DoneKind, Request, TrashBin};
use crate::spaces::{PinState, Spaces};
use std::sync::Arc;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

mod history;
mod mouse;
mod panels;

/// Messages from background workers to the UI thread.
pub enum Msg {
    /// Something changed in a watched folder.
    FsChanged(PathBuf),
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
    pub spaces: Option<PathBuf>,
    pub sizes: Option<PathBuf>,
    /// Where drive indexes are kept (one file per file system).
    pub index_dir: Option<PathBuf>,
    /// Watch the shown folder for changes.
    pub watch: bool,
    /// The config file ("don't ask again" writes to it).
    pub config: Option<PathBuf>,
    /// The session (toggles, history, two panels) between runs.
    pub session: Option<PathBuf>,
}

impl Env {
    pub fn system() -> Env {
        Env { trash: Arc::new(ops::SystemTrash), journal: ops::Journal::default_path(), undo: ops::undo_path(), spaces: Spaces::default_path(), sizes: crate::sizes::Sizes::default_cache(), index_dir: dirs::cache_dir().map(|d| d.join("lazyfile").join("index")), watch: true, config: Some(crate::config::path()), session: crate::session::Session::default_path() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    NewFolder,
    NewFile,
    Rename,
    GoTo,
    /// Shift+F5: a copy beside the focused item, under the name typed.
    Duplicate,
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
    /// Renaming several items.
    MultiRename(crate::rename::Dialog),
    /// Searching below the shown folder.
    Search(Box<crate::search::Search>),
    /// Tab: pick a space. `then` is a pending m (move) or c (copy) waiting for a digit.
    Spaces { cursor: usize, then: Option<char> },
    /// Quick edit of a text file in the preview.
    Edit(Box<crate::editor::Editor>),
    /// Alt+↓: the folders visited, newest first, in the panel column; typing filters,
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
    pub opts: crate::compare::Options,
    /// None while comparing.
    pub outcome: Option<crate::compare::Outcome>,
    /// Which states are listed (the same ones are not, at first).
    pub show: Show,
    /// The rows listed: indices into the outcome's rows.
    pub view: Vec<usize>,
    pub cursor: usize,
    pub offset: usize,
    /// Which run the arriving outcome belongs to.
    pub generation: u64,
    /// Items looked at so far (progress), and a way to stop the run.
    pub seen: Arc<std::sync::atomic::AtomicU64>,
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
    /// List the rows whose state is shown; keep the cursor on its row if it still is.
    pub fn refilter(&mut self) {
        let at = self.focused().map(|r| r.rel.clone());
        self.view = match &self.outcome {
            Some(o) => (0..o.rows.len()).filter(|&i| self.show.lists(&o.rows[i])).collect(),
            None => Vec::new(),
        };
        let rows = self.outcome.as_ref().map(|o| &o.rows);
        self.cursor = at.and_then(|a| self.view.iter().position(|&i| rows.is_some_and(|r| r[i].rel == a))).unwrap_or(0).min(self.view.len().saturating_sub(1));
    }

    pub fn focused(&self) -> Option<&crate::compare::Row> {
        let o = self.outcome.as_ref()?;
        self.view.get(self.cursor).map(|&i| &o.rows[i])
    }

    /// The two sides swapped: folders, rows mirrored, the differences worked out again.
    pub fn swap(&mut self) {
        use crate::compare::State;
        std::mem::swap(&mut self.left, &mut self.right);
        self.dirs.values_mut().for_each(|d| *d = d.mirrored());
        for r in self.outcome.iter_mut().flat_map(|o| o.rows.iter_mut()) {
            std::mem::swap(&mut r.left, &mut r.right);
            r.state = match r.state {
                State::Left => State::Right,
                State::Right => State::Left,
                s => s,
            };
        }
        self.forget_diffs();
        self.diff_scroll = 0;
    }

    /// Which way a row goes: as set by hand, else as proposed.
    pub fn dir(&self, r: &crate::compare::Row) -> crate::compare::Dir {
        self.dirs.get(&r.rel).copied().filter(|d| r.allows(*d)).unwrap_or_else(|| r.proposed())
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
        for r in rows {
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
        for r in self.to_sync() {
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
        for r in self.outcome.iter().flat_map(|o| &o.rows) {
            match (r.left.is_some(), r.right.is_some(), r.state) {
                (_, _, State::Same) => t.same += 1,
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
}

impl Show {
    pub fn next(self) -> Show {
        match self {
            Show::ChangedNew => Show::All,
            Show::All => Show::Changed,
            Show::Changed => Show::ChangedNew,
        }
    }

    /// As kept in the session.
    pub fn key(self) -> &'static str {
        match self {
            Show::Changed => "changed",
            Show::ChangedNew => "changed_new",
            Show::All => "all",
        }
    }

    pub fn from_key(k: &str) -> Option<Show> {
        [Show::Changed, Show::ChangedNew, Show::All].into_iter().find(|s| s.key() == k)
    }

    pub fn label(self) -> &'static str {
        match self {
            Show::Changed => "changed",
            Show::ChangedNew => "changed + new",
            Show::All => "all",
        }
    }

    pub fn lists(self, r: &crate::compare::Row) -> bool {
        let same = r.state == crate::compare::State::Same;
        match self {
            Show::All => true,
            Show::ChangedNew => !same,
            Show::Changed => !same && r.left.is_some() && r.right.is_some(),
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
}

/// The history list (Alt+↓), also picking a target for M/C.
pub struct History {
    pub cursor: usize,
    pub filter: String,
    /// M/C with nothing to bring here: where the items go, moved (true) or copied; you
    /// come back where you were.
    pub send: Option<bool>,
    /// Taken when opened (the list shows each folder as the cursor moves): where you
    /// were first, then the history.
    pub items: Vec<PathBuf>,
    pub origin: PathBuf,
    /// What M/C sends (taken when opened: the list changes underneath).
    pub sources: Vec<PathBuf>,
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

/// Screen areas of the last frame, for the mouse.
#[derive(Default)]
pub struct Hits {
    pub list: Rect,
    /// The rows of the list of commands (a click runs one).
    pub commands: Vec<(Rect, &'static str)>,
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
    /// (row rect, folder) in the path panel.
    /// Folder rows of the selection panel.
    pub folders: Vec<(Rect, PathBuf)>,
    /// (row rect, slot) of the spaces panel.
    pub spaces: Vec<(Rect, usize)>,
    /// Rows of the Drives section: (row, drive index).
    pub drives: Vec<(Rect, usize)>,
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

/// A file flying from the list into a space (moved there with Shift+digit).
pub struct Flight {
    pub label: String,
    /// Copied, not moved (drawn in another color).
    pub copy: bool,
    /// Where it starts: the focused row.
    pub from: (u16, u16),
    /// The space it lands in.
    pub slot: usize,
    pub start: Instant,
}

/// How long the flight takes, and the landing glow after it.
pub const FLIGHT: Duration = Duration::from_millis(420);
pub const LANDING: Duration = Duration::from_millis(500);
/// Whether the history list's filter matches `p`: its short form (~/…) or its full
/// path (home itself is just "~" in short).
fn history_match(p: &Path, f: &str) -> bool {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    filter::matches(&format!("{}{name}/", history_parent(p)), f).is_some() || filter::matches(&p.to_string_lossy(), f).is_some()
}

/// Where a history row's folder is, as shown: `~/dev/` (ends in `/`).
/// Whether what's typed in the history list is a path (`..`, `~/x`, `/mnt`, `a/b`), not a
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
    p.is_dir() || crate::archive::split(p).is_some_and(|(a, inner)| inner.is_empty() || crate::archive::index(&a).is_ok_and(|l| crate::archive::children(&l, &inner).is_some()))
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
    e.kind == crate::theme::Kind::Archive || ZIPS.contains(&ext.as_str()) || ext == "json"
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

fn is_archive(e: &Entry) -> bool {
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
/// How long a new space's row pulses.
pub const BORN: Duration = Duration::from_millis(1800);
/// The last free-space reading: the folder, and its drive's (free, total) bytes.
type FreeHere = Arc<std::sync::Mutex<Option<(PathBuf, Option<(u64, u64)>)>>>;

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
/// How long the two panels' divider slides.
pub const SLIDE: Duration = Duration::from_millis(150);

/// A change of folder being shown: the old list's rows (fading out) and which way the
/// new one comes in (deeper: from the right).
pub struct Turn {
    pub start: Instant,
    pub deeper: bool,
    pub old: Vec<ratatui::text::Line<'static>>,
}

/// What the two panels' layout is sliding from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slide {
    /// Opening: from one panel.
    Open,
    /// The wide list moving to the other column (Tab, or Ctrl+arrows changing sides).
    Across,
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
    pub help: bool,
    pub quit: bool,
    /// Quit once the running operation has stopped.
    quit_when_idle: bool,
    /// ... and stop what runs (else let it finish).
    quit_cancels: bool,
    /// Folders made in this session, newest last: the history list offers them first.
    made: Vec<PathBuf>,
    pub hits: Hits,
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    /// Last left click (time, row), for double clicks.
    last_click: Option<(Instant, usize)>,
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
    pub undo: Vec<Batch>,
    pub redo: Vec<Batch>,
    undo_path: Option<PathBuf>,
    /// Requests sent to the worker and not finished yet.
    pub pending: usize,
    pub progress: Option<ops::Progress>,
    /// Paths that appeared or changed, and since when (they flash).
    pub flash: HashMap<PathBuf, Instant>,
    /// Files flying into spaces.
    pub flights: Vec<Flight>,
    /// The list's rows as last drawn (what a [`Turn`] fades out).
    pub list_shot: Vec<ratatui::text::Line<'static>>,
    /// Into or out of a folder: the transition running.
    pub turn: Option<Turn>,
    /// A transition waiting for the new folder's listing: which way, the old rows.
    turn_from: Option<(bool, Vec<ratatui::text::Line<'static>>)>,
    /// A space that just came to be (a new folder, a folder moved into): its number and
    /// since when; its row pulses so it's noticed.
    pub space_born: Option<(usize, Instant)>,
    /// The folder `entries` were read from (None before the first listing).
    listed: Option<PathBuf>,
    watcher: Option<notify::RecommendedWatcher>,
    watch: bool,
    /// The config file ("don't ask again" writes to it).
    config_path: Option<PathBuf>,
    /// A file to open in quick edit once its folder is listed (`:config`).
    edit_when_listed: Option<PathBuf>,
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
    free_here: FreeHere,
    free_asked: Option<(PathBuf, Instant)>,
    /// keys = "vim": typing into the quick filter after `/` (Enter keeps it, Esc clears).
    pub filtering: bool,
    /// keys = "vim": the first `g` of `gg`.
    g_pending: bool,
    /// The last weighty command (trash, move, …) and when: the keyboard guard.
    last_weighty: Option<(&'static str, Instant)>,
    /// Which of the guard's remarks comes next.
    quip: usize,
    /// The command line (`:`): shown from the first `:` until Esc hides it.
    pub cmd: crate::command::CmdLine,
    pub cmd_shown: bool,
    /// A command to run with the terminal handed over, and where (the main loop does it).
    pub shell: Option<(String, PathBuf)>,
    /// Name to focus when the next operation finishes.
    focus_after: Option<PathBuf>,
    pub spaces: Spaces,
    /// Removable drives mounted now (from the drives watcher).
    pub drives: Vec<crate::drives::Drive>,
    /// The number each drive had (by mount point), so a stick plugged in again gets it back.
    drive_memory: HashMap<PathBuf, usize>,
    /// Eject this drive when the running operations are done.
    eject_after: Option<PathBuf>,
    /// Long lines wrap in the preview and in quick edit (Alt+Z, for this session).
    pub wrap: bool,
    /// Folder to make a space when the next operation finishes.
    touch_after: Option<PathBuf>,
    preview_tx: Sender<crate::preview::Job>,
    /// What was last asked of the preview worker (path, mtime, pixel size).
    preview_asked: Option<PreviewKey>,
    pub preview: Option<Arc<crate::preview::Preview>>,
    /// How far the preview text is scrolled, for the file it was scrolled in.
    pub preview_scroll: Option<(PathBuf, usize)>,
    /// Reading a file: the preview is wide and ↑↓ scroll it (→ on a file, ← back).
    pub reading: bool,
    /// Two panels: the other list (the target), where M and C send things.
    pub panel: Option<Panel>,
    /// The shown folder is inside this archive (a virtual folder).
    pub archive: Option<PathBuf>,
    /// With two panels: the active list is the left one.
    pub active_left: bool,
    /// The layout sliding into place (since when, from what).
    pub slide: Option<(Instant, Slide)>,
    /// The other list's folder when two panels were closed (they open there again).
    last_panel: Option<PathBuf>,
    /// What the compare view lists (`f`), as last chosen.
    compare_show: Show,
    /// A search set aside while renaming one of its hits (it comes back after).
    pub parked_search: Option<Box<crate::search::Search>>,
    /// Asked for a preview that hasn't come yet.
    pub preview_waiting: bool,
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
            undo: ops::load_undo(env.undo.as_deref()),
            redo: Vec::new(),
            undo_path: env.undo.clone(),
            pending: 0,
            progress: None,
            flash: HashMap::new(),
            flights: Vec::new(),
            list_shot: Vec::new(),
            turn: None,
            turn_from: None,
            space_born: None,
            preview_scroll: None,
            reading: false,
            panel: None,
            archive: None,
            active_left: true,
            slide: None,
            last_panel: None,
            compare_show: Show::default(),
            back: Vec::new(),
            forward: Vec::new(),
            stepping: false,
            jumping: false,
            arrived: Instant::now(),
            parked_search: None,
            listed: None,
            watcher: None,
            watch: env.watch,
            config_path: env.config.clone(),
            edit_when_listed: None,
            enterable: HashMap::new(),
            listing_gen: Arc::default(),
            session_path: env.session.clone(),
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
            free_asked: None,
            keymap: crate::keymap::Keymap::new(&cfg.bindings, &cfg.unbind, cfg.vim_keys()),
            filtering: false,
            g_pending: false,
            last_weighty: None,
            quip: 0,
            cmd: Default::default(),
            cmd_shown: false,
            shell: None,
            focus_after: None,
            spaces: Spaces::load(env.spaces.clone(), cfg.spaces_recent),
            drives: Vec::new(),
            drive_memory: HashMap::new(),
            eject_after: None,
            wrap: cfg.wrap,
            touch_after: None,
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
            help: false,
            quit: false,
            quit_when_idle: false,
            quit_cancels: false,
            made: Vec::new(),
            hits: Hits::default(),
            tx,
            rx,
            last_click: None,
        };
        app.restore_session();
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
        if let Some(v) = s.compare_show.as_deref().and_then(Show::from_key) {
            self.compare_show = v;
        }
        self.cmd.used = s.commands;
        self.cmd.history = s.command_history;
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
        let s = crate::session::Session {
            show_hidden: Some(self.show_hidden),
            sort: Some(self.sort),
            wrap: Some(self.wrap),
            history: history.split_off(skip),
            search_hidden_open: self.search_hidden_open,
            panel: self.panel.as_ref().map(|p| crate::session::PanelState { dir: p.dir.clone(), filter: p.filter.clone(), back: p.back.clone(), forward: p.forward.clone(), active_left: self.active_left }),
            last_panel: self.panel.as_ref().map(|p| p.dir.clone()).or_else(|| self.last_panel.clone()),
            compare_show: Some(self.compare_show.key().to_string()),
            commands: self.cmd.used.clone(),
            command_history: commands.split_off(commands.len().saturating_sub(crate::command::HISTORY_KEPT)),
        };
        let _ = s.save(f);
    }

    // ----- folder contents -----

    /// Drives that get an index (config `index`): plugged in, their index is used; gone,
    /// it is saved.
    fn attach_indexes(&mut self) {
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
            self.turn_from = Some((!self.cwd.starts_with(dir), std::mem::take(&mut self.list_shot)));
        }
        self.cwd = dir.to_path_buf();
        self.archive = if dir.is_dir() { None } else { crate::archive::split(dir).map(|(a, _)| a) };
        if changed {
            self.follow = true;
            self.filter.clear();
            self.filtering = false;
            self.offset = 0;
            self.cursor = 0;
            self.anchor = None;
        }
        let focus = focus.map(|s| s.to_string()).or_else(|| self.remembered.get(dir).cloned());
        self.spaces.visit(dir);
        if self.archive.is_some() {
            // nothing to watch inside an archive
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
    }

    /// A slow listing arrived: show it if that folder is still the one wanted.
    fn finish_loading(&mut self, dir: &Path) {
        let Some(l) = self.loading.take_if(|l| l.dir == dir) else { return };
        match l.rx.try_recv() {
            Ok(r) if self.cwd == dir => self.listed_now(dir, r, l.focus.as_deref()),
            Ok(_) => {}
            Err(_) => self.loading = Some(l),
        }
    }

    /// Show the listing of `dir` (the shown folder).
    fn listed_now(&mut self, dir: &Path, listing: std::io::Result<Vec<Entry>>, focus: Option<&str>) {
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
                            let found = maybe.iter().take_while(|_| wanted()).filter(|e| is_archive(e)).map(|e| (e.path.clone(), opens_as(e))).collect();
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
        if let Some((deeper, old)) = self.turn_from.take() {
            self.turn = Some(Turn { start: Instant::now(), deeper, old });
        }
    }

    /// How long a transition takes.
    pub fn turn_len(&self) -> Duration {
        Duration::from_millis(self.cfg.transition_ms.max(1))
    }

    /// The shown folder's git status, in a worker (one at a time: asked while one runs,
    /// it runs again after).
    fn ask_git(&mut self) {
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

    fn watch_dir(&mut self) {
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
        let focus = self.focused().map(|e| e.name.clone());
        let cwd = self.cwd.clone();
        self.load_dir(&cwd, focus.as_deref());
        self.refresh_panel();
    }

    /// Sort, apply hidden-file setting and filter; put the cursor on `focus` if given.
    pub fn rebuild(&mut self, focus: Option<&str>) {
        let focus = focus.map(|s| s.to_string()).or_else(|| self.focused().map(|e| e.name.clone()));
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
        self.cursor = match found {
            Some(r) => r,
            None if focus.is_some() && self.going_up => self.cursor.saturating_sub(1),
            None => self.cursor,
        };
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

    /// Right: into the focused folder, or read the focused file in a wide preview
    /// (never opens a file).
    pub fn go_right(&mut self) {
        match self.focused() {
            Some(e) if e.is_dir || is_archive(e) => self.open_focused(),
            Some(_) => self.reading = true,
            None => {}
        }
    }

    /// Enter: into a folder or an archive; a file opens with its app (one inside an
    /// archive unpacked to a temporary file first).
    pub fn open_focused(&mut self) {
        let Some(e) = self.focused().cloned() else { return };
        if e.is_dir || is_archive(&e) {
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
        // spaces may have taken a drive's number
        self.number_drives();
        if let Mode::MultiRename(d) = &mut self.mode {
            d.poll();
        }
        self.flights.retain(|f| f.start.elapsed() < FLIGHT + LANDING);
        if self.space_born.is_some_and(|(_, t)| t.elapsed() >= BORN) {
            self.space_born = None;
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
    fn restart_search(&mut self) {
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
    fn search_folder_for(&mut self, facet: Facet) {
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

    fn on_search_key(&mut self, k: KeyEvent) {
        if self.reading && self.on_reading_key(k) {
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
            KeyCode::Char(c) if !s.in_grep && c.is_ascii_uppercase() && !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
                let hit = s.focused();
                s.cancel();
                self.mode = Mode::Normal;
                if let Some(p) = hit.filter(|_| c != 'Q') {
                    self.go_to_item(&p);
                }
                self.on_list_key(k);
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
        match self.preview_scroll.as_ref().filter(|(p, _)| p == path) {
            Some(s) => s.1,
            // a content search hit: start a few lines above the match
            None => self.grep_line(path).map_or(0, |l| self.shown_line(path, l.saturating_sub(1) as usize).saturating_sub(3)),
        }
    }

    /// Where source line `src` of `path` is in its preview (Markdown is rendered: lines
    /// join), and back.
    pub fn shown_line(&self, path: &Path, src: usize) -> usize {
        self.preview.as_ref().filter(|p| p.path == path).map_or(src, |p| p.shown_line(src))
    }

    fn source_line(&self, path: &Path, shown: usize) -> usize {
        self.preview.as_ref().filter(|p| p.path == path).map_or(shown, |p| p.source_line(shown))
    }

    /// The line (1-based) where the content search matched in the focused hit `path`.
    pub fn grep_line(&self, path: &Path) -> Option<u32> {
        let s = self.search()?;
        let i = *s.hits.get(s.cursor)?;
        (s.root.join(&s.paths[i].0) == path).then(|| s.grep_hits.get(&i).map(|h| h.0)).flatten()
    }

    /// The wheel over the preview text: scroll it by `delta` lines. Returns whether it was there.
    fn scroll_preview(&mut self, x: u16, y: u16, delta: isize) -> bool {
        let r = self.hits.preview;
        if !(x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height) {
            return false;
        }
        self.scroll_preview_by(delta);
        true
    }

    /// Scroll the preview text by `delta` lines (clamped to its end).
    fn scroll_preview_by(&mut self, delta: isize) {
        let Some(e) = self.preview_entry() else { return };
        // a PDF turns pages: one per step
        if let Some(pages) = self.preview.as_ref().filter(|p| p.path == e.path).and_then(|p| p.pages) {
            let at = self.preview_offset(&e.path).saturating_add_signed(delta.signum()).min(pages.saturating_sub(1) as usize);
            self.preview_scroll = Some((e.path, at));
            return;
        }
        let max = self.hits.preview_lines.saturating_sub(self.hits.preview.height as usize);
        let at = self.preview_offset(&e.path).saturating_add_signed(delta).min(max);
        self.preview_scroll = Some((e.path, at));
    }

    /// Keys while reading a file. Returns false for keys that end reading (and then
    /// do what they do in the list).
    fn on_reading_key(&mut self, k: KeyEvent) -> bool {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let page = (self.hits.preview.height as isize - 1).max(1);
        match k.code {
            // Shift+↑↓: the next / previous file, still reading
            KeyCode::Up | KeyCode::Down if shift => {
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
            _ => {
                self.reading = false;
                return false;
            }
        }
        true
    }

    /// Quick edit of the file being read, from the top line shown.
    fn start_edit(&mut self) {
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

    fn on_edit_key(&mut self, k: KeyEvent) {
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
    fn leave_edit(&mut self) {
        let Mode::Edit(ed) = &self.mode else { return };
        let (path, top) = (ed.path.clone(), ed.top);
        self.wrap = ed.wrap;
        self.mode = Mode::Normal;
        self.unpark_search();
        self.reading = true;
        let shown = self.shown_line(&path, top);
        self.preview_scroll = Some((path, shown));
    }

    pub fn preview_entry(&self) -> Option<Entry> {
        // comparing: a file on one side only (nothing to compare it with) previews as in
        // the list
        if let Mode::Compare(c) = &self.mode {
            let r = c.focused()?;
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

    fn preview_request(&self, e: &Entry) -> crate::preview::Request {
        crate::preview::Request {
            path: e.path.clone(),
            modified: e.modified,
            is_dir: e.is_dir,
            kind: e.kind,
            max_bytes: self.cfg.preview_max_bytes,
            max_px: self.preview_px,
            png: self.image_mode == ImageMode::Direct,
            page: if matches!(e.kind, crate::theme::Kind::Pdf | crate::theme::Kind::Video) { self.preview_offset(&e.path) as u32 } else { 0 },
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
        let mut prefetch: Vec<crate::preview::Request> = if matches!(self.mode, Mode::Normal) {
            [self.cursor + 1, self.cursor.wrapping_sub(1)].into_iter().filter_map(|r| self.row(r)).map(|n| self.preview_request(n)).collect()
        } else {
            Vec::new()
        };
        // a PDF or video: the next page / position too, and the one before, so turning
        // and scrubbing are quick both ways
        if matches!(e.kind, crate::theme::Kind::Pdf | crate::theme::Kind::Video) {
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
        let _ = self.preview_tx.send(crate::preview::Job { main, prefetch });
    }

    /// The encoded image for `path`, if one was made.
    pub fn image_for(&mut self, path: &Path) -> Option<&mut ratatui_image::protocol::StatefulProtocol> {
        self.images.iter_mut().find(|(p, _)| p == path).map(|(_, i)| i)
    }

    pub fn animating(&self) -> bool {
        self.turn.as_ref().is_some_and(|t| t.start.elapsed() < self.turn_len()) || !self.flash.is_empty() || self.pending > 0 || !self.flights.is_empty() || self.space_born.is_some() || self.lit.iter().any(|(_, t)| t.elapsed() < LIT_FOR) || matches!(&self.mode, Mode::Compare(c) if c.outcome.is_none()) || self.slide.is_some_and(|(t, _)| t.elapsed() < SLIDE)
    }

    pub fn on_msg(&mut self, m: Msg) {
        match m {
            Msg::FsChanged(dir) => {
                if dir == self.cwd && self.reload_due.is_none() {
                    self.reload_due = Some(Instant::now());
                }
            }
            Msg::Drives(d) => {
                self.drives = d;
                self.number_drives();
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
                    c.outcome = Some(outcome);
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
                self.progress = Some(p);
            }
            Msg::Preview(p) => {
                // the shown entry (for a PDF: the page wanted now)
                if self.preview_entry().is_some_and(|e| e.path == p.path && (!matches!(e.kind, crate::theme::Kind::Pdf | crate::theme::Kind::Video) || self.preview_offset(&e.path) as u32 == p.page)) {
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
            Msg::Ops(ops::Event::Done { batch, error, kind }) => {
                self.lane_main.pop_front();
                self.op_done(batch, error, kind)
            }
            // the quick lane's progress isn't shown: it's over at once
            Msg::QuickOps(ops::Event::Progress(_)) => {}
            Msg::QuickOps(ops::Event::Done { batch, error, kind }) => {
                self.lane_quick.pop_front();
                self.op_done(batch, error, kind)
            }
        }
    }

    // ----- operations -----

    fn send(&mut self, req: Request) {
        // inside archives nothing is changed or copied yet: said at once
        if Self::touches_archive(&req) {
            return self.fail("Inside an archive, nothing can be changed or copied out yet");
        }
        // nothing is tried on a read-only drive: said at once, not as a failure later
        if let Some(d) = self.read_only_drive(&req) {
            let hint = if d.fs == "hfsplus" { " (Linux mounts journaled Mac drives read-only)" } else { "" };
            return self.fail(format!("{} is read-only ({}): nothing can be changed there{hint}", d.label, d.fs));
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
            let _ = self.quick.tx.send(req);
            return;
        }
        self.pending += 1;
        self.progress = Some(ops::Progress { label: req.label(), ..Default::default() });
        self.lane_main.push_back(touches);
        let _ = self.worker.tx.send(req);
    }

    /// Whether a request reads or changes something inside an archive.
    fn touches_archive(req: &Request) -> bool {
        req.touches().is_some_and(|ps| ps.iter().any(|p| !p.exists() && crate::archive::split(p).is_some()))
    }

    /// The read-only drive a request would change something on, if any.
    fn read_only_drive(&self, req: &Request) -> Option<&crate::drives::Drive> {
        let paths: Vec<&Path> = match req {
            Request::Copy { dest, .. } => vec![dest],
            Request::Move { sources, dest, .. } => sources.iter().map(PathBuf::as_path).chain([dest.as_path()]).collect(),
            Request::Trash { paths } | Request::Delete { paths } => paths.iter().map(PathBuf::as_path).collect(),
            Request::Rename { pairs } => pairs.iter().map(|(a, _)| a.as_path()).collect(),
            Request::Create { path, .. } | Request::Write { path, .. } => vec![path],
            Request::Duplicate { target, .. } => vec![target],
            Request::Zip { folders } => folders.iter().map(PathBuf::as_path).collect(),
            Request::Sync { copies } => copies.iter().map(|c| c.to.as_path()).collect(),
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
        let clashes = ops::clashes(&sources, &dest);
        let request = if moving {
            Request::Move { sources, dest, conflict: Conflict::Skip }
        } else {
            Request::Copy { sources, dest, conflict: Conflict::Skip }
        };
        if clashes.is_empty() {
            self.start_transfer(request);
        } else {
            self.mode = Mode::Conflict { request, clashes };
        }
    }

    fn start_transfer(&mut self, request: Request) {
        // the target folder becomes a space (not the target panel's: that is a view)
        if let Request::Copy { dest, .. } | Request::Move { dest, .. } = &request
            && self.panel.as_ref().is_none_or(|p| p.dir != *dest)
        {
            self.touch_after = Some(dest.clone());
        }
        self.selection.clear();
        self.send(request);
    }

    fn resolve_conflict(&mut self, choice: Conflict) {
        let Mode::Conflict { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        let request = match request {
            Request::Copy { sources, dest, .. } => Request::Copy { sources, dest, conflict: choice },
            Request::Move { sources, dest, .. } => Request::Move { sources, dest, conflict: choice },
            r => r,
        };
        self.start_transfer(request);
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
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
        if paths.is_empty() || cfg!(test) {
            return;
        }
        let n = paths.len();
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

    /// Ctrl+G: a small window to drag the files into other apps (ripdrag or dragon-drop).
    pub fn drag(&mut self) {
        let paths = self.targets();
        if paths.is_empty() || cfg!(test) {
            return;
        }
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

    pub fn trash_targets(&mut self, permanent: bool) {
        let paths = self.targets();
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
        let folders = paths.iter().filter(|p| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())).count();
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
    fn dont_ask_for_folders(&mut self) {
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
    fn on_quit_busy_key(&mut self, k: KeyEvent) {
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

    fn op_done(&mut self, batch: Batch, error: Option<String>, kind: DoneKind) {
        self.pending = self.pending.saturating_sub(1);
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
        if kind == DoneKind::Do
            && let Some(dir) = self.touch_after.take()
            && dir.is_dir()
            && !self.drives.iter().any(|d| dir.starts_with(&d.root))
        {
            let new = self.spaces.slot_of(&dir).is_none();
            self.spaces.touch(&dir);
            if new && let Some(slot) = self.spaces.slot_of(&dir) {
                self.space_born = Some((slot, Instant::now()));
            }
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
                self.spaces.moved(from, to);
            }
            match s {
                ops::Step::Moved { from, to } | ops::Step::Copied { from, to, .. } | ops::Step::Uncopied { from, to } | ops::Step::Packed { from, to, .. } => {
                    self.sizes.invalidate(from);
                    self.sizes.invalidate(to);
                }
                ops::Step::Trashed { path } | ops::Step::Restored { path } | ops::Step::Created { path, .. } | ops::Step::Removed { path, .. } | ops::Step::Deleted { path } | ops::Step::Rewrote { path, .. } => {
                    self.sizes.invalidate(path)
                }
            }
        }
        let now = Instant::now();
        let results: Vec<PathBuf> = batch.steps.iter().filter_map(|s| s.result().map(|p| p.to_path_buf())).collect();
        for p in &results {
            self.flash.insert(p.clone(), now);
        }
        // items that are gone leave the selection
        self.selection.retain(|p| ops::exists(p));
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
            None => self.info(format!("{verb}{}{hint}", batch.label)),
        }
    }

    /// R: one item inline, several in the multi-rename dialog.
    fn rename(&mut self) {
        if self.selection.len() > 1 {
            let items = self.ordered_selection();
            self.mode = Mode::MultiRename(crate::rename::Dialog::new(items));
        } else {
            self.start_input(InputKind::Rename);
        }
    }

    /// Rename these: one inline, several in the dialog.
    fn rename_paths(&mut self, items: Vec<PathBuf>) {
        match items.as_slice() {
            [] => {}
            [one] => {
                let name = one.file_name().unwrap_or_default().to_string_lossy().into_owned();
                self.mode = Mode::Input { kind: InputKind::Rename, input: TextInput::for_rename(&name), target: Some(one.clone()) };
            }
            _ => self.mode = Mode::MultiRename(crate::rename::Dialog::new(items)),
        }
    }

    /// Back to the search set aside for renaming.
    fn unpark_search(&mut self) {
        if let Some(s) = self.parked_search.take() {
            self.reading = false;
            self.mode = Mode::Search(s);
        }
    }

    /// The search, also while set aside.
    pub fn search(&self) -> Option<&crate::search::Search> {
        match (&self.mode, &self.parked_search) {
            (Mode::Search(s), _) => Some(s),
            (_, Some(s)) => Some(s),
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

    fn apply_rename(&mut self, pairs: Vec<(PathBuf, PathBuf)>) {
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

    fn on_multi_rename_key(&mut self, k: KeyEvent) {
        let Mode::MultiRename(d) = &mut self.mode else { return };
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        match k.code {
            KeyCode::Esc => self.mode = Mode::Normal,
            KeyCode::Tab | KeyCode::Down => d.next_field(false),
            KeyCode::BackTab | KeyCode::Up => d.next_field(true),
            KeyCode::PageUp => d.scroll = d.scroll.saturating_sub(10),
            KeyCode::PageDown => d.scroll += 10,
            KeyCode::Char('t') if alt => d.insert_time(),
            KeyCode::Char('p') if alt => d.insert_place(),
            KeyCode::Char('r') if alt => d.regex = !d.regex,
            KeyCode::Char('e') if alt => d.keep_ext = !d.keep_ext,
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
                self.mode = Mode::Normal;
                self.apply_rename(pairs);
            }
            _ => {
                d.input().on_key(k);
                d.want_dates();
            }
        }
    }

    fn start_input(&mut self, kind: InputKind) {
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
            _ => (TextInput::default(), None),
        };
        self.mode = Mode::Input { kind, input, target };
    }

    fn finish_input(&mut self) {
        let Mode::Input { kind, input, target } = std::mem::replace(&mut self.mode, Mode::Normal) else { return };
        let text = input.text();
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        match kind {
            InputKind::NewFolder | InputKind::NewFile => {
                if text.contains('/') && kind == InputKind::NewFile {
                    self.fail("A file name can't contain /");
                    return;
                }
                // "a/b/c" makes nested folders: only the first is recorded (undo removes it if still empty)
                let first = text.split('/').next().unwrap_or(text);
                let path = self.cwd.join(first);
                self.focus_after = Some(path.clone());
                if kind == InputKind::NewFolder {
                    self.touch_after = Some(path.clone());
                }
                self.send(Request::Create { path: path.clone(), dir: kind == InputKind::NewFolder });
                if let Some(rest) = text.split_once('/').map(|(_, r)| r).filter(|r| !r.is_empty()) {
                    let _ = std::fs::create_dir_all(path.join(rest));
                }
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

    fn on_mode_key(&mut self, k: KeyEvent) {
        match &mut self.mode {
            Mode::Normal => {}
            Mode::MultiRename(_) => self.on_multi_rename_key(k),
            Mode::Search(_) => self.on_search_key(k),
            Mode::Spaces { .. } => self.on_spaces_key(k),
            Mode::Edit(_) => self.on_edit_key(k),
            Mode::History(_) => self.on_history_key(k),
            Mode::Command => self.on_command_key(k),
            Mode::Compare(_) => self.on_compare_key(k),
            Mode::Input { input, .. } => match k.code {
                KeyCode::Esc => self.mode = Mode::Normal,
                KeyCode::Enter => self.finish_input(),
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
            Mode::Confirm { .. } => match k.code {
                KeyCode::Char('a') if matches!(self.mode, Mode::Confirm { dont_ask: true, .. }) => {
                    if let Mode::Confirm { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) {
                        self.selection.clear();
                        self.send(request);
                    }
                    self.dont_ask_for_folders();
                }
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    if let Mode::Confirm { request, .. } = std::mem::replace(&mut self.mode, Mode::Normal) {
                        if matches!(request, Request::Trash { .. } | Request::Delete { .. } | Request::Zip { .. }) {
                            self.selection.clear();
                        }
                        self.send(request);
                    }
                }
                _ => {
                    self.mode = Mode::Normal;
                    self.info("Cancelled");
                }
            },
            Mode::QuitBusy => self.on_quit_busy_key(k),
            Mode::Conflict { .. } => match k.code {
                KeyCode::Char('s') | KeyCode::Char('S') => self.resolve_conflict(Conflict::Skip),
                KeyCode::Char('o') | KeyCode::Char('O') => self.resolve_conflict(Conflict::Overwrite),
                KeyCode::Char('k') | KeyCode::Char('K') | KeyCode::Enter => self.resolve_conflict(Conflict::KeepBoth),
                KeyCode::Esc | KeyCode::Char('c') => {
                    self.mode = Mode::Normal;
                    self.info("Cancelled");
                }
                _ => {}
            },
        }
    }

    // ----- keys -----

    pub fn on_key(&mut self, k: KeyEvent) {
        // a key brings the cursor back into view
        self.follow = true;
        if let Mode::Search(s) = &mut self.mode {
            s.follow = true;
        }
        if self.help {
            self.help = false;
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
            }
            return;
        }
        self.on_normal_key(k);
    }

    /// Do what a bound key or a named command means.
    fn do_target(&mut self, t: crate::keymap::Target) {
        match t {
            crate::keymap::Target::Key(k) => self.on_normal_key(k),
            crate::keymap::Target::Filter if self.cfg.vim_keys() => {
                self.reading = false;
                self.filtering = true;
            }
            crate::keymap::Target::Filter => self.info("Type to filter"),
            crate::keymap::Target::Space(n) => self.activate_space(n),
            crate::keymap::Target::Named("index_drive") => self.index_drive(),
            crate::keymap::Target::Named("zip") => self.zip_targets(),
            crate::keymap::Target::Named("duplicate") => self.start_input(InputKind::Duplicate),
            crate::keymap::Target::Named("compare") => self.start_compare(),
            crate::keymap::Target::Named("snapshot") => self.write_snapshot(),
            crate::keymap::Target::Named("config") => self.open_config(),
            crate::keymap::Target::Named("config_reset") => self.reset_config(),
            crate::keymap::Target::Named(n) => self.fail(format!("{n}: not built yet")),
        }
    }

    /// The keyboard guard: a weighty command (trash, move, copy, undo, redo) right after
    /// a *different* one is held back, with a word why. Mashed keys, a cat on the
    /// keyboard: the first one ran (and is undoable), the second doesn't.
    fn guard_holds_back(&mut self, k: &KeyEvent) -> bool {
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
    fn open_config(&mut self) {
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

    /// `:config_reset`: the config file back to the defaults, saved like a quick edit (the
    /// old one kept: `u` brings it back). Settings apply at the next start.
    fn reset_config(&mut self) {
        let Some(p) = self.config_path.clone() else { return self.fail("No config file here") };
        let Some(expect) = ops::Stamp::of(&p) else { return self.open_config() };
        if std::fs::read_to_string(&p).is_ok_and(|t| t == crate::config::DEFAULT) {
            return self.info("The config file is the default already");
        }
        self.send(Request::Write { path: p, content: crate::config::DEFAULT.as_bytes().to_vec(), expect });
        self.info("Config file reset to the defaults (u undoes); they apply at the next start");
    }

    /// `:snapshot`: a snapshot of the focused folder (or, on a file, of the shown one),
    /// written into the shown folder, in a worker. A new file: nothing is replaced.
    fn write_snapshot(&mut self) {
        if self.archive.is_some() {
            return self.fail("Inside an archive: nothing to take a snapshot of");
        }
        let folder = self.focused().filter(|e| e.is_dir && !e.is_symlink).map_or_else(|| self.cwd.clone(), |e| e.path.clone());
        let name = crate::snapshot::file_name(&folder);
        let mut out = self.cwd.join(&name);
        let mut n = 2;
        while out.exists() {
            out = self.cwd.join(name.replace(".ncdu.json", &format!("-{n}.ncdu.json")));
            n += 1;
        }
        self.info(format!("Taking a snapshot of {}…", folder.file_name().unwrap_or_default().to_string_lossy()));
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let msg = match crate::snapshot::write(&folder, &out, &mut |_| {}) {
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

    /// `:zip`: the selected folders (or the focused one) each into a zip beside it,
    /// checked, then the folder to the trash. Undoable.
    fn zip_targets(&mut self) {
        let paths = self.targets();
        if paths.is_empty() {
            return;
        }
        if let Some(p) = paths.iter().find(|p| !std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())) {
            return self.fail(format!("{} isn't a folder: only folders are zipped", p.file_name().unwrap_or_default().to_string_lossy()));
        }
        if paths.len() == 1 {
            self.send(Request::Zip { folders: paths });
        } else {
            let question = format!("Zip {} folders (each into its own zip, then the folders to the trash)?", paths.len());
            self.mode = Mode::Confirm { question, request: Request::Zip { folders: paths }, dont_ask: false };
        }
    }

    /// `:index_drive`: an index for the drive of the shown folder (kept from now on,
    /// whenever the drive is plugged in), and the whole drive counted in the
    /// background to fill it.
    fn index_drive(&mut self) {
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
    fn run_named(&mut self, action: &'static crate::keymap::Action, args: &[String]) -> Result<(), String> {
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
        if t.is_empty() { self.cmd.run.is_none() } else { !t.starts_with('!') }
    }

    /// The command line has the focus and shows the last shell command's output.
    pub fn cmd_output_shown(&self) -> bool {
        matches!(self.mode, Mode::Command) && self.cmd.run.is_some() && !self.cmd_list_shown()
    }

    /// What the list of commands shows: all, the matches of the name being typed, or the
    /// command whose arguments are being typed.
    pub fn cmd_list(&self) -> Vec<&'static crate::keymap::Action> {
        let text = self.cmd.input.text();
        if text.trim().is_empty() {
            return self.commands_in_order();
        }
        if crate::command::naming(&text).is_some() {
            return self.cmd_matches();
        }
        match crate::command::parse(&text) {
            crate::command::Parsed::Named(n, _) => crate::command::find(&n).into_iter().collect(),
            _ => vec![],
        }
    }

    /// All commands, for an empty command line: the ones used last first, then those
    /// without a key (the command line is their way in), then the ones with keys.
    pub fn commands_in_order(&self) -> Vec<&'static crate::keymap::Action> {
        let vim = self.cfg.vim_keys();
        let keyed = |a: &crate::keymap::Action| !a.shown_key(vim).is_empty() || self.keymap.shown.iter().any(|(_, n)| *n == a.name);
        let mut out: Vec<&'static crate::keymap::Action> = self.cmd.used.iter().rev().filter_map(|n| crate::keymap::ACTIONS.iter().find(|a| a.name == n)).collect();
        let rest = crate::keymap::ACTIONS.iter().filter(|a| !out.iter().any(|o| o.name == a.name));
        let (bare, keys): (Vec<_>, Vec<_>) = rest.partition(|a| !keyed(a));
        out.extend(bare);
        out.extend(keys);
        out
    }

    /// The commands matching the name being typed in the command line.
    pub fn cmd_matches(&self) -> Vec<&'static crate::keymap::Action> {
        crate::command::naming(&self.cmd.input.text()).map(crate::command::matches).unwrap_or_default()
    }

    /// A key in the list (or while reading a file), after the bindings and the vim keys.
    fn on_normal_key(&mut self, k: KeyEvent) {
        if self.guard_holds_back(&k) {
            return;
        }
        if k.modifiers == KeyModifiers::ALT {
            match k.code {
                KeyCode::Left => return self.step_history(true),
                KeyCode::Right => return self.step_history(false),
                KeyCode::Down => return self.open_history(None),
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
    /// without Shift (`.`: hidden files), digits go to a space. Returns the key to
    /// handle, or None if it was handled here. Only in the list (and reading) and the
    /// spaces picker.
    fn vim_key(&mut self, k: KeyEvent) -> Option<KeyEvent> {
        let plain = !k.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let arrow = |code, shift: bool| KeyEvent::new(code, if shift { KeyModifiers::SHIFT } else { KeyModifiers::NONE });
        if matches!(self.mode, Mode::Spaces { .. }) {
            return Some(match k.code {
                KeyCode::Char('j') if plain => arrow(KeyCode::Down, false),
                KeyCode::Char('k') if plain => arrow(KeyCode::Up, false),
                _ => k,
            });
        }
        if !matches!(self.mode, Mode::Normal) {
            return Some(k);
        }
        let g = std::mem::take(&mut self.g_pending);
        if self.filtering {
            match k.code {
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
            // !: a shell command (as in ranger)
            KeyCode::Char('!') => {
                self.open_command();
                self.cmd.input.set("!");
                return None;
            }
            // w: long lines wrap or not (as Alt+Z; W pins, as in the commander scheme)
            KeyCode::Char('w') => KeyEvent::new(KeyCode::Char('z'), KeyModifiers::ALT),
            // the Shift commands without Shift
            KeyCode::Char('.') => KeyEvent::new(KeyCode::Char('H'), KeyModifiers::SHIFT),
            KeyCode::Char(c) if c.is_ascii_lowercase() => KeyEvent::new(KeyCode::Char(c.to_ascii_uppercase()), KeyModifiers::SHIFT),
            // 1…9: that space (as Shift+digit)
            KeyCode::Char(c @ '1'..='9') if !k.modifiers.contains(KeyModifiers::SHIFT) => {
                self.activate_space(c as usize - '1' as usize);
                return None;
            }
            _ => k,
        })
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
            KeyCode::Char(d @ '1'..='9') if alt => self.activate_space(d as usize - '1' as usize),
            // two panels: Tab switches lists, Shift+Tab opens the spaces
            KeyCode::Tab if self.panel_shown() => self.swap_panel(),
            KeyCode::BackTab if self.panel_shown() => self.open_spaces(),
            KeyCode::Tab => self.open_spaces(),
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
            KeyCode::F(1) => self.help = true,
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
            // Ctrl+Shift+digit (or Alt+Shift+digit, for terminals that don't report the
            // former): send the selection there (moved on the same disk, else copied)
            KeyCode::Char(c) if (ctrl || alt) && self.space_digit(c, shift).is_some() => {
                let n = self.space_digit(c, shift).unwrap_or(0);
                self.send_to_space(n, None);
            }
            KeyCode::Char(c) if !ctrl && !alt => self.on_char(c),
            _ => {}
        }
    }

    /// Which space (0-based) a Shift+digit key means: the shifted character of the
    /// keyboard layout, or the digit itself with Shift held (kitty keyboard protocol).
    fn space_digit(&self, c: char, shift: bool) -> Option<usize> {
        self.shift_digits.iter().position(|&d| d == c).or_else(|| ('1'..='9').contains(&c).then(|| c as usize - '1' as usize).filter(|_| shift))
    }

    fn on_char(&mut self, c: char) {
        // Shift+digit: go to that space
        if let Some(n) = self.shift_digits.iter().position(|&d| d == c) {
            self.activate_space(n);
            return;
        }
        match c {
            '?' => self.help = true,
            '/' => self.start_search(),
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
            'W' => self.toggle_pin(),
            'P' => self.copy_paths(),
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

    /// Ctrl/Alt+Shift+1…9 (or the picker's m/c): move or copy the selection into space n.
    /// Move or copy the selection into the folder of space `slot`.
    /// Move (`Some(true)`), copy (`Some(false)`) or send (`None`: move on the same disk,
    /// copy to another one) the selection or the focused item into space or drive `slot`.
    fn send_to_space(&mut self, slot: usize, moving: Option<bool>) {
        let Some(dest) = self.slot_root(slot) else {
            self.fail(format!("Space {} is empty", slot + 1));
            return;
        };
        if !dest.is_dir() {
            self.fail(format!("{} is gone", crate::ui::tilde(&dest)));
            return;
        }
        // the selection, or else the focused item
        let sources = self.targets();
        let auto = moving.is_none();
        let moving = moving.unwrap_or_else(|| sources.iter().all(|s| crate::drives::same_fs(s, &dest)));
        let label = match sources.as_slice() {
            [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            many => format!("{} items", many.len()),
        };
        // it flies from the focused row (when visible) into the space
        let row = self.cursor.checked_sub(self.hits.list_offset).filter(|&r| r < self.hits.list.height as usize);
        let from = row.map(|r| (self.hits.list.x + 2, self.hits.list.y + r as u16));
        let before = self.pending;
        let n = sources.len();
        let name = self.slot_name(slot);
        self.transfer_paths(sources, dest, moving);
        if self.pending > before {
            if let Some(from) = from {
                self.flights.push(Flight { label: if moving { label } else { format!("+ {label}") }, copy: !moving, from, slot, start: Instant::now() });
            }
            if auto && !moving {
                let what = if n == 1 { "1 item".to_string() } else { format!("{n} items") };
                self.info(format!("Copying {what} to {name} (another disk: copied, not moved)"));
            }
        }
    }

    /// Eject the drive with number `slot`: now, or when the running operations are done
    /// (they may still be writing to it).
    fn eject_slot(&mut self, slot: usize) {
        let Some(d) = self.drives.iter().find(|d| d.slot == Some(slot)) else {
            self.fail(format!("{} isn't a drive", slot + 1));
            return;
        };
        let (root, label) = (d.root.clone(), d.label.clone());
        if self.pending > 0 {
            self.eject_after = Some(root);
            self.info(format!("Ejecting {label} when the copying is done"));
        } else {
            self.start_eject(&root);
        }
    }

    fn start_eject(&mut self, root: &Path) {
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
