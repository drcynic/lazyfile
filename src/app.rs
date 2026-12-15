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

    // ----- history -----

    /// Alt+← / Alt+→: the folder before (or after) in the history.
    fn step_history(&mut self, back: bool) {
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
    fn look_at(&mut self, dir: &Path) {
        self.stepping = true;
        self.go_to(dir);
        self.stepping = false;
    }

    /// The history, newest first, each folder once, not the shown one; folders made in
    /// this session lead. Picking a target (M/C), the spaces follow.
    fn history_items(&self, sending: bool) -> Vec<PathBuf> {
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
    fn typed_completions(&self, origin: &Path, typed: &str) -> Vec<PathBuf> {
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
    fn complete_typed(&mut self) {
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

    /// Alt+↓ (`send`: None), or M/C picking a target (Some(moving)). The list starts with
    /// where you are; moving through it shows each folder in the list right away.
    fn open_history(&mut self, send: Option<bool>) {
        let mut items = self.history_items(send.is_some());
        // M/C opens anyway: a path can be typed
        if items.is_empty() && send.is_none() {
            return self.info(if send.is_some() { "Nowhere to send it yet: the folders you visit and your spaces show up here" } else { "No history yet: the folders you visit gather here" });
        }
        let sources = if send.is_some() { self.targets() } else { Vec::new() };
        items.insert(0, self.cwd.clone());
        self.reading = false;
        // picking a target starts on the first one
        let cursor = usize::from(send.is_some() && items.len() > 1);
        self.mode = Mode::History(Box::new(History { cursor, filter: String::new(), send, items, origin: self.cwd.clone(), sources }));
        self.history_follow();
    }

    /// The list shows the folder under the cursor (not a visit).
    fn history_follow(&mut self) {
        if let Some(p) = self.history_focused().filter(|p| *p != self.cwd && p.is_dir()) {
            self.look_at(&p);
        }
    }

    /// `:`: into the command line (shown from now on, until Esc hides it).
    pub fn open_command(&mut self) {
        self.cmd_shown = true;
        self.mode = Mode::Command;
    }

    fn on_command_key(&mut self, k: KeyEvent) {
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

    fn on_history_key(&mut self, k: KeyEvent) {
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
    fn history_go_typed(&mut self, dest: PathBuf) {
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
    fn move_or_copy(&mut self, moving: bool) {
        let here = self.panel.is_none() && (self.selection.is_empty() || self.selection_dirs().iter().all(|d| *d == self.cwd));
        if !here {
            return self.transfer(self.target_dir(), moving);
        }
        if !self.targets().is_empty() {
            self.open_history(Some(moving));
        }
    }

    // ----- two panels -----

    /// Where M and C put things: the other list's folder with two panels, else here.
    pub fn target_dir(&self) -> PathBuf {
        self.panel.as_ref().map_or_else(|| self.cwd.clone(), |p| p.dir.clone())
    }

    /// Ctrl+← / Ctrl+→ (`left`): the other list on that side; the active list stays
    /// active. On a folder: that folder is the other list. On a file: with the other list
    /// on that side, move the selection (or the file) there; else open two panels where
    /// they were last (or here), or put the other list on that side.
    fn panel_key(&mut self, left: bool) {
        let on_side = self.panel.is_some() && self.active_left != left;
        if let Some(d) = self.focused().filter(|e| e.is_dir || (self.archive.is_none() && is_archive(e))).map(|e| e.path.clone()) {
            self.open_panel(&d);
        } else if self.panel_shown() && on_side {
            // a file toward the other list: no move (too easy to press by accident)
            let (m, c) = if self.cfg.keys == "vim" { ("m", "c") } else { ("M", "C") };
            return self.info(format!("{m} moves it to the other list, {c} copies"));
        } else if self.panel.is_none() {
            let dir = self.last_panel.clone().filter(|p| p.is_dir()).unwrap_or_else(|| self.cwd.clone());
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

    /// Open space or drive `slot` (where you were last in it) as the panel.
    fn open_panel_slot(&mut self, slot: usize) {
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
    fn run_compare(&mut self) {
        let skip = self.cfg.search_skip.clone();
        let tx = self.tx.clone();
        let Mode::Compare(c) = &mut self.mode else { return };
        c.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        c.generation += 1;
        c.outcome = None;
        c.view.clear();
        c.seen = Arc::default();
        c.stop = Arc::default();
        c.started = Instant::now();
        c.forget_diffs();
        c.dirs.clear();
        c.chosen.clear();
        let (l, r, opts, g, seen, stop) = (c.left.clone(), c.right.clone(), c.opts, c.generation, c.seen.clone(), c.stop.clone());
        std::thread::spawn(move || {
            if let Some(o) = crate::compare::compare(&l, &r, opts, &skip, &seen, &|| stop.load(std::sync::atomic::Ordering::Relaxed)) {
                let _ = tx.send(Msg::Compared(g, o));
            }
        });
    }

    /// Work out the differences of the focused pair (two files that aren't the same) and
    /// of its neighbours, in workers; they arrive as [`Msg::Diffed`] and are kept.
    fn ask_diff(&mut self) {
        let tx = self.tx.clone();
        let Mode::Compare(c) = &mut self.mode else { return };
        let Some(o) = &c.outcome else { return };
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
            let files = r.left.as_ref().is_some_and(|m| !m.is_dir) && r.right.as_ref().is_some_and(|m| !m.is_dir);
            if !files || r.state == crate::compare::State::Same || c.diffs_asked.contains(&r.rel) {
                continue;
            }
            let rel = r.rel.clone();
            c.diffs_asked.insert(rel.clone());
            let (l, rp, g, tx) = (crate::compare::path_of(&c.left, &rel), crate::compare::path_of(&c.right, &rel), c.diff_gen, tx.clone());
            std::thread::spawn(move || {
                let _ = tx.send(Msg::Diffed(g, rel, crate::compare::diff(&l, &rp)));
            });
        }
    }

    fn on_compare_key(&mut self, k: KeyEvent) {
        self.compare_key(k);
        self.ask_diff();
        self.ask_preview();
    }

    fn compare_key(&mut self, k: KeyEvent) {
        // the sync asked about: y or Enter runs it, any other key doesn't
        if let Mode::Compare(c) = &mut self.mode
            && c.asking.take().is_some()
        {
            let auto = std::mem::take(&mut c.auto_chosen);
            if matches!(k.code, KeyCode::Char('y') | KeyCode::Enter) {
                let copies = c.copies();
                if copies.is_empty() {
                    return;
                }
                c.syncing = true;
                self.send(Request::Sync { copies });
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
                if rn + ln == 0 {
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
                c.asking = Some(format!("Sync {}? (what's replaced goes to the trash)", parts.join(" · ")));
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
            return self.info("One list: ctrl-← or ctrl-→ opens a second");
        }
        self.active_left = !self.active_left;
        self.slide = Some((Instant::now(), Slide::Across));
    }

    pub fn swap_panel(&mut self) {
        let Some(p) = self.panel.take() else { return };
        if !p.dir.is_dir() {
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
    fn arrived_in(&mut self, dest: &Path, name: &str) {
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
    fn slot_root(&self, slot: usize) -> Option<PathBuf> {
        self.spaces.get(slot).map(|s| s.root.clone()).or_else(|| self.drives.iter().find(|d| d.slot == Some(slot)).map(|d| d.root.clone()))
    }

    fn slot_name(&self, slot: usize) -> String {
        self.spaces.get(slot).map(|s| s.name()).or_else(|| self.drives.iter().find(|d| d.slot == Some(slot)).map(|d| d.label.clone())).unwrap_or_default()
    }

    /// Give each drive a free space number, counting down from 9 (spaces count up from 1,
    /// so the two don't interleave): the one it had before when that is free.
    fn number_drives(&mut self) {
        let mut taken: Vec<usize> = self.spaces.used();
        for i in 0..self.drives.len() {
            let root = self.drives[i].root.clone();
            let free = |n: &usize| !taken.contains(n);
            // not in a gap the user made, while there is another free number
            let gaps = &self.spaces.gaps;
            let slot = self.drive_memory.get(&root).copied().filter(free).or_else(|| (0..crate::spaces::SLOTS).rev().find(|n| free(n) && !gaps.contains(n))).or_else(|| (0..crate::spaces::SLOTS).rev().find(free));
            if let Some(n) = slot {
                taken.push(n);
                self.drive_memory.insert(root, n);
            }
            self.drives[i].slot = slot;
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

    fn open_spaces(&mut self) {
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

    fn on_spaces_key(&mut self, k: KeyEvent) {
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

    /// W: make this folder a space, or pin / unpin it.
    fn toggle_pin(&mut self) {
        let cwd = self.cwd.clone();
        match self.spaces.toggle_pin(&cwd) {
            PinState::Added(i) => self.info(format!("Space {} (Shift+{}: go here, Ctrl+Shift+{}: send the selection here)", i + 1, i + 1, i + 1)),
            PinState::Pinned(i) => self.info(format!("Space {} pinned: never replaced", i + 1)),
            PinState::Unpinned(i) => self.info(format!("Space {} unpinned", i + 1)),
            PinState::Full => self.fail("All nine spaces are pinned: unpin one first (Tab, p)"),
        }
    }

    // ----- mouse -----

    pub fn on_mouse(&mut self, m: MouseEvent) {
        let (x, y) = (m.column, m.row);
        // compare: the wheel moves through the pairs, or over the differences scrolls them;
        // a click focuses a pair
        if matches!(self.mode, Mode::Compare(_)) {
            // a file on one side only, previewed: the wheel scrolls it
            let p = self.hits.preview;
            let over = x >= p.x && x < p.x + p.width && y >= p.y && y < p.y + p.height;
            match m.kind {
                MouseEventKind::ScrollDown if over && self.preview_entry().is_some() => return self.scroll_preview_by(3),
                MouseEventKind::ScrollUp if over && self.preview_entry().is_some() => return self.scroll_preview_by(-3),
                _ => {}
            }
        }
        if let Mode::Compare(c) = &mut self.mode {
            let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            let (list, facts) = (self.hits.list, self.hits.preview);
            let n = c.view.len();
            match m.kind {
                MouseEventKind::ScrollDown if inside(facts) => c.diff_scroll += 3,
                MouseEventKind::ScrollUp if inside(facts) => c.diff_scroll = c.diff_scroll.saturating_sub(3),
                MouseEventKind::ScrollDown if inside(list) => c.cursor = (c.cursor + 3).min(n.saturating_sub(1)),
                MouseEventKind::ScrollUp if inside(list) => c.cursor = c.cursor.saturating_sub(3),
                MouseEventKind::Down(MouseButton::Left) if inside(list) => {
                    let row = c.offset + (y - list.y) as usize;
                    if row < n {
                        c.cursor = row;
                    }
                }
                _ => return,
            }
            self.ask_diff();
            self.ask_preview();
            return;
        }
        // a command in the list: run it (one taking arguments: typed, to add them)
        if matches!(self.mode, Mode::Command)
            && self.cmd_list_shown()
            && matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
            && let Some(&(_, name)) = self.hits.commands.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
        {
            if crate::command::usage(name).is_some() {
                self.cmd.input.set(&format!("{name} "));
            } else {
                self.cmd.input.set(name);
                self.cmd.pick = 0;
                self.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            }
            return;
        }
        // quick edit: click, drag, double-click, wheel in the text
        if let Mode::Edit(ed) = &mut self.mode {
            let r = self.hits.preview;
            let inside = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) if inside => ed.click(x, y, m.modifiers.contains(KeyModifiers::SHIFT)),
                MouseEventKind::Drag(MouseButton::Left) => ed.drag(x, y),
                MouseEventKind::ScrollDown if inside => ed.scroll(3),
                MouseEventKind::ScrollUp if inside => ed.scroll(-3),
                _ => {}
            }
            return;
        }
        if let Mode::Search(s) = &mut self.mode {
            // a row of what's hidden: show that again
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(&(_, k)) = self.hits.hidden_chips.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y)
            {
                s.unhide(k);
                return;
            }
            // "n hidden" in the bottom border: open or close that list
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(r) = self.hits.hidden_count
                && x >= r.x
                && x < r.x + r.width
                && y == r.y
            {
                s.hidden_open = !s.hidden_open;
                self.search_hidden_open = s.hidden_open;
                return;
            }
            match m.kind {
                // the wheel scrolls; the focused hit stays
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if {
                    let r = self.hits.preview;
                    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                } =>
                {
                    self.scroll_preview(x, y, if m.kind == MouseEventKind::ScrollDown { 3 } else { -3 });
                }
                // over the sidebar summary with every extension listed: scroll those
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
                    if s.all_exts && { let r = self.hits.summary; x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height } =>
                {
                    s.ext_offset = if m.kind == MouseEventKind::ScrollDown { (s.ext_offset + 3).min(s.summary.exts.len().saturating_sub(self.hits.ext_rows)) } else { s.ext_offset.saturating_sub(3) };
                }
                MouseEventKind::ScrollDown => {
                    s.follow = false;
                    let h = self.hits.list.height as usize;
                    s.offset = (s.offset + 3).min(s.hits.len().saturating_sub(h));
                }
                MouseEventKind::ScrollUp => {
                    s.follow = false;
                    s.offset = s.offset.saturating_sub(3);
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    let l = self.hits.list;
                    if let Some((_, facet)) = self.hits.facets.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y) {
                        match facet {
                            Facet::Ext(e) => s.toggle_ext(e),
                            Facet::Size(b) => s.toggle_size(*b),
                            Facet::MoreExts => {
                                s.all_exts = !s.all_exts;
                                s.ext_offset = 0;
                            }
                        }
                        s.follow = true;
                    } else if x >= l.x && x < l.x + l.width && y >= l.y && y < l.y + l.height {
                        s.cursor = (s.offset + (y - l.y) as usize).min(s.hits.len().saturating_sub(1));
                        s.follow = true;
                    }
                }
                _ => {}
            }
            return;
        }
        if let Mode::MultiRename(d) = &mut self.mode {
            // a click on a field focuses it, on a switch flips it
            if matches!(m.kind, MouseEventKind::Down(MouseButton::Left))
                && let Some(&(rect, n)) = self.hits.rename_fields.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
            {
                match n {
                    0..=4 => {
                        d.field = n;
                        // on the input line: the cursor goes where clicked
                        if y == rect.y + 1 {
                            let inp = d.input();
                            inp.cursor = (x.saturating_sub(rect.x + 1) as usize).min(inp.chars.len());
                        }
                    }
                    10 => d.keep_ext = !d.keep_ext,
                    _ => d.regex = !d.regex,
                }
                return;
            }
            let r = self.hits.rename_preview;
            if x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height {
                match m.kind {
                    MouseEventKind::ScrollDown => d.scroll += 3,
                    MouseEventKind::ScrollUp => d.scroll = d.scroll.saturating_sub(3),
                    _ => {}
                }
            }
            return;
        }
        // the command line: the wheel over the output scrolls it; anything else goes back
        // to the list and is handled there
        if matches!(self.mode, Mode::Command) {
            let r = self.hits.preview;
            let over = x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
            match m.kind {
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp if over => {
                    if let Some(run) = &mut self.cmd.run {
                        let max = run.lines.len().saturating_sub(r.height as usize);
                        run.scroll = if m.kind == MouseEventKind::ScrollUp { (run.scroll + 3).min(max) } else { run.scroll.saturating_sub(3) };
                    }
                    return;
                }
                MouseEventKind::Moved | MouseEventKind::Drag(_) | MouseEventKind::Up(_) => return,
                _ => self.mode = Mode::Normal,
            }
        }
        if matches!(self.mode, Mode::Spaces { .. }) && matches!(m.kind, MouseEventKind::Down(MouseButton::Left)) {
            if let Some(&(_, slot)) = self.hits.spaces.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y) {
                self.activate_space(slot);
            } else {
                self.mode = Mode::Normal;
            }
            return;
        }
        if !matches!(self.mode, Mode::Normal) {
            return;
        }
        let inside = |r: Rect| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        let click = matches!(m.kind, MouseEventKind::Down(MouseButton::Left));
        if click && self.pending > 0 && inside(self.hits.stop) {
            self.worker.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
            self.info("Cancelling…");
            return;
        }
        if click && self.panel.is_some() && inside(self.hits.panel_close) {
            self.close_panel();
            return;
        }
        // the target panel: a click swaps, the wheel scrolls it
        if self.panel.is_some() && inside(self.hits.panel) {
            let h = self.hits.panel.height as usize;
            match m.kind {
                MouseEventKind::Down(MouseButton::Left) => self.swap_panel(),
                MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                    if let Some(p) = self.panel.as_mut() {
                        let max = p.entries.len().saturating_sub(h);
                        p.offset = if m.kind == MouseEventKind::ScrollDown { (p.offset + 3).min(max) } else { p.offset.saturating_sub(3) };
                    }
                }
                _ => {}
            }
            return;
        }
        match m.kind {
            // over the preview text: scroll that
            MouseEventKind::ScrollDown if self.scroll_preview(x, y, 3) => {}
            MouseEventKind::ScrollUp if self.scroll_preview(x, y, -3) => {}
            // the wheel scrolls; the focused file stays
            MouseEventKind::ScrollDown => {
                self.follow = false;
                let h = self.hits.list.height as usize;
                self.offset = (self.offset + 3).min(self.view.len().saturating_sub(h));
            }
            MouseEventKind::ScrollUp => {
                self.follow = false;
                self.offset = self.offset.saturating_sub(3);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if self.help {
                    self.help = false;
                    return;
                }
                if let Some((_, facet)) = self.hits.preview_facets.iter().find(|(r, _)| x >= r.x && x < r.x + r.width && y == r.y).cloned() {
                    self.search_folder_for(facet);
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
                if let Some((_, p)) = self.hits.folders.iter().find(|(r, _)| inside(*r)) {
                    let p = p.clone();
                    self.go_to(&p);
                } else if let Some(&(_, slot)) = self.hits.spaces.iter().find(|(r, _)| inside(*r)) {
                    self.activate_space(slot);
                } else if let Some(root) = self.hits.drives.iter().find(|(r, _)| inside(*r)).and_then(|&(_, i)| self.drives.get(i)).map(|d| d.root.clone()) {
                    self.go_to(&root);
                }
            }
            MouseEventKind::Down(MouseButton::Right)
                if inside(self.hits.list) => {
                    let r = self.hits.list_offset + (y - self.hits.list.y) as usize;
                    if r < self.view.len() {
                        self.toggle_select(r);
                        self.cursor = r;
                    }
                }
            _ => {}
        }
    }

    pub fn on_paste(&mut self, t: &str) {
        if let Mode::Edit(ed) = &mut self.mode {
            ed.paste(t);
            return;
        }
        if let Mode::Input { input, .. } = &mut self.mode {
            input.insert_str(t);
            return;
        }
        if let Mode::Command = self.mode {
            self.cmd.input.insert_str(t);
            return;
        }
        if let Mode::MultiRename(d) = &mut self.mode {
            d.input().insert_str(t);
            d.want_dates();
            return;
        }
        if let Mode::Search(s) = &mut self.mode {
            s.typing().insert_str(t);
            s.refresh();
            return;
        }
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
        let root = d.path().join("root");
        std::fs::create_dir(&root).unwrap();
        for f in ["alpha.txt", "beta.rs", "Cargo.toml", ".hidden"] {
            std::fs::write(root.join(f), "x").unwrap();
        }
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/main.rs"), "fn main() {}").unwrap();
        // the tests were written with hidden files hidden, and for the commander keys
        let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
        let app = App::new(cfg, root, test_env(d.path()));
        (d, app)
    }

    /// Wait until the search has listed everything and has hits.
    pub fn wait_search(app: &mut App) {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
            app.tick();
            if let Mode::Search(s) = &mut app.mode {
                s.refresh();
                if s.done && !s.hits.is_empty() {
                    return;
                }
            }
        }
    }

    /// The folder the fixture's app starts in.
    pub fn root(d: &tempfile::TempDir) -> PathBuf {
        d.path().join("root")
    }

    /// Trash, journal and undo stack in `<tmp>/side`, no watcher.
    pub fn test_env(tmp: &Path) -> Env {
        let side = tmp.join("side");
        Env {
            trash: Arc::new(ops::FolderTrash::new(side.join("trash"))),
            journal: Some(side.join("journal.jsonl")),
            undo: Some(side.join("undo.json")),
            spaces: Some(side.join("spaces.json")),
            sizes: Some(side.join("sizes.json")),
            index_dir: Some(side.join("index")),
            watch: false,
            config: Some(side.join("config.toml")),
            session: Some(side.join("session.json")),
        }
    }

    /// Wait until the worker has finished everything sent.
    pub fn settle(app: &mut App) {
        let t = Instant::now();
        while app.pending > 0 && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
                app.on_msg(m);
            }
        }
        assert_eq!(app.pending, 0, "worker timed out");
    }

    fn names(app: &App) -> Vec<String> {
        app.view.iter().map(|&i| app.entries[i].name.clone()).collect()
    }

    #[cfg(unix)]
    #[test]
    fn the_command_line_runs_here_and_the_list_shows_what_it_made() {
        let (d, mut app) = fixture();
        app.on_key(ch(':'));
        assert!(app.cmd_shown && matches!(app.mode, Mode::Command));
        for c in "!touch made.txt && echo ok".chars() {
            app.on_key(ch(c));
        }
        assert!(names(&app).iter().all(|n| n != "made.txt"), "typing goes into the row, not the filter");
        app.on_key(key(KeyCode::Enter));
        let t = Instant::now();
        while (app.cmd.running() || app.cmd.run.is_none()) && t.elapsed() < Duration::from_secs(10) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        let r = app.cmd.run.as_ref().unwrap();
        assert_eq!((r.status.clone(), r.lines.clone()), (crate::command::Status::Exited(0), vec!["ok".to_string()]));
        assert!(root(&d).join("made.txt").exists());
        assert!(names(&app).contains(&"made.txt".to_string()), "the folder is read again");
        assert_eq!(app.cmd.input.text(), "", "the row is cleared, the command in the history");
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.cmd.input.text(), "!touch made.txt && echo ok");
        // Alt+Enter: handed to the main loop, to run with the terminal
        app.cmd.input.set("!htop");
        app.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::ALT));
        assert_eq!(app.shell.as_ref().map(|(c, _)| c.as_str()), Some("htop"));
        // Esc leaves the row; Esc again hides it
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal) && app.cmd_shown);
        app.on_key(key(KeyCode::Esc));
        assert!(!app.cmd_shown);
    }

    #[test]
    fn the_free_space_of_this_drive_shows_bottom_left() {
        let (_d, mut app) = fixture();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 20)).unwrap();
        // read in a thread: the first frames may come before the answer
        let mut screen = Vec::new();
        for _ in 0..100 {
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            screen = term.backend().buffer().content.chunks(140).map(|r| r.iter().map(|c| c.symbol()).collect::<String>()).collect();
            if screen.iter().any(|l| l.contains(" free ")) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let row = screen.iter().find(|l| l.contains(" free ")).unwrap_or_else(|| panic!("{}", screen.join("\n")));
        // on the list's bottom rule, left of the order
        assert!(row.contains("─ ") && row.find(" free ") < row.find("by name"), "{row}");
    }

    #[test]
    fn after_trashing_the_focus_goes_on_in_the_browsing_direction() {
        let (d, mut app) = fixture();
        let r = root(&d);
        for n in ["photo-001.jpg", "photo-002.jpg", "photo-003.jpg", "photo-004.jpg", "photo-005.jpg"] {
            std::fs::write(r.join(n), "x").unwrap();
        }
        app.reload();
        let at = |app: &App| app.focused().map(|e| e.name.clone()).unwrap_or_default();
        type_text(&mut app, "photo-004");
        app.on_key(key(KeyCode::Esc));
        assert_eq!(at(&app), "photo-004.jpg");
        // going up: the one above comes next
        app.on_key(key(KeyCode::Up));
        assert_eq!(at(&app), "photo-003.jpg");
        app.on_key(key(KeyCode::Delete));
        settle(&mut app);
        assert_eq!(at(&app), "photo-002.jpg", "browsing up: the one above");
        // going down: the one below
        app.on_key(key(KeyCode::Down));
        assert_eq!(at(&app), "photo-004.jpg");
        app.on_key(key(KeyCode::Delete));
        settle(&mut app);
        assert_eq!(at(&app), "photo-005.jpg", "browsing down: the one below");
    }

    fn c_sides(app: &App) -> (PathBuf, PathBuf) {
        let Mode::Compare(c) = &app.mode else { panic!() };
        (c.left.clone(), c.right.clone())
    }

    #[test]
    fn up_goes_back_through_the_command_history() {
        let (_d, mut app) = fixture();
        app.cmd.history = vec!["!ls".into(), "hidden".into(), "compare".into()];
        app.on_key(ch(':'));
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.cmd.input.text(), "compare");
        // "compare" names a command, yet ↑ goes on back
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.cmd.input.text(), "hidden");
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.cmd.input.text(), "!ls");
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.cmd.input.text(), "hidden");
    }

    #[test]
    fn a_click_runs_a_command_from_the_list() {
        let (_d, mut app) = fixture();
        app.on_key(ch(':'));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 40)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let &(r, _) = app.hits.commands.iter().find(|(_, n)| *n == "compare").expect("listed");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 2, row: r.y, modifiers: KeyModifiers::NONE });
        // ran: one list, so it says why not
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")), "{:?}", app.message);
        assert!(!matches!(app.mode, Mode::Command));
        assert_eq!(app.cmd.used.last().map(String::as_str), Some("compare"));
    }

    #[test]
    fn the_wheel_moves_through_the_compare_view() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let (a, b) = (r.join("a"), r.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        for i in 0..20 {
            std::fs::write(a.join(format!("file-{i:02}.txt")), "x").unwrap();
        }
        app.go_to(&a);
        app.open_panel(&b);
        app.slide = None;
        app.start_compare();
        let t0 = Instant::now();
        while matches!(&app.mode, Mode::Compare(c) if c.outcome.is_none()) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let l = app.hits.list;
        let wheel = |kind| MouseEvent { kind, column: l.x + 3, row: l.y + 2, modifiers: KeyModifiers::NONE };
        app.on_mouse(wheel(MouseEventKind::ScrollDown));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 3));
        app.on_mouse(wheel(MouseEventKind::ScrollUp));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 0));
        // a click focuses that row
        app.on_mouse(wheel(MouseEventKind::Down(MouseButton::Left)));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.cursor == 2));
        // f: remembered for the next compare
        app.on_key(ch('f'));
        assert_eq!(app.compare_show, Show::All);
    }

    #[test]
    fn down_chooses_from_the_command_list() {
        let (_d, mut app) = fixture();
        app.cmd.used("compare");
        app.on_key(ch(':'));
        // ↓: the first of the list, the last used; Enter runs it
        app.on_key(key(KeyCode::Down));
        assert!(app.cmd.listing && app.cmd.pick == 0);
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Up));
        app.on_key(key(KeyCode::Enter));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")), "{:?}", app.message);
        // ↑ at the top leaves the list
        app.on_key(ch(':'));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Up));
        assert!(!app.cmd.listing);
    }

    #[test]
    fn the_next_pairs_differences_are_asked_ahead() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let (a, b) = (r.join("a"), r.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        for i in 0..6 {
            std::fs::write(a.join(format!("f{i}.txt")), format!("left {i}\n")).unwrap();
            std::fs::write(b.join(format!("f{i}.txt")), format!("right {i}\n")).unwrap();
        }
        app.go_to(&a);
        app.open_panel(&b);
        app.slide = None;
        app.start_compare();
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) && !matches!(&app.mode, Mode::Compare(c) if c.diffs.len() >= 4) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        // the focused one and the next ones, before moving there
        let Mode::Compare(c) = &app.mode else { panic!() };
        assert!(["f0.txt", "f1.txt", "f2.txt", "f3.txt"].iter().all(|n| c.diffs.contains_key(*n)), "{:?}", c.diffs.keys());
    }

    #[test]
    fn a_folder_compared_against_its_snapshot() {
        use crate::compare::State;
        let (d, mut app) = fixture();
        let r = root(&d);
        let live = r.join("install");
        std::fs::create_dir_all(live.join("bin")).unwrap();
        std::fs::write(live.join("bin/tool.dll"), "original").unwrap();
        std::fs::write(live.join("gone.txt"), "x").unwrap();
        std::fs::write(live.join("same.txt"), "same").unwrap();
        let snap = r.join("install.ncdu.json");
        crate::snapshot::write(&live, &snap, &mut |_| {}).unwrap();
        // then: one file changed in place (same size, same date), one gone, one new
        let when = std::fs::metadata(live.join("bin/tool.dll")).unwrap().modified().unwrap();
        std::fs::write(live.join("bin/tool.dll"), "modified").unwrap();
        std::fs::File::options().write(true).open(live.join("bin/tool.dll")).unwrap().set_modified(when).unwrap();
        std::fs::remove_file(live.join("gone.txt")).unwrap();
        std::fs::write(live.join("new.txt"), "n").unwrap();
        // the snapshot opens like a folder
        app.reload();
        let row = app.view.iter().position(|&i| app.entries[i].name == "install.ncdu.json").unwrap();
        app.cursor = row;
        app.on_key(key(KeyCode::Right));
        assert_eq!(app.cwd, snap, "inside the snapshot");
        assert!(app.entries.iter().any(|e| e.name == "bin" && e.is_dir) && app.entries.iter().any(|e| e.name == "gone.txt"));
        // compared: the live folder on the left, the snapshot on the right
        app.go_to(&live);
        app.open_panel(&snap);
        app.slide = None;
        app.start_compare();
        let t0 = Instant::now();
        while !matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        let Mode::Compare(c) = &app.mode else { panic!("comparing") };
        let rows: Vec<(String, State)> = c.outcome.as_ref().unwrap().rows.iter().map(|r| (r.rel.clone(), r.state)).collect();
        assert!(rows.contains(&("bin/tool.dll".into(), State::Differs)), "changed in place: the checksum tells: {rows:?}");
        assert!(rows.contains(&("same.txt".into(), State::Same)), "{rows:?}");
        assert!(rows.contains(&("gone.txt".into(), State::Right)), "{rows:?}");
        assert!(rows.contains(&("new.txt".into(), State::Left)), "{rows:?}");
        // no syncing into or out of a snapshot
        app.on_key(ch('c'));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_none()));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("read-only")));
    }

    #[test]
    fn a_file_on_one_side_previews_as_in_the_list() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let (a, b) = (r.join("a"), r.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(b.join("notes.txt"), "a line only the right has").unwrap();
        std::fs::write(a.join("both.txt"), "one").unwrap();
        std::fs::write(b.join("both.txt"), "two!").unwrap();
        app.go_to(&a);
        app.open_panel(&b);
        app.slide = None;
        app.start_compare();
        let t0 = Instant::now();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
        let shown = |term: &ratatui::Terminal<ratatui::backend::TestBackend>| term.backend().buffer().content.iter().map(|c| c.symbol()).collect::<String>();
        loop {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
            if let Mode::Compare(c) = &mut app.mode
                && let Some(o) = &c.outcome
                && let Some(i) = c.view.iter().position(|&i| o.rows[i].rel == "notes.txt")
                && c.cursor != i
            {
                c.cursor = i;
                app.on_key(key(KeyCode::Null));
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            if shown(&term).contains("a line only the right has") || t0.elapsed() > Duration::from_secs(5) {
                break;
            }
        }
        assert!(shown(&term).contains("a line only the right has"), "the right one's text, in the side pane");
        assert!(matches!(app.mode, Mode::Compare(_)));
    }

    #[test]
    fn a_sync_copies_as_proposed_or_set_and_compares_again() {
        use crate::compare::{Dir, State};
        let (d, mut app) = fixture();
        let r = root(&d);
        let (a, b) = (r.join("a"), r.join("b"));
        std::fs::create_dir_all(a.join("sub")).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("only-left.txt"), "l").unwrap();
        std::fs::write(a.join("sub/deep.txt"), "deep").unwrap();
        std::fs::write(b.join("only-right.txt"), "r").unwrap();
        std::fs::write(b.join("keep-mine.txt"), "mine").unwrap();
        app.go_to(&a);
        app.open_panel(&b);
        app.slide = None;
        app.start_compare();
        let pump = |app: &mut App, until: &dyn Fn(&App) -> bool| {
            let t0 = Instant::now();
            while !until(app) && t0.elapsed() < Duration::from_secs(5) {
                if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                    app.on_msg(m);
                }
            }
        };
        pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
        // proposed: what's on one side goes across, both ways; nothing chosen yet
        let Mode::Compare(c) = &mut app.mode else { panic!() };
        assert_eq!(c.plan(true), [(2, 5, 0), (2, 5, 0)]);
        assert_eq!(c.plan(false), [(0, 0, 0), (0, 0, 0)]);
        // c with nothing chosen chooses all; any other key: as before
        app.on_key(ch('c'));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_some() && c.chosen.len() == 4));
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.is_none() && c.chosen.is_empty()));
        // a: all; Space on keep-mine.txt: not that one
        app.on_key(ch('a'));
        let Mode::Compare(c) = &mut app.mode else { panic!() };
        c.cursor = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "keep-mine.txt").unwrap();
        app.on_key(ch(' '));
        let Mode::Compare(c) = &app.mode else { panic!() };
        assert!(!c.chosen.contains("keep-mine.txt") && c.chosen.len() == 3);
        let row = c.outcome.as_ref().unwrap().rows.iter().find(|r| r.rel == "keep-mine.txt").unwrap();
        assert_eq!(c.dir(row), Dir::ToLeft, "its direction stays, it's just not chosen");
        app.on_key(ch('c'));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.asking.as_ref().is_some_and(|q| q.contains("▶ 2") && q.contains("◀ 1"))));
        app.on_key(ch('y'));
        pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
        assert_eq!(std::fs::read_to_string(b.join("sub/deep.txt")).unwrap(), "deep");
        assert!(b.join("only-left.txt").exists() && a.join("only-right.txt").exists());
        assert!(!a.join("keep-mine.txt").exists(), "left as it is");
        // compared again: only what was left
        let Mode::Compare(c) = &app.mode else { panic!() };
        let left: Vec<(String, State)> = c.view.iter().map(|&i| &c.outcome.as_ref().unwrap().rows[i]).map(|r| (r.rel.clone(), r.state)).collect();
        assert_eq!(left, vec![("keep-mine.txt".to_string(), State::Right)]);
        // chosen to go over a file on the other side: that one crossed out
        std::fs::write(b.join("keep-mine.txt"), "mine, edited").unwrap();
        std::fs::write(a.join("keep-mine.txt"), "older").unwrap();
        let old = std::time::SystemTime::now() - Duration::from_secs(86_400);
        std::fs::File::options().write(true).open(a.join("keep-mine.txt")).unwrap().set_modified(old).unwrap();
        app.on_key(key(KeyCode::F(5)));
        pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if c.outcome.is_some()));
        app.on_key(ch('a'));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 12)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer();
        let crossed: String = buf.content.iter().filter(|c| c.modifier.contains(ratatui::style::Modifier::CROSSED_OUT)).map(|c| c.symbol()).collect();
        assert!(crossed.contains("keep-mine.txt"), "the left one, replaced by the newer right one: {crossed:?}");
        app.on_key(ch('a'));
        // one undo takes the whole sync back (the last sync, before this)
        assert_eq!(app.undo.last().map(|b| b.label.as_str()), Some("Sync 3 items"));
        app.on_key(ch('u'));
        pump(&mut app, &|app| matches!(&app.mode, Mode::Compare(c) if !c.syncing && c.outcome.is_some()) && app.pending == 0);
        assert!(!b.join("sub").exists() && !b.join("only-left.txt").exists() && !a.join("only-right.txt").exists());
        let Mode::Compare(c) = &app.mode else { panic!() };
        assert_eq!(c.view.len(), 4, "all as before, compared again");
    }

    #[test]
    fn the_command_list_starts_with_the_last_used() {
        let (_d, mut app) = fixture();
        let all = app.commands_in_order();
        assert_eq!(all.len(), crate::keymap::ACTIONS.len(), "each once");
        // without keys before those with keys
        let vim = app.cfg.vim_keys();
        let keyed = |a: &crate::keymap::Action| !a.shown_key(vim).is_empty() || app.keymap.shown.iter().any(|(_, n)| *n == a.name);
        let first_keyed = all.iter().position(|a| keyed(a)).unwrap();
        assert!(all[first_keyed..].iter().all(|a| keyed(a)));
        // run from the line: first
        app.cmd.used("compare");
        app.cmd.used("swap_sides");
        let names: Vec<&str> = app.commands_in_order().iter().take(2).map(|a| a.name).collect();
        assert_eq!(names, ["swap_sides", "compare"]);
        app.cmd.used("compare");
        assert_eq!(app.commands_in_order()[0].name, "compare");
        assert_eq!(app.commands_in_order().len(), crate::keymap::ACTIONS.len());
    }

    #[test]
    fn compare_shows_how_the_two_panels_differ() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // only with two panels
        app.start_compare();
        assert!(matches!(app.mode, Mode::Normal) && app.message.as_ref().is_some_and(|m| m.0.contains("two-panel")));
        let (a, b) = (r.join("a"), r.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("same.txt"), "x").unwrap();
        std::fs::copy(a.join("same.txt"), b.join("same.txt")).unwrap();
        let t = std::fs::metadata(a.join("same.txt")).unwrap().modified().unwrap();
        std::fs::File::options().write(true).open(b.join("same.txt")).unwrap().set_modified(t).unwrap();
        std::fs::write(a.join("only-left.txt"), "x").unwrap();
        std::fs::write(b.join("only-right.txt"), "x").unwrap();
        // the right list active: the left one becomes active, and is the left side
        app.go_to(&b);
        app.open_panel(&a);
        app.slide = None;
        app.active_left = false;
        app.on_msg(Msg::Note(String::new()));
        // from the command line: the row goes once the view is open
        app.on_key(ch(':'));
        app.cmd.input.set("compare");
        app.on_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Compare(_)) && !app.cmd_shown, "{:?}", app.message);
        app.on_key(key(KeyCode::Esc));
        app.start_compare();
        assert!(app.active_left);
        let Mode::Compare(c) = &app.mode else { panic!("{:?}", app.message) };
        assert_eq!((c.left.clone(), c.right.clone()), (a.clone(), b.clone()), "the active (left) list is the left side");
        // the outcome arrives from a worker
        let t0 = Instant::now();
        while matches!(&app.mode, Mode::Compare(c) if c.outcome.is_none()) && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        let rows = |app: &App| -> Vec<(String, crate::compare::State)> {
            let Mode::Compare(c) = &app.mode else { panic!() };
            c.view.iter().map(|&i| c.outcome.as_ref().unwrap().rows[i].clone()).map(|r| (r.rel, r.state)).collect()
        };
        use crate::compare::State;
        assert_eq!(rows(&app), vec![("only-left.txt".into(), State::Left), ("only-right.txt".into(), State::Right)], "the same file hidden");
        // counted: on one side only, and the same; nothing on both sides differs
        let Mode::Compare(c) = &app.mode else { panic!() };
        assert_eq!(c.tally(), Tally { only_left: 1, only_right: 1, same: 1, ..Default::default() });
        // s: all, the same files too; then only what changed (nothing here); then back
        app.on_key(ch('f'));
        assert!(rows(&app).contains(&("same.txt".into(), State::Same)));
        app.on_key(ch('f'));
        assert!(rows(&app).is_empty(), "nothing on both sides differs");
        app.on_key(ch('f'));
        app.on_key(ch('f'));
        assert!(app.lit(Lit::CompareShown).is_some());
        // drawn: the title and the states
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("…/root/a ⇄ …/root/b") && screen.contains("only-left.txt") && screen.contains("▶") && screen.contains("Modified"), "{screen}");
        // a text file on both sides, different: → shows its lines by side
        std::fs::write(a.join("notes.txt"), "same line\nleft words\n").unwrap();
        std::fs::write(b.join("notes.txt"), "same line\nright words\n").unwrap();
        app.on_key(key(KeyCode::F(5)));
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
            if let Mode::Compare(c) = &mut app.mode
                && c.outcome.is_some()
            {
                if let Some(i) = c.view.iter().position(|&i| c.outcome.as_ref().unwrap().rows[i].rel == "notes.txt") {
                    c.cursor = i;
                }
                if c.focused().is_some_and(|r| r.rel == "notes.txt") && c.diffs.contains_key("notes.txt") {
                    break;
                }
            }
            app.ask_diff();
        }
        app.on_key(key(KeyCode::Right));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(150, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("left words") && screen.contains("right words") && screen.contains("1 line only left"), "{screen}");
        app.on_key(key(KeyCode::Left));
        assert!(matches!(&app.mode, Mode::Compare(c) if !c.reading));
        // Ctrl+X swaps the sides, here and behind
        let before = (app.active_left, c_sides(&app));
        app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert_eq!((app.active_left, c_sides(&app)), (!before.0, (before.1.1.clone(), before.1.0.clone())));
        assert!(matches!(&app.mode, Mode::Compare(c) if c.tally().only_left == 1 && c.tally().only_right == 1));
        // Shift+Q quits from here too
        app.on_key(ch('Q'));
        assert!(app.quit);
        app.quit = false;
        // Esc: back to the two panels
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal) && app.panel.is_some());
    }

    #[test]
    fn named_commands_run_from_the_command_line() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let run = |app: &mut App, line: &str| {
            app.on_key(ch(':'));
            app.cmd.input.set(line);
            app.on_key(key(KeyCode::Enter));
        };
        // with an argument; the row goes once it ran, as in vim
        run(&mut app, "sort size");
        assert_eq!(app.sort.key, crate::listing::SortKey::Size);
        assert!(matches!(app.mode, Mode::Normal) && !app.cmd_shown);
        // without: the action's key (S: the next sort)
        run(&mut app, "sort");
        assert_eq!(app.sort.key, crate::listing::SortKey::Extension);
        // cd (an alias of goto), relative and quoted
        std::fs::create_dir(r.join("my dir")).unwrap();
        run(&mut app, "cd 'my dir'");
        assert_eq!(app.cwd, r.join("my dir"));
        run(&mut app, "cd ..");
        assert_eq!(app.cwd.canonicalize().unwrap(), r.canonicalize().unwrap());
        // mistakes keep the line, in the row
        run(&mut app, "sort colour");
        assert!(matches!(app.mode, Mode::Command) && app.cmd.input.text() == "sort colour");
        app.on_key(key(KeyCode::Esc));
        run(&mut app, "nosuchthing x");
        assert!(matches!(app.mode, Mode::Command));
        app.on_key(key(KeyCode::Esc));
        // a part of a name: the chosen match runs; ↓ chooses the next, Tab completes
        app.on_key(ch(':'));
        app.cmd.input.set("");
        for c in "hidd".chars() {
            app.on_key(ch(c));
        }
        assert_eq!(app.cmd_list()[0].name, "hidden");
        let before = app.show_hidden;
        app.on_key(key(KeyCode::Enter));
        assert_ne!(app.show_hidden, before, "hidden ran");
        app.on_key(ch(':'));
        for c in "new".chars() {
            app.on_key(ch(c));
        }
        assert_eq!(app.cmd_matches()[0].name, "new_folder");
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.cmd.input.text(), "new_file");
        // history: the commands that ran
        app.cmd.input.set("");
        app.on_key(key(KeyCode::Up));
        assert_eq!(app.cmd.input.text(), "hidd");
    }

    #[test]
    fn the_command_list_is_drawn_while_typing_a_name() {
        let (_d, mut app) = fixture();
        app.on_key(ch(':'));
        for c in "so".chars() {
            app.on_key(ch(c));
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: Vec<String> = term.backend().buffer().content.chunks(120).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
        if std::env::var("SHOW").is_ok() {
            eprintln!("{}", screen.join("\n"));
        }
        let all = screen.join("\n");
        assert!(all.contains("Commands"), "the list's heading");
        assert!(screen.iter().any(|l| l.contains("▌sort") && l.contains("Sort by")), "sort chosen, with its description");
        assert!(screen.iter().any(|l| l.contains(" :so")), "the prompt");
    }

    #[test]
    fn a_folder_on_a_drive_has_the_drive_as_tab_in_its_title() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: r.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, slot: None, read_only: false }]));
        app.go_to(&r.join("src"));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let top: String = term.backend().buffer().content.iter().take(120).map(|c| c.symbol()).collect();
        assert!(top.contains(" STICK ") && top.contains("src"), "{top}");
        assert!(!top.contains(&r.to_string_lossy().into_owned()), "not the mount path: {top}");
    }

    #[test]
    fn the_zip_command_packs_the_focused_folder() {
        let (d, mut app) = fixture();
        let r = root(&d);
        type_text(&mut app, "src");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch(':'));
        app.cmd.input.set("zip");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(r.join("src.zip").exists() && !r.join("src").exists());
        assert_eq!(app.focused().map(|e| e.name.as_str()), Some("src.zip"), "the zip is focused");
        // a file: refused
        app.on_key(ch(':'));
        app.cmd.input.set("zip");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(!r.join("src.zip.zip").exists());
    }

    #[test]
    fn bang_opens_the_command_line_for_a_shell_command_in_vim() {
        let (_d, mut app) = fixture_with(Config::default());
        app.on_key(ch('!'));
        assert!(matches!(app.mode, Mode::Command));
        assert_eq!(app.cmd.input.text(), "!");
        assert!(!app.cmd_list_shown(), "a shell command: no list of commands");
    }

    #[cfg(unix)]
    #[test]
    fn the_wheel_scrolls_the_command_output() {
        let (_d, mut app) = fixture();
        app.on_key(ch(':'));
        app.cmd.input.set("!seq 1 100");
        app.on_key(key(KeyCode::Enter));
        let t = Instant::now();
        while app.cmd.running() && t.elapsed() < Duration::from_secs(10) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        app.hits.preview = Rect { x: 50, y: 2, width: 30, height: 20 };
        let wheel = |kind, x| MouseEvent { kind, column: x, row: 5, modifiers: KeyModifiers::NONE };
        app.on_mouse(wheel(MouseEventKind::ScrollUp, 60));
        assert_eq!(app.cmd.run.as_ref().unwrap().scroll, 3, "up: back into the output");
        app.on_mouse(wheel(MouseEventKind::ScrollDown, 60));
        assert_eq!(app.cmd.run.as_ref().unwrap().scroll, 0, "down: to the end again");
        assert!(matches!(app.mode, Mode::Command), "the row keeps the focus");
        app.on_mouse(wheel(MouseEventKind::Down(MouseButton::Left), 5));
        assert!(matches!(app.mode, Mode::Normal), "a click elsewhere goes back to the list");
    }

    /// The fixture with another config (the vim keys unless it says otherwise).
    fn fixture_with(cfg: Config) -> (tempfile::TempDir, App) {
        let (d, _) = fixture();
        let app = App::new(Config { show_hidden: false, ..cfg }, root(&d), test_env(d.path()));
        (d, app)
    }

    #[test]
    fn git_marks_and_branch_in_a_repository() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(&r).args(args).output();
        if !git(&["init", "-q", "-b", "trunk"]).is_ok_and(|o| o.status.success()) {
            return; // no git here: nothing to test
        }
        std::fs::write(r.join(".gitignore"), "beta.rs\n").unwrap();
        app.reload();
        let t0 = Instant::now();
        while app.git.is_none() && t0.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let rows: Vec<String> = term.backend().buffer().content.chunks(160).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
        assert!(rows[0].contains("⎇ trunk"), "{}", rows[0]);
        let alpha = rows.iter().find(|l| l.contains("alpha.txt")).unwrap();
        assert!(alpha.contains("+ "), "untracked: {alpha}");
        let src = rows.iter().find(|l| l.contains("src/")).unwrap();
        assert!(src.contains("+ "), "an untracked folder: {src}");
        let beta = rows.iter().find(|l| l.contains("beta.rs")).unwrap();
        assert!(!beta.contains("+ ") && beta.contains("beta.rs  (ignored)"), "ignored, not marked, labeled: {beta}");
        // outside a repository: nothing
        app.cfg.git = false;
        app.reload();
        assert!(app.git.is_none());
    }

    #[test]
    fn size_bars_right_of_the_sizes() {
        let (d, mut app) = fixture();
        std::fs::write(root(&d).join("big.bin"), vec![0u8; 4000]).unwrap();
        std::fs::write(root(&d).join("half.bin"), vec![0u8; 2000]).unwrap();
        app.reload();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 14)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer();
        let rows: Vec<String> = buf.content.chunks(160).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
        let big = rows.iter().find(|r| r.contains("big.bin")).unwrap();
        let half = rows.iter().find(|r| r.contains("half.bin")).unwrap();
        assert!(big.contains("4.0k  █████  "), "right of the size: {big}");
        assert!(half.contains("2.0k  ██▌    ") && !half.contains("███"), "{half}");
        // off in the config: none
        app.cfg.size_bars = false;
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        assert!(!term.backend().buffer().content.iter().any(|c| c.symbol() == "█"));
    }

    #[test]
    fn into_a_folder_the_new_list_slides_in_from_the_right() {
        let (d, mut app) = fixture_with(Config { transitions: true, transition_ms: 300, ..Config::default() });
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 12)).unwrap();
        let col = |term: &ratatui::Terminal<ratatui::backend::TestBackend>, text: &str| {
            let rows: Vec<String> = term.backend().buffer().content.chunks(120).map(|r| r.iter().map(|c| c.symbol()).collect()).collect();
            rows.iter().find_map(|r| r.find(text).map(|i| r[..i].chars().count()))
        };
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let resting = col(&term, "alpha.txt").expect("listed");
        app.go_to(&root(&d).join("src"));
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let moving = col(&term, "main.rs").expect("listed, on its way");
        assert!(moving > resting, "starts to the right: {moving} vs {resting}");
        std::thread::sleep(app.turn_len() + Duration::from_millis(20));
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        assert_eq!(col(&term, "main.rs"), Some(resting), "then where it belongs");
        assert!(app.turn.is_none());
    }

    #[test]
    fn config_opens_made_with_the_defaults_and_resets_with_undo() {
        let (d, mut app) = fixture();
        let p = d.path().join("side/config.toml");
        assert!(!p.exists());
        // :config: made, every default in it, and open in quick edit there
        app.open_config();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), crate::config::DEFAULT);
        let t = Instant::now();
        while !matches!(app.mode, Mode::Edit(_)) && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert!(matches!(&app.mode, Mode::Edit(ed) if ed.path == p), "editing the config");
        assert_eq!(app.cwd, d.path().join("side"));
        app.mode = Mode::Normal;
        // :config_reset: what was changed goes, the defaults come back; u undoes that
        std::fs::write(&p, "wrap = false\n").unwrap();
        app.reset_config();
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), crate::config::DEFAULT);
        app.reset_config();
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("default already")));
        app.undo_last();
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "wrap = false\n");
    }

    #[test]
    fn a_snapshot_shows_a_slash_and_opens_in_the_other_list() {
        let (d, mut app) = fixture();
        let r = root(&d);
        crate::snapshot::write(&r.join("src"), &r.join("src.ncdu.json"), &mut |_| {}).unwrap();
        app.reload();
        let t = Instant::now();
        while !app.enterable.contains_key(&r.join("src.ncdu.json")) && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert!(app.enterable.contains_key(&r.join("src.ncdu.json")), "found to open as a folder");
        assert!(!app.enterable.contains_key(&r.join("Cargo.toml")));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 12)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content.iter().map(|c| c.symbol()).collect();
        assert!(text.contains("src.ncdu.json/  (snapshot)"), "drawn with a slash, said what it is");
        // Ctrl+→ on it: it's the other list
        type_text(&mut app, "ncdu");
        app.on_key(key(KeyCode::Esc));
        app.on_key(KeyEvent::new(KeyCode::Right, KeyModifiers::CONTROL));
        let p = app.panel.as_ref().expect("two panels");
        assert_eq!(p.dir, r.join("src.ncdu.json"));
        assert!(p.entries.iter().any(|e| e.name == "main.rs"), "{:?}", p.entries.iter().map(|e| &e.name).collect::<Vec<_>>());
    }

    #[test]
    fn two_lazyfiles_quitting_keep_both_histories() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("root");
        for n in ["a", "b", "c"] {
            std::fs::create_dir_all(r.join(n)).unwrap();
        }
        let env = || test_env(d.path());
        let mut one = App::new(Config::default(), r.clone(), env());
        let mut two = App::new(Config::default(), r.clone(), env());
        one.back = vec![r.join("a")];
        two.back = vec![r.join("b")];
        one.cmd.history = vec!["ls".into()];
        two.cmd.history = vec!["make".into()];
        one.save_session();
        two.go_to(&r.join("c"));
        two.save_session();
        let h = crate::session::Session::load(Some(&d.path().join("side/session.json"))).history;
        assert!(h.contains(&r.join("a")) && h.contains(&r.join("b")), "the first one's folders kept: {h:?}");
        assert_eq!(h.last(), Some(&two.cwd), "ends where the last one was left");
        let c = crate::session::Session::load(Some(&d.path().join("side/session.json"))).command_history;
        assert_eq!(c, ["ls", "make"], "both command lines' histories, the last one's newest");
    }

    #[test]
    fn two_weighty_commands_in_a_blink_the_second_is_held_back() {
        let (_d, mut app) = fixture_with(Config { keyboard_guard_ms: 500, ..Config::default() });
        // undo, then redo right after: the redo doesn't run
        let guard = |app: &App| app.message.as_ref().is_some_and(|m| m.0.contains("keyboard_guard_ms"));
        app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
        assert!(!guard(&app), "the first one isn't held back");
        app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
        assert!(guard(&app) && app.message.as_ref().unwrap().0.contains("redo") && app.message.as_ref().unwrap().1, "{:?}", app.message);
        // the same command again is no mashing (redo, redo)
        app.message = None;
        app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
        assert!(!guard(&app));
        // and after a moment a different one is fine
        std::thread::sleep(Duration::from_millis(550));
        app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
        assert!(!guard(&app));
        // off: nothing held back
        app.cfg.keyboard_guard_ms = 0;
        app.on_key(KeyEvent::new(KeyCode::Char('U'), KeyModifiers::SHIFT));
        app.on_key(KeyEvent::new(KeyCode::Char('Y'), KeyModifiers::SHIFT));
        assert!(!app.message.as_ref().is_some_and(|m| m.0.contains("keyboard_guard_ms")));
    }

    #[test]
    fn vim_w_wraps_and_shift_w_pins() {
        let (_d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
        let was = app.wrap;
        app.on_key(ch('w'));
        assert_eq!(app.wrap, !was, "w: wrap");
        app.on_key(ch('W'));
        assert!(app.message.as_ref().is_some_and(|m| m.0.starts_with("Space 1")), "W: a space: {:?}", app.message);
    }

    #[test]
    fn vim_keys_move_and_slash_filters() {
        let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
        // src/, alpha.txt, beta.rs, Cargo.toml
        app.on_key(ch('j'));
        app.on_key(ch('j'));
        assert_eq!(app.cursor, 2);
        app.on_key(ch('k'));
        assert_eq!(app.cursor, 1);
        app.on_key(ch('G'));
        assert_eq!(app.cursor, 3, "G: the last");
        app.on_key(ch('g'));
        app.on_key(ch('g'));
        assert_eq!(app.cursor, 0, "gg: the first");
        app.on_key(ch('l'));
        assert_eq!(app.cwd, root(&d).join("src"), "l: into the folder");
        app.on_key(ch('h'));
        assert_eq!(app.cwd, root(&d), "h: back up");
        // plain letters don't filter; / does, Enter keeps it, Esc clears it
        app.on_key(ch('b'));
        assert!(app.filter.is_empty());
        app.on_key(ch('/'));
        for c in "beta".chars() {
            app.on_key(ch(c));
        }
        assert_eq!(app.filter, "beta");
        assert!(app.filtering);
        app.on_key(key(KeyCode::Enter));
        assert!(!app.filtering && app.filter == "beta", "Enter keeps the filter");
        assert_eq!(app.focused().map(|e| e.name.as_str()), Some("beta.rs"));
        app.on_key(key(KeyCode::Esc));
        assert!(app.filter.is_empty());
        // Shift commands still work (S sorts), as do their plain letters (s)
        let before = app.sort.key;
        app.on_key(ch('S'));
        assert_ne!(app.sort.key, before);
        app.on_key(ch('s'));
        app.on_key(ch('s'));
        app.on_key(ch('s'));
        assert_eq!(app.sort.key, before, "four keys: around once");
        // J: extend the selection downwards
        app.on_key(ch('g'));
        app.on_key(ch('g'));
        app.on_key(ch('J'));
        assert_eq!(app.selection.len(), 2);
    }

    #[test]
    fn vim_keys_commands_need_no_shift() {
        let (d, mut app) = fixture_with(Config { keys: "vim".into(), ..Config::default() });
        app.on_key(ch('.'));
        assert!(app.show_hidden, ". shows hidden files");
        app.on_key(ch('.'));
        app.on_key(ch('n'));
        assert!(matches!(app.mode, Mode::Input { kind: InputKind::NewFolder, .. }), "n: new folder");
        app.on_key(key(KeyCode::Esc));
        // alpha.txt to the trash and back
        app.on_key(ch('j'));
        app.on_key(ch('d'));
        settle(&mut app);
        assert!(!root(&d).join("alpha.txt").exists());
        assert!(app.lit(Lit::Undo).is_some() && app.animating(), "the undo hint lights up");
        app.on_key(ch('u'));
        settle(&mut app);
        assert!(root(&d).join("alpha.txt").exists(), "u: undo");
        // H L: history back and forward
        app.on_key(ch('g'));
        app.on_key(ch('g'));
        app.on_key(ch('l'));
        app.jumping = true;
        app.on_key(ch('h'));
        app.on_key(ch('H'));
        assert_eq!(app.cwd, root(&d).join("src"), "H: back where we were");
    }

    #[test]
    fn vim_labels() {
        use crate::ui::vim_label;
        assert_eq!(vim_label("M  F6"), "m  F6");
        assert_eq!(vim_label("H"), ".");
        assert_eq!(vim_label("G  ctrl-l"), "ctrl-l");
        assert_eq!(vim_label("tab  ⇧↑↓ J K"), "tab  ⇧↑↓ J K");
        assert_eq!(vim_label("type"), "/");
        assert_eq!(vim_label("ctrl-c"), "ctrl-c");
    }

    #[test]
    fn bindings_from_the_config() {
        let toml = "unbind = [\"d\"]\n[bindings]\ntrash = \"x\"\ngoto = \"ctrl-o\"\nfilter = \"f\"\n";
        let cfg: Config = toml::from_str(toml).unwrap();
        assert_eq!(cfg.keys, "vim");
        let (d, mut app) = fixture_with(cfg);
        assert!(app.keymap.warnings.is_empty(), "{:?}", app.keymap.warnings);
        app.on_key(ch('j')); // alpha.txt
        app.on_key(ch('d'));
        settle(&mut app);
        assert!(root(&d).join("alpha.txt").exists(), "d is unbound");
        app.on_key(ch('x'));
        settle(&mut app);
        assert!(!root(&d).join("alpha.txt").exists(), "x trashes");
        // goto's built-in key is G, which the vim keys use for the last row: the binding
        // still goes to "go to a path"
        let mut k = key(KeyCode::Char('o'));
        k.modifiers = KeyModifiers::CONTROL;
        app.on_key(k);
        assert!(matches!(app.mode, Mode::Input { kind: InputKind::GoTo, .. }));
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('f'));
        assert!(app.filtering, "f: the filter, as /");
    }

    #[test]
    fn enter_after_typing_a_filter_opens_the_match() {
        let (d, mut app) = fixture_with(Config::default());
        app.on_key(ch('/'));
        app.on_key(ch('s'));
        app.on_key(ch('r'));
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, root(&d).join("src"), "one Enter: into the folder");
        assert!(!app.filtering && app.filter.is_empty());
        // → while typing goes in too, and the typing ends there
        app.on_key(ch('h'));
        app.on_key(ch('/'));
        app.on_key(ch('s'));
        app.on_key(key(KeyCode::Right));
        assert_eq!(app.cwd, root(&d).join("src"));
        assert!(!app.filtering);
    }

    #[test]
    fn default_keys_still_filter_by_typing() {
        let (_d, mut app) = fixture();
        app.on_key(ch('j'));
        assert_eq!(app.filter, "j");
    }

    #[test]
    fn editor_external_opens_the_editor_instead_of_quick_edit() {
        let (d, mut app) = fixture_with(Config { editor: "external".into(), editor_command: "my-editor --wait".into(), keys: "commander".into(), ..Config::default() });
        assert_eq!(app.cfg.editor_cmd(), "my-editor --wait");
        app.on_key(key(KeyCode::Down)); // alpha.txt
        app.on_key(key(KeyCode::Right)); // read it
        assert!(app.reading);
        app.on_key(key(KeyCode::Right)); // edit: the editor, not quick edit
        assert_eq!(app.edit.as_deref(), Some(root(&d).join("alpha.txt").as_path()));
        assert!(!matches!(app.mode, Mode::Edit(_)));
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
        assert_eq!(app.cwd, root(&d).join("src"));
        assert_eq!(app.focused().unwrap().name, "main.rs");
        app.on_key(key(KeyCode::Backspace));
        assert_eq!(app.cwd, root(&d));
        assert_eq!(app.focused().unwrap().name, "src");
    }

    #[test]
    fn selection_survives_folders() {
        let (d, mut app) = fixture();
        app.on_key(key(KeyCode::Down));
        app.on_key(ch(' '));
        assert!(app.selection.contains(&root(&d).join("alpha.txt")));
        app.on_key(key(KeyCode::Home));
        app.on_key(key(KeyCode::Enter));
        app.on_key(ch(' '));
        assert_eq!(app.selection.len(), 2);
        assert_eq!(app.selection_dirs().len(), 2);
        assert!(app.has_selection_below(&root(&d)));
        app.on_key(key(KeyCode::Esc));
        assert!(app.selection.is_empty());
    }

    #[test]
    fn hidden_toggle() {
        let (_d, mut app) = fixture();
        app.on_key(ch('H'));
        assert!(names(&app).contains(&".hidden".to_string()));
    }

    fn type_text(app: &mut App, t: &str) {
        for c in t.chars() {
            app.on_key(key(KeyCode::Char(c)));
        }
    }

    #[test]
    fn move_selection_here_and_undo() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // select alpha.txt, walk into src, Shift+M
        app.on_key(ch('a'));
        app.on_key(ch('l'));
        app.on_key(ch(' '));
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Home));
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, r.join("src"));
        app.on_key(ch('M'));
        settle(&mut app);
        assert!(r.join("src/alpha.txt").exists());
        assert!(!r.join("alpha.txt").exists());
        assert!(app.selection.is_empty());
        assert_eq!(app.focused().unwrap().name, "alpha.txt");
        assert_eq!(app.undo.len(), 1);
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(r.join("alpha.txt").exists());
        assert!(!r.join("src/alpha.txt").exists());
        assert_eq!(app.redo.len(), 1);
        app.on_key(ch('Y'));
        settle(&mut app);
        assert!(r.join("src/alpha.txt").exists());
    }

    #[test]
    fn copy_conflict_asks() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("src/beta.rs"), "old").unwrap();
        type_text(&mut app, "beta");
        app.on_key(ch(' '));
        app.on_key(key(KeyCode::Esc));
        app.go_to(&r.join("src"));
        app.on_key(ch('C'));
        assert!(matches!(app.mode, Mode::Conflict { .. }));
        app.on_key(key(KeyCode::Char('k')));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("src/beta (2).rs")).unwrap(), "x");
        assert_eq!(std::fs::read_to_string(r.join("src/beta.rs")).unwrap(), "old");
    }

    #[test]
    fn move_with_nothing_to_bring_here_picks_a_target() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // no history, no spaces: the list opens for a typed path; Esc, nothing moves
        app.on_key(ch('M'));
        assert!(matches!(app.mode, Mode::History(_)));
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.pending, 0);
        // having been somewhere: M on a file here picks from the history
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.go_to(&out);
        app.go_to(&r);
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('M'));
        assert!(matches!(&app.mode, Mode::History(h) if h.send == Some(true)));
        assert_eq!(app.cwd, out, "the list shows the target");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(out.join("alpha.txt").exists() && !r.join("alpha.txt").exists());
        assert_eq!(app.cwd, r, "back where it started");
        // C with the selection here: copies
        app.selection.insert(r.join("beta.rs"));
        app.on_key(ch('C'));
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(out.join("beta.rs").exists() && r.join("beta.rs").exists());
    }

    #[test]
    fn rename_inline() {
        let (d, mut app) = fixture();
        type_text(&mut app, "alpha");
        app.on_key(ch('R'));
        // cursor before ".txt"
        type_text(&mut app, "-2");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(root(&d).join("alpha-2.txt").exists());
        assert_eq!(app.focused().unwrap().name, "alpha-2.txt");
    }

    #[test]
    fn new_folder_and_undo() {
        let (d, mut app) = fixture();
        app.on_key(ch('N'));
        type_text(&mut app, "Photos");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(root(&d).join("Photos").is_dir());
        assert_eq!(app.focused().unwrap().name, "Photos");
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(!root(&d).join("Photos").exists());
    }

    #[test]
    fn trash_one_without_question_many_with() {
        let (d, mut app) = fixture();
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Delete));
        settle(&mut app);
        assert!(!root(&d).join("alpha.txt").exists());
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('A'));
        app.on_key(ch('D'));
        assert!(matches!(app.mode, Mode::Confirm { .. }));
        app.on_key(key(KeyCode::Char('n')));
        assert!(root(&d).join("beta.rs").exists());
        app.on_key(ch('D'));
        app.on_key(key(KeyCode::Char('y')));
        settle(&mut app);
        assert!(!root(&d).join("beta.rs").exists());
        // undo brings them back
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(root(&d).join("beta.rs").exists());
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(root(&d).join("alpha.txt").exists());
    }

    #[test]
    fn a_folder_goes_to_the_trash_only_after_a_question_unless_told_not_to_ask() {
        let (d, mut app) = fixture();
        type_text(&mut app, "src");
        app.on_key(key(KeyCode::Delete));
        assert!(matches!(app.mode, Mode::Confirm { dont_ask: true, .. }), "a folder asks");
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Move the folder src to the trash?") && screen.contains("don't ask again"));
        // another key: nothing happens
        app.on_key(ch('n'));
        assert!(root(&d).join("src").is_dir());
        // a: yes, and not again (written in the config, nothing else there changes)
        let config = d.path().join("side/config.toml");
        std::fs::create_dir_all(config.parent().unwrap()).unwrap();
        std::fs::write(&config, "# mine\nkeys = \"commander\"\n\n[bindings]\ntrash = \"x\"\n").unwrap();
        app.on_key(key(KeyCode::Delete));
        app.on_key(ch('a'));
        settle(&mut app);
        assert!(!root(&d).join("src").exists());
        assert_eq!(std::fs::read_to_string(&config).unwrap(), "confirm_trash = \"multiple\"\n# mine\nkeys = \"commander\"\n\n[bindings]\ntrash = \"x\"\n");
        std::fs::create_dir(root(&d).join("docs")).unwrap();
        app.reload();
        app.on_key(key(KeyCode::Esc));
        type_text(&mut app, "docs");
        app.on_key(key(KeyCode::Delete));
        settle(&mut app);
        assert!(matches!(app.mode, Mode::Normal) && !root(&d).join("docs").exists(), "no question now");
        // several still ask, without the offer
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('A'));
        app.on_key(ch('D'));
        assert!(matches!(app.mode, Mode::Confirm { dont_ask: false, .. }));
    }

    #[test]
    fn a_typed_path_is_where_m_moves_to() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let screen = |app: &mut App| {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            term.backend().buffer().content().iter().map(|c| c.symbol()).collect::<String>()
        };
        // a new folder beside this one: made, and the file goes in; you stay here
        type_text(&mut app, "alpha");
        app.on_key(ch('M'));
        assert!(matches!(&app.mode, Mode::History(h) if h.send == Some(true)), "opens with no history too");
        type_text(&mut app, "../archive");
        assert_eq!(app.history_focused(), Some(d.path().join("archive")));
        assert!(screen(&mut app).contains("archive/ new folder"));
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(d.path().join("archive/alpha.txt").is_file() && !r.join("alpha.txt").exists());
        assert_eq!(app.cwd, r);
        // Tab completes a folder name
        app.on_key(key(KeyCode::Esc));
        type_text(&mut app, "beta");
        app.on_key(ch('M'));
        type_text(&mut app, "./s");
        app.on_key(key(KeyCode::Tab));
        assert!(matches!(&app.mode, Mode::History(h) if h.filter == "./src/"));
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(r.join("src/beta.rs").is_file());
        // .. : up one
        app.on_key(key(KeyCode::Esc));
        type_text(&mut app, "cargo");
        app.on_key(ch('M'));
        type_text(&mut app, "..");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert!(d.path().join("Cargo.toml").is_file());
        // two parts new: not made, said
        app.on_key(key(KeyCode::Esc));
        type_text(&mut app, "src");
        app.on_key(ch('M'));
        type_text(&mut app, "../a/b");
        app.on_key(key(KeyCode::Enter));
        assert!(r.join("src").is_dir() && !d.path().join("a").exists());
        assert!(matches!(app.mode, Mode::History(_)), "stays open to fix the path");
    }

    #[test]
    fn duplicate_makes_a_copy_under_a_new_name() {
        let (d, mut app) = fixture();
        let r = root(&d);
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch(':'));
        app.cmd.input.set("duplicate");
        app.on_key(key(KeyCode::Enter));
        // starts from its own name, the cursor before the extension
        assert!(matches!(&app.mode, Mode::Input { kind: InputKind::Duplicate, input, .. } if input.text() == "alpha.txt"));
        type_text(&mut app, "-draft");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("alpha-draft.txt")).unwrap(), "x");
        assert!(r.join("alpha.txt").is_file(), "the original stays");
        // a name that's taken: refused, nothing overwritten
        app.on_key(ch(':'));
        app.cmd.input.set("duplicate");
        app.on_key(key(KeyCode::Enter));
        if let Mode::Input { input, .. } = &mut app.mode {
            input.set("beta.rs");
        }
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("beta.rs")).unwrap(), "x");
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("exists")), "{:?}", app.message.as_ref().map(|m| &m.0));
        // undo takes the copy away again
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(!r.join("alpha-draft.txt").exists() && r.join("alpha.txt").is_file());
    }

    #[test]
    fn toggles_history_and_two_panels_survive_a_restart() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        assert!(!app.show_hidden);
        app.on_key(ch('H'));
        app.on_key(ch('S'));
        let sort = app.sort;
        // visit src, come back; two panels, the other list on out with a filter
        app.go_to(&r.join("src"));
        app.arrived = Instant::now() - Duration::from_secs(5);
        app.go_to(&r);
        app.open_panel(&out);
        app.panel.as_mut().unwrap().filter = "x".into();
        app.active_left = false;
        app.compare_show = Show::All;
        app.save_session();
        // a new start, in another folder
        let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
        let again = App::new(cfg, r.join("src"), test_env(d.path()));
        assert!(again.show_hidden, "the toggle as left wins over the config");
        assert_eq!(again.sort, sort);
        assert!(again.back.contains(&r), "where it was left is a step back");
        assert!(!again.back.contains(&r.join("src")), "not the folder it starts in");
        let p = again.panel.as_ref().expect("two panels again");
        assert_eq!((p.dir.clone(), p.filter.as_str()), (out.clone(), "x"));
        assert!(!again.active_left, "on the side they were");
        assert_eq!(again.compare_show, Show::All, "the compare view lists as it did");
        assert!(p.entries.is_empty() || p.entries.iter().all(|e| e.path.starts_with(&out)), "listed");
        // the other list's folder gone: one panel
        std::fs::remove_dir(&out).unwrap();
        let cfg = Config { show_hidden: false, keys: "commander".into(), ..Config::default() };
        assert!(App::new(cfg, r.clone(), test_env(d.path())).panel.is_none());
    }

    #[test]
    fn an_archive_is_entered_like_a_folder_and_nothing_changes_inside() {
        use std::io::Write;
        let (d, mut app) = fixture();
        let r = root(&d);
        let zp = r.join("pack.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, body) in [("docs/a.txt", "hello"), ("docs/deep/b.txt", "bb"), ("readme.md", "hi")] {
            z.start_file(name, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        app.reload();
        // Enter goes in
        type_text(&mut app, "pack");
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, zp);
        assert_eq!(app.archive.as_deref(), Some(zp.as_path()));
        let names: Vec<&str> = app.view.iter().map(|&i| app.entries[i].name.as_str()).collect();
        assert_eq!(names, ["docs", "readme.md"]);
        let docs = app.entries.iter().find(|e| e.name == "docs").unwrap();
        assert!(docs.is_dir && docs.size == 7, "a folder's size from the index");
        // into a folder inside, and back up and out
        app.on_key(key(KeyCode::Right));
        assert_eq!(app.cwd, zp.join("docs"));
        let names: Vec<&str> = app.view.iter().map(|&i| app.entries[i].name.as_str()).collect();
        assert_eq!(names, ["deep", "a.txt"]);
        // nothing changes inside (yet): said, the archive untouched
        let before = std::fs::read(&zp).unwrap();
        app.on_key(key(KeyCode::End));
        app.on_key(key(KeyCode::Delete));
        settle(&mut app);
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("Inside an archive")), "{:?}", app.message);
        assert_eq!(std::fs::read(&zp).unwrap(), before);
        app.on_key(key(KeyCode::Left));
        assert_eq!(app.cwd, zp);
        assert_eq!(app.focused().unwrap().name, "docs", "back on the folder it came from");
        app.on_key(key(KeyCode::Left));
        assert_eq!(app.cwd, r);
        assert!(app.archive.is_none());
        assert_eq!(app.focused().unwrap().name, "pack.zip");
        // the history steps back into it
        app.go_to(&zp.join("docs/deep"));
        assert_eq!(app.cwd, zp.join("docs/deep"));
    }

    #[test]
    fn undo_survives_restart() {
        let (d, mut app) = fixture();
        app.on_key(ch('N'));
        type_text(&mut app, "keep");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        let app2 = App::new(Config::default(), root(&d), test_env(d.path()));
        assert_eq!(app2.undo.len(), 1);
    }

    #[test]
    fn path_completion() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("Pictures")).unwrap();
        std::fs::create_dir(d.path().join("Public")).unwrap();
        let base = format!("{}/", d.path().display());
        assert_eq!(complete_path(&format!("{base}Pi")), Some(format!("{base}Pictures/")));
        assert_eq!(complete_path(&format!("{base}p")), Some(format!("{base}P")));
    }

    #[test]
    fn wheel_scrolls_without_moving_the_cursor() {
        let (d, mut app) = fixture();
        for i in 0..50 {
            std::fs::write(root(&d).join(format!("f{i:02}")), "x").unwrap();
        }
        app.reload();
        app.hits.list = Rect::new(0, 0, 40, 10);
        let wheel = |kind| MouseEvent { kind, column: 5, row: 5, modifiers: KeyModifiers::NONE };
        app.on_mouse(wheel(MouseEventKind::ScrollDown));
        app.on_mouse(wheel(MouseEventKind::ScrollDown));
        assert_eq!(app.cursor, 0);
        assert_eq!(app.offset, 6);
        assert!(!app.follow);
        // a key brings the cursor back into view
        app.on_key(key(KeyCode::Down));
        assert!(app.follow);
        assert_eq!(app.cursor, 1);
    }

    #[test]
    fn wheel_over_the_preview_scrolls_the_text() {
        let (d, mut app) = fixture();
        let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
        std::fs::write(root(&d).join("long.txt"), text).unwrap();
        app.reload();
        type_text(&mut app, "long");
        app.on_key(key(KeyCode::Esc));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        for _ in 0..200 {
            app.ask_preview();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            if app.hits.preview.height > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let r = app.hits.preview;
        assert!(r.height > 0, "text preview drawn");
        let wheel = |kind| MouseEvent { kind, column: r.x + 2, row: r.y + 2, modifiers: KeyModifiers::NONE };
        let cursor = app.cursor;
        app.on_mouse(wheel(MouseEventKind::ScrollDown));
        app.on_mouse(wheel(MouseEventKind::ScrollDown));
        let path = root(&d).join("long.txt");
        assert_eq!(app.preview_offset(&path), 6);
        assert_eq!(app.cursor, cursor, "the list didn't move");
        assert_eq!(app.offset, 0);
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("line 6 ") && !text.contains("line 5 "), "drawn from line 6");
        app.on_mouse(wheel(MouseEventKind::ScrollUp));
        assert_eq!(app.preview_offset(&path), 3);
    }

    #[test]
    fn right_on_a_file_reads_it() {
        let (d, mut app) = fixture();
        let text: String = (0..300).map(|i| format!("line {i}\n")).collect();
        std::fs::write(root(&d).join("long.txt"), text).unwrap();
        app.reload();
        type_text(&mut app, "long");
        app.on_key(key(KeyCode::Esc));
        let cursor = app.cursor;
        app.on_key(key(KeyCode::Right));
        assert!(app.reading);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        for _ in 0..200 {
            app.ask_preview();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            if app.hits.preview.height > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let path = root(&d).join("long.txt");
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.preview_offset(&path), 2);
        assert_eq!(app.cursor, cursor, "↑↓ scroll, the list stays");
        let mut up = key(KeyCode::Up);
        up.modifiers = KeyModifiers::SHIFT;
        app.on_key(up);
        assert_eq!(app.cursor, cursor - 1, "Shift+↑ goes to the previous file");
        assert!(app.reading && app.selection.is_empty());
        app.on_key(key(KeyCode::Left));
        assert!(!app.reading);
        // a letter ends reading and goes into the filter
        app.on_key(key(KeyCode::Right));
        app.on_key(ch('a'));
        assert!(!app.reading);
        assert_eq!(app.filter, "a");
    }

    #[test]
    fn no_flash_on_first_look() {
        let (d, mut app) = fixture();
        assert!(app.flash.is_empty(), "starting doesn't flash");
        std::fs::write(root(&d).join("new.txt"), "x").unwrap();
        app.reload();
        assert!(app.flash.contains_key(&root(&d).join("new.txt")));
        assert_eq!(app.flash.len(), 1);
        app.go_to(&root(&d).join("src"));
        assert!(!app.flash.contains_key(&root(&d).join("src/main.rs")), "entering a folder doesn't flash");
    }

    #[test]
    fn sidebar_filters_narrow_the_search() {
        let (d, mut app) = fixture();
        app.on_key(ch('/'));
        wait_search(&mut app);
        let Mode::Search(s) = &mut app.mode else { panic!() };
        let all = s.hits.len();
        s.toggle_ext("rs");
        assert!(s.hits.iter().all(|&i| s.paths[i].0.ends_with(".rs")));
        assert!(s.hits.len() < all);
        // Backspace with nothing typed drops the filter
        app.on_key(key(KeyCode::Backspace));
        let Mode::Search(s) = &app.mode else { panic!() };
        assert_eq!(s.hits.len(), all);
        // a click on a size row in the drawn sidebar filters by it
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let (r, facet) = app.hits.facets.iter().find(|(_, f)| matches!(f, Facet::Size(_))).cloned().expect("size rows drawn");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
        let Mode::Search(s) = &app.mode else { panic!() };
        let Facet::Size(b) = facet else { unreachable!() };
        assert_eq!(s.size_filter, Some(b));

        // Backspace: first the filter, then out of the search, staying put
        app.on_key(key(KeyCode::Backspace));
        assert!(matches!(app.mode, Mode::Search(_)));
        app.on_key(key(KeyCode::Backspace));
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.cwd, root(&d));
    }

    #[test]
    fn wheel_over_the_sidebar_scrolls_the_extensions() {
        let (d, mut app) = fixture();
        for e in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l"] {
            std::fs::write(root(&d).join(format!("file.{e}")), "x").unwrap();
        }
        app.on_key(ch('/'));
        wait_search(&mut app);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        // "show more", then the wheel over the sidebar scrolls the extensions, not the list
        let (r, _) = app.hits.facets.iter().find(|(_, f)| *f == Facet::MoreExts).cloned().expect("show more drawn");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let sum = app.hits.summary;
        let offset_before = if let Mode::Search(s) = &app.mode { s.offset } else { 0 };
        app.on_mouse(MouseEvent { kind: MouseEventKind::ScrollDown, column: sum.x + 1, row: sum.y + 1, modifiers: KeyModifiers::NONE });
        let Mode::Search(s) = &app.mode else { panic!() };
        assert!(s.all_exts);
        assert_eq!(s.offset, offset_before, "the list didn't scroll");
        let Mode::Search(s) = &app.mode else { panic!() };
        assert!(s.ext_offset > 0, "the extensions scrolled");
    }

    #[test]
    fn capitals_in_search_are_commands() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('/'));
        type_text(&mut app, "beta");
        wait_search(&mut app);
        app.on_key(ch('D'));
        settle(&mut app);
        assert!(matches!(app.mode, Mode::Normal));
        assert!(!r.join("beta.rs").exists(), "D trashed the hit");
        app.on_key(ch('/'));
        app.on_key(ch('Q'));
        assert!(app.quit);
    }

    #[test]
    fn rename_from_the_search_comes_back_to_it() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('/'));
        type_text(&mut app, "main");
        wait_search(&mut app);
        app.on_key(ch('R'));
        assert!(matches!(app.mode, Mode::Input { kind: InputKind::Rename, .. }));
        assert!(app.search().is_some(), "the search waits");
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        type_text(&mut app, "mainx");
        app.on_key(key(KeyCode::Enter));
        let Mode::Search(s) = &app.mode else { panic!("back in the search") };
        assert_eq!(s.focused(), Some(r.join("src/mainx.rs")), "shows the new name");
        settle(&mut app);
        assert!(r.join("src/mainx.rs").exists());
    }

    #[test]
    fn select_in_the_search_and_rename_them() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('/'));
        type_text(&mut app, "rs");
        wait_search(&mut app);
        // Shift+A selects every hit (two .rs files in different folders), the search
        // stays; Shift+R opens the dialog
        app.on_key(ch('A'));
        assert!(matches!(app.mode, Mode::Search(_)));
        assert_eq!(app.selection.len(), 2);
        app.on_key(ch('R'));
        assert!(matches!(app.mode, Mode::MultiRename(_)));
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        type_text(&mut app, "$&-x");
        app.on_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Search(_)), "back in the search");
        settle(&mut app);
        assert!(r.join("beta-x.rs").exists());
        assert!(r.join("src/main-x.rs").exists());
    }

    #[test]
    fn tab_in_the_search_looks_inside_files() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('/'));
        wait_search(&mut app);
        app.on_key(key(KeyCode::Tab));
        type_text(&mut app, "n main");
        let Mode::Search(s) = &app.mode else { panic!() };
        assert_eq!(s.grep.text(), "n main", "spaces are text here");
        // the scan runs in the background
        let t = Instant::now();
        loop {
            app.tick();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            if let Mode::Search(s) = &app.mode
                && s.grep_done
                && s.grepping()
                && !s.hits.is_empty()
            {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "content search timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        let Mode::Search(s) = &app.mode else { panic!() };
        // only src/main.rs contains "main" ("fn main() {}")
        assert_eq!(s.hits.len(), 1);
        assert_eq!(s.focused(), Some(r.join("src/main.rs")));
        assert_eq!(app.grep_line(&r.join("src/main.rs")), Some(1));
        // Backspace in the empty field: back to names
        for _ in 0..6 {
            app.on_key(key(KeyCode::Backspace));
        }
        app.on_key(key(KeyCode::Backspace));
        let Mode::Search(s) = &app.mode else { panic!() };
        assert!(!s.in_grep && !s.grepping());
    }

    #[test]
    fn a_slow_folder_is_read_in_the_background() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // no waiting: as if the drive were slow
        app.list_wait = Duration::ZERO;
        app.go_to(&r.join("src"));
        assert_eq!(app.cwd, r.join("src"));
        if app.loading.is_some() {
            assert!(app.view.is_empty(), "not the old folder's items under the new name");
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            assert!(text.contains("reading…"));
        }
        let t = Instant::now();
        while app.loading.is_some() && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert!(app.loading.is_none());
        assert_eq!(names(&app), vec!["main.rs".to_string()], "the listing arrived");
        // going on before it arrives: the late listing is dropped
        app.go_to(&r);
        app.go_to(&r.join("src"));
        app.go_to(&r);
        let t = Instant::now();
        while app.loading.is_some() && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert_eq!(app.cwd, r);
        assert!(names(&app).contains(&"alpha.txt".to_string()), "the folder shown is the one listed");
        // the cursor goes back to where we came from, as with a quick listing
        assert_eq!(app.focused().map(|e| e.name.as_str()), Some("src"));
    }

    #[test]
    fn empty_folders_are_marked_after_the_list_shows() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir(r.join("hollow")).unwrap();
        app.reload();
        let hollow = |app: &App| app.entries.iter().find(|e| e.name == "hollow").unwrap().empty;
        let t = Instant::now();
        while !hollow(&app) && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert!(hollow(&app), "marked by the worker");
        assert!(!app.entries.iter().find(|e| e.name == "src").unwrap().empty);
        // reading the folder again keeps the mark until the check confirms it
        app.reload();
        assert!(hollow(&app), "no flicker");
        // leaving an empty folder: it stays marked (it was listed, with nothing in it)
        app.go_to(&r.join("hollow"));
        app.go_to(&r);
        let t = Instant::now();
        while !hollow(&app) && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(20)) {
                app.on_msg(m);
            }
        }
        assert!(hollow(&app), "still empty after a visit");
    }

    #[test]
    fn folders_without_files_say_so() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir_all(r.join("shell/inner")).unwrap();
        app.reload();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        let t = Instant::now();
        loop {
            app.tick();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            if text.contains("shell/  (no files)") {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "no hint: {text}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn preview_comes_back_after_the_list_was_empty() {
        let (d, mut app) = fixture();
        let r = root(&d);
        type_text(&mut app, "alpha");
        app.ask_preview();
        let asked = app.preview_asked.clone();
        assert!(asked.is_some());
        // the list goes empty for a moment (a filter matching nothing), then back
        app.set_filter("zzz".into());
        app.cursor = usize::MAX;
        app.ask_preview();
        assert!(app.preview.is_none());
        app.set_filter("alpha".into());
        app.ask_preview();
        assert_eq!(app.preview_asked.as_ref().map(|k| k.0.clone()), Some(r.join("alpha.txt")), "asked again");
    }

    #[test]
    fn click_an_extension_in_a_folder_preview_searches_it() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("src/lib.rs"), "x").unwrap();
        std::fs::write(r.join("src/notes.txt"), "x").unwrap();
        type_text(&mut app, "src");
        app.on_key(key(KeyCode::Esc));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        let t = Instant::now();
        while app.hits.preview_facets.is_empty() {
            app.tick();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            assert!(t.elapsed() < Duration::from_secs(5), "no stats in the folder preview");
            std::thread::sleep(Duration::from_millis(10));
        }
        let (rect, _) = app.hits.preview_facets.iter().find(|(r, f)| *f == Facet::Ext("rs".into()) && r.width > 10).cloned().expect("an .rs row");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 2, row: rect.y, modifiers: KeyModifiers::NONE });
        assert_eq!(app.cwd, r.join("src"));
        let Mode::Search(s) = &app.mode else { panic!("searching") };
        assert_eq!(s.ext_filter.as_deref(), Some("rs"));
    }

    #[test]
    fn click_focuses_rename_fields() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.selection.insert(r.join("alpha.txt"));
        app.selection.insert(r.join("beta.rs"));
        app.on_key(ch('R'));
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let click = |app: &mut App, n: usize| {
            let (rect, _) = *app.hits.rename_fields.iter().find(|(_, k)| *k == n).expect("drawn");
            app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: rect.x + 3, row: rect.y + 1.min(rect.height - 1), modifiers: KeyModifiers::NONE });
        };
        click(&mut app, 0);
        click(&mut app, 11);
        let Mode::MultiRename(dlg) = &app.mode else { panic!() };
        assert_eq!(dlg.field, 0, "Match focused");
        assert!(dlg.regex, "regex switched on");
    }

    #[test]
    fn scrolling_a_pdf_turns_pages() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("doc.pdf"), "%PDF-1.4").unwrap();
        app.reload();
        type_text(&mut app, "doc");
        app.on_key(key(KeyCode::Esc));
        let path = r.join("doc.pdf");
        // as if the worker had answered: a PDF of 3 pages
        app.preview = Some(std::sync::Arc::new(crate::preview::Preview {
            path: path.clone(),
            png: None,
            modified: None,
            facts: Vec::new(),
            body: crate::preview::Body::None,
            stats: None,
            page: 0,
            pages: Some(3),
            line_map: None,
        }));
        app.on_key(key(KeyCode::Right));
        assert!(app.reading);
        app.on_key(key(KeyCode::PageDown));
        assert_eq!(app.preview_offset(&path), 1, "one page per step");
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.preview_offset(&path), 2, "stops at the last page");
        app.ask_preview();
        assert_eq!(app.preview_asked.as_ref().map(|k| k.3), Some(2), "asks for page 3");
    }

    #[test]
    fn drives_in_the_sidebar() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // a "drive" that is just a folder of the fixture; low on space
        app.drives = vec![crate::drives::Drive { root: r.join("src"), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1_000_000, total: 100_000_000, slot: None, read_only: false }];
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let text: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(text.contains("Drives"), "section shown");
        assert!(text.contains("1.0M free"), "free space shown");
        let row = app.hits.drives[0].0;
        let cell = term.backend().buffer()[(row.x + row.width - 2, row.y)].clone();
        assert_eq!(cell.fg, crate::theme::RED, "critical free space is red");
        // a click goes there
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: row.x + 3, row: row.y, modifiers: KeyModifiers::NONE });
        assert_eq!(app.cwd, r.join("src"));
    }

    #[test]
    fn drives_borrow_space_numbers() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir(d.path().join("stick")).unwrap();
        let stick = d.path().join("stick");
        // a space in slot 1; the drive takes the next free number
        app.on_key(ch('W'));
        let drive = |slot| crate::drives::Drive { root: stick.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, slot, read_only: false };
        app.on_msg(Msg::Drives(vec![drive(None)]));
        assert_eq!(app.drives[0].slot, Some(8), "from 9 down");
        // Shift+9 goes there
        app.on_key(ch('('));
        assert_eq!(app.cwd, stick);
        app.go_to(&r);
        // Ctrl+Shift+2 sends the focused file; same disk here, so it moves
        type_text(&mut app, "alpha");
        app.on_key(KeyEvent::new(KeyCode::Char('('), KeyModifiers::CONTROL | KeyModifiers::SHIFT));
        settle(&mut app);
        assert!(stick.join("alpha.txt").exists() && !r.join("alpha.txt").exists(), "moved");
        assert_eq!(app.spaces.used(), vec![0], "a drive never becomes a space");
        // the picker's c copies explicitly
        app.on_key(key(KeyCode::Esc));
        type_text(&mut app, "beta");
        app.on_key(key(KeyCode::Tab));
        app.on_key(ch('c'));
        app.on_key(ch('9'));
        settle(&mut app);
        assert!(stick.join("beta.rs").exists() && r.join("beta.rs").exists(), "copied");
        // unplugged and back: the same number
        app.on_msg(Msg::Drives(vec![]));
        app.on_msg(Msg::Drives(vec![drive(None)]));
        assert_eq!(app.drives[0].slot, Some(8));
    }

    #[test]
    fn eject_waits_for_running_copies() {
        let (d, mut app) = fixture();
        let stick = d.path().join("stick");
        std::fs::create_dir(&stick).unwrap();
        app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: stick.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, slot: None, read_only: false }]));
        app.on_key(ch('W')); // a space, so the cursor can be off the drive
        // a copy still running: ejecting only notes it (no unmount command runs here)
        app.pending = 1;
        // the cursor on a space: e waits for the number
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Down));
        app.on_key(ch('e'));
        app.on_key(ch('9'));
        assert_eq!(app.eject_after.as_deref(), Some(stick.as_path()));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("when the copying is done")));
        app.eject_after = None;
        // the cursor on the drive (it starts there): e alone
        app.on_key(key(KeyCode::Tab));
        app.on_key(ch('e'));
        assert_eq!(app.eject_after.as_deref(), Some(stick.as_path()));
        app.eject_after = None;
        // a number that is no drive
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Down));
        app.on_key(ch('e'));
        app.on_key(ch('5'));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("isn't a drive")));
        // ejected: gone from the list at once
        app.on_msg(Msg::Ejected("STICK".into(), stick.clone(), Ok(true)));
        assert!(app.drives.is_empty());
    }

    #[test]
    fn picker_cursor_reaches_drives() {
        let (d, mut app) = fixture();
        let stick = d.path().join("stick");
        std::fs::create_dir(&stick).unwrap();
        app.on_key(ch('W')); // one space
        app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: stick.clone(), label: "STICK".into(), fs: "vfat".into(), dev: String::new(), free: 1, total: 2, slot: None, read_only: false }]));
        app.on_key(key(KeyCode::Tab));
        // from the space we're in, the cursor starts on the next: the drive
        assert_eq!(app.picker_slots(), vec![0, 8]);
        assert!(matches!(app.mode, Mode::Spaces { cursor: 1, .. }));
        app.on_key(key(KeyCode::Down));
        assert!(matches!(app.mode, Mode::Spaces { cursor: 0, .. }), "wraps to the space");
        app.on_key(key(KeyCode::Up));
        // x doesn't remove a drive
        app.on_key(ch('x'));
        assert_eq!(app.drives.len(), 1);
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, stick);
    }

    #[test]
    fn trash_folders_are_not_trashed() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir_all(r.join(".Trash-1000/files")).unwrap();
        assert!(is_trash_folder(&r.join(".Trash-1000")) && is_trash_folder(&r.join(".Trash-1000/files")));
        assert!(!is_trash_folder(&r.join(".Trash-x")) && !is_trash_folder(&r.join("src")));
        app.selection.insert(r.join(".Trash-1000"));
        app.selection.insert(r.join("alpha.txt"));
        app.on_key(ch('D'));
        assert!(matches!(app.mode, Mode::Normal), "refused before asking");
        assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("trash folder")));
        assert!(r.join("alpha.txt").exists(), "nothing trashed");
    }

    #[test]
    fn quick_edit_saves_and_undoes() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("alpha.txt"), "one\ntwo\n").unwrap();
        app.reload();
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        // → reads, → again edits
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        assert!(matches!(app.mode, Mode::Edit(_)));
        app.on_key(key(KeyCode::End));
        type_text(&mut app, "!");
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "one!\ntwo\n");
        let Mode::Edit(ed) = &app.mode else { panic!("still editing") };
        assert!(!ed.dirty() && !ed.saving);
        // nothing changed since: Esc leaves at once, back to reading
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal) && app.reading);
        // U brings the old content back
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('U'));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "one\ntwo\n");
    }

    #[test]
    #[cfg(unix)]
    fn quick_edit_through_a_link_edits_the_file() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("real.txt"), "one\n").unwrap();
        std::os::unix::fs::symlink(r.join("real.txt"), r.join("zlink.txt")).unwrap();
        app.reload();
        type_text(&mut app, "zlink");
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        assert!(matches!(app.mode, Mode::Edit(_)));
        // the file changes on disk meanwhile: saving refuses
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(r.join("real.txt"), "changed elsewhere\n").unwrap();
        type_text(&mut app, "x");
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("real.txt")).unwrap(), "changed elsewhere\n", "not saved over");
        // opened again and saved: the file has it, the link is still a link
        app.mode = Mode::Normal;
        app.reading = false;
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        type_text(&mut app, "y");
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("real.txt")).unwrap(), "ychanged elsewhere\n");
        assert!(std::fs::symlink_metadata(r.join("zlink.txt")).unwrap().file_type().is_symlink());
    }

    #[test]
    fn history_back_forward_and_list() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let a = d.path().join("archive");
        std::fs::create_dir_all(a.join("2024")).unwrap();
        let alt = |c| KeyEvent::new(c, KeyModifiers::ALT);
        app.go_to(&a);
        app.go_to(&a.join("2024"));
        // Alt+←: back the way we came, Alt+→ forward again
        app.on_key(alt(KeyCode::Left));
        assert_eq!(app.cwd, a);
        app.on_key(alt(KeyCode::Left));
        assert_eq!(app.cwd, r);
        app.on_key(alt(KeyCode::Right));
        assert_eq!(app.cwd, a);
        // Alt+↓: where you are first, then the history, newest first
        app.on_key(alt(KeyCode::Down));
        assert_eq!(app.history_shown(), [a.clone(), r.clone(), a.join("2024")]);
        // ↓ shows that folder in the list right away (not a visit)
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.cwd, r);
        app.on_key(key(KeyCode::Down));
        assert_eq!(app.cwd, a.join("2024"));
        // typing filters, and the list follows
        type_text(&mut app, "roo");
        assert_eq!(app.history_shown(), std::slice::from_ref(&r));
        assert_eq!(app.cwd, r);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("History roo") && screen.contains("root/"));
        // the matched letters are underlined in orange
        let buf = term.backend().buffer();
        // in the history column (left of the file list)
        let col = app.hits.list.x.saturating_sub(1);
        let row = (2..30).find(|&y| (0..col).map(|x| buf[(x, y)].symbol().to_string()).collect::<String>().contains("root/")).unwrap();
        let line: String = (0..col).map(|x| buf[(x, row)].symbol().to_string()).collect();
        let x = line.find("root/").map(|b| line[..b].chars().count()).unwrap() as u16;
        assert_eq!(buf[(x, row)].fg, crate::theme::PEACH);
        assert_ne!(buf[(x + 3, row)].fg, crate::theme::PEACH, "t isn't part of the match");
        assert!(!screen.contains("Spaces"), "the sidebar steps aside");
        // Esc (twice: the filter, then the list): back where it was opened
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.cwd, a);
        // Enter stays where the list shows, and that is a visit
        app.on_key(alt(KeyCode::Down));
        app.on_key(key(KeyCode::Down));
        app.on_key(key(KeyCode::Enter));
        assert_eq!(app.cwd, r);
        assert_eq!(app.back.last(), Some(&a));
    }

    #[test]
    fn history_filter_finds_home_by_name() {
        // only the path's text: nothing is read
        let home = dirs::home_dir().unwrap();
        let name = home.file_name().unwrap().to_string_lossy().to_lowercase();
        assert!(history_match(&home, &name[..1]), "home shows as ~ but its name matches");
        assert!(history_match(&home.join("project"), "proj"));
    }

    #[test]
    fn passing_through_folders_quickly_is_not_history() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // → into src and ← out again at once: not visits
        app.go_right();
        assert_eq!(app.cwd, r.join("src"));
        app.go_up();
        assert!(app.back.is_empty(), "{:?}", app.back);
        // a jump always records where it came from
        app.go_to(d.path());
        assert_eq!(app.back, [r]);
    }

    #[test]
    fn right_in_the_picker_opens_the_space_as_the_panel() {
        let (d, mut app) = fixture();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.spaces.toggle_pin(&out);
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Left));
        assert!(app.panel.is_none(), "← doesn't");
        app.on_key(key(KeyCode::Tab));
        app.on_key(key(KeyCode::Right));
        assert_eq!(app.panel.as_ref().unwrap().dir, out);
        assert!(matches!(app.mode, Mode::Normal));
    }

    #[test]
    fn copies_show_up_in_the_target_panel_one_by_one() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.open_panel(&out);
        app.on_key(ch('A'));
        assert!(app.selection.len() >= 4);
        app.on_key(ch('C'));
        // the messages one at a time: something lands in the panel before it's all done
        let mut before_done = 0;
        let t = Instant::now();
        while app.pending > 0 && t.elapsed() < Duration::from_secs(5) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
                let done = matches!(m, Msg::Ops(ops::Event::Done { .. }));
                app.on_msg(m);
                if !done && app.pending > 0 {
                    before_done = before_done.max(app.panel.as_ref().unwrap().entries.len());
                }
            }
        }
        assert!(before_done > 0, "items arrived in the panel while copying");
        assert!(app.flash.keys().any(|p| p.starts_with(&out)), "they glow as they land");
        assert_eq!(app.panel.as_ref().unwrap().entries.len(), 4, "all there at the end");
        let _ = r;
    }

    #[cfg(unix)]
    #[test]
    fn a_rename_that_fails_says_so() {
        use std::os::unix::fs::PermissionsExt;
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o555)).unwrap();
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('R'));
        if let Mode::Input { input, .. } = &mut app.mode {
            input.set("renamed.txt");
        }
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        std::fs::set_permissions(&r, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(r.join("alpha.txt").exists());
        let msg = app.message.clone();
        assert!(matches!(&msg, Some((_, true, _))), "an error is shown: {msg:?}");
    }

    #[test]
    fn nothing_is_tried_on_a_read_only_drive() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: r.clone(), label: "OLD".into(), fs: "hfsplus".into(), dev: String::new(), free: 1, total: 2, slot: None, read_only: true }]));
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('D'));
        assert_eq!(app.pending, 0, "not sent");
        let (text, err, _) = app.message.clone().unwrap();
        assert!(err && text.contains("OLD is read-only"), "{text}");
        assert!(r.join("alpha.txt").exists());
        // copying from it elsewhere is fine
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.transfer_paths(vec![r.join("alpha.txt")], out.clone(), false);
        settle(&mut app);
        assert!(out.join("alpha.txt").exists());
    }

    #[test]
    fn alt_t_renames_by_date_and_shows_the_date_row() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('A'));
        let n = app.selection.len();
        app.on_key(ch('R'));
        assert!(matches!(app.mode, Mode::MultiRename(_)));
        app.on_key(KeyEvent::new(KeyCode::Char('t'), KeyModifiers::ALT));
        let t = Instant::now();
        while matches!(&app.mode, Mode::MultiRename(dl) if dl.reading_dates()) && t.elapsed() < Duration::from_secs(5) {
            app.tick();
        }
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Date  YYYY MM DD hh mm ss") && screen.contains("file date"), "the date row and the fallback are shown");
        // just the year: all the same, so numbered
        if let Mode::MultiRename(dl) = &mut app.mode {
            dl.date.set("YYYY");
        }
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        let year = chrono::Local::now().format("%Y").to_string();
        let names: Vec<String> = std::fs::read_dir(&r).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.iter().filter(|n| n.starts_with(&year)).count(), n, "{names:?}");
    }

    #[test]
    fn a_new_folder_does_not_wait_behind_a_copy() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // many files keep the copy busy for a while
        std::fs::create_dir_all(r.join("big")).unwrap();
        for j in 0..3000 {
            std::fs::write(r.join("big").join(format!("f{j}.bin")), "data").unwrap();
        }
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.transfer_paths(vec![r.join("big")], out.clone(), false);
        app.send(Request::Create { path: r.join("fresh"), dir: true });
        assert_eq!(app.pending, 2);
        let mut order = Vec::new();
        let t = Instant::now();
        while app.pending > 0 && t.elapsed() < Duration::from_secs(10) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
                if let Msg::Ops(ops::Event::Done { batch, .. }) | Msg::QuickOps(ops::Event::Done { batch, .. }) = &m {
                    order.push(batch.label.clone());
                }
                app.on_msg(m);
            }
        }
        assert!(order.first().is_some_and(|l| l.contains("fresh")), "the folder came first: {order:?}");
        assert!(r.join("fresh").is_dir() && out.join("big").join("f2999.bin").exists());
    }

    #[test]
    fn the_footer_shows_progress_and_how_to_stop_and_the_panel_closes_with_a_click() {
        assert_eq!(crate::ui::braille_bar(0.0, 4), "⣀⣀⣀⣀");
        assert_eq!(crate::ui::braille_bar(0.375, 4), "⣿⡇⣀⣀");
        assert_eq!(crate::ui::braille_bar(1.0, 4), "⣿⣿⣿⣿");
        let (d, mut app) = fixture();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.open_panel(&out);
        // as if a copy were running
        app.pending = 1;
        app.progress = Some(ops::Progress { label: "Copy 3 items".into(), done: 50, total: 100, current: "photos".into(), dest: None });
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Copy 3 items ⣿⣿⣿⣿⣿⣀⣀⣀⣀⣀ 50% · photos  ctrl-c stop"), "progress with a bar and the way to stop");
        let at = |r: ratatui::layout::Rect| MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE };
        let stop = app.hits.stop;
        app.on_mouse(at(stop));
        assert!(app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed), "a click on stop cancels");
        app.worker.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        // Esc leaves two panels; the copy goes on
        app.on_key(key(KeyCode::Esc));
        assert!(app.panel.is_none() && !app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed));
        app.pending = 0;
    }

    #[test]
    fn renames_and_moves_on_one_drive_pass_a_copy_unless_they_touch_it() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir_all(r.join("big")).unwrap();
        for j in 0..3000 {
            std::fs::write(r.join("big").join(format!("f{j}.bin")), "data").unwrap();
        }
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        app.transfer_paths(vec![r.join("big")], out.clone(), false);
        // free of the copy: these go ahead
        app.send(Request::Rename { pairs: vec![(r.join("alpha.txt"), r.join("first.txt"))] });
        app.send(Request::Move { sources: vec![r.join("beta.rs")], dest: r.join("src"), conflict: ops::Conflict::Skip });
        // the copy's own source, and the name it is about to make: these wait for it
        app.send(Request::Rename { pairs: vec![(r.join("Cargo.toml"), out.join("big"))] });
        app.send(Request::Move { sources: vec![r.join("big").join("f0.bin")], dest: r.clone(), conflict: ops::Conflict::Skip });
        let mut order = Vec::new();
        let t = Instant::now();
        while app.pending > 0 && t.elapsed() < Duration::from_secs(10) {
            if let Ok(m) = app.rx.recv_timeout(Duration::from_millis(50)) {
                if let Msg::Ops(ops::Event::Done { batch, error, .. }) | Msg::QuickOps(ops::Event::Done { batch, error, .. }) = &m {
                    order.push((batch.label.clone(), error.is_some()));
                }
                app.on_msg(m);
            }
        }
        let labels: Vec<&str> = order.iter().map(|(l, _)| l.as_str()).collect();
        assert_eq!(labels, ["Rename 1 item", "Move 1 item", "Copy 1 item", "Rename 1 item", "Move 1 item"], "{order:?}");
        assert!(r.join("first.txt").exists() && r.join("src").join("beta.rs").exists());
        // the waiting rename found the copy's folder there: refused, nothing overwritten
        assert!(order[3].1, "renaming onto the copied folder fails: {order:?}");
        assert!(out.join("big").join("f2999.bin").exists() && r.join("Cargo.toml").exists());
        assert!(r.join("f0.bin").exists(), "the file moved out after it was copied");
        assert!(app.lane_main.is_empty() && app.lane_quick.is_empty());
    }

    #[test]
    fn quitting_while_copying_asks_first() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        // as if a copy were running (nothing is sent: the answers are what's tested)
        app.pending = 1;
        app.progress = Some(ops::Progress { label: "Copy 462 items".into(), done: 39, total: 100, current: "Rock".into(), dest: None });
        app.on_key(ch('Q'));
        assert!(!app.quit && matches!(app.mode, Mode::QuitBusy), "a popup, no quitting yet");
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Quit while working?") && screen.contains("Copy 462 items") && screen.contains("wait until it's done"));
        // Esc: keep working
        app.on_key(key(KeyCode::Esc));
        assert!(!app.quit && matches!(app.mode, Mode::Normal) && !app.quit_when_idle);
        // w: wait; nothing is cancelled, and it quits when the work is done
        app.on_key(ch('Q'));
        app.on_key(ch('w'));
        assert!(!app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed));
        app.op_done(ops::Batch::new("Copy 462 items"), None, DoneKind::Do);
        assert!(app.quit, "quits once done");
        // s: stop, then quit
        app.quit = false;
        app.quit_when_idle = false;
        app.pending = 1;
        app.on_key(ch('Q'));
        app.on_key(ch('s'));
        assert!(app.worker.cancel.load(std::sync::atomic::Ordering::Relaxed) && !app.quit);
        app.on_key(ch('Q'));
        assert!(app.quit, "asked again while stopping: quits now");
        app.worker.cancel.store(false, std::sync::atomic::Ordering::Relaxed);
        let _ = r;
    }

    #[test]
    fn a_new_folder_leads_the_list_of_where_to_move() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.send(Request::Create { path: r.join("sorted"), dir: true });
        settle(&mut app);
        // visited since; picking where to move something leads with it all the same
        app.go_to(&r.join("src"));
        assert_eq!(app.history_items(true).first(), Some(&r.join("sorted")), "the folder just made comes first");
        // undone: gone from the list
        app.undo_last();
        settle(&mut app);
        assert!(!app.history_items(true).contains(&r.join("sorted")));
    }

    #[test]
    fn words_after_the_bar_hide_hits_and_a_click_brings_them_back() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::create_dir_all(r.join("build")).unwrap();
        std::fs::write(r.join("build").join("gen.rs"), "").unwrap();
        app.on_key(ch('/'));
        type_text(&mut app, "*.rs | build/");
        wait_search(&mut app);
        let Mode::Search(s) = &app.mode else { panic!() };
        let hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
        assert!(!hits.is_empty() && hits.iter().all(|h| h.ends_with(".rs") && !h.starts_with("build/")), "{hits:?}");
        assert_eq!(s.hidden, vec![("build/".to_string(), 1, false)]);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(!screen.contains("hidden (") && app.hits.hidden_chips.is_empty(), "no list of them until asked");
        let screen = open_hidden_list(&mut app);
        assert!(screen.contains("hidden (1)") && screen.contains("build/") && screen.contains("1 hits"), "the list under the hits");
        let chip = app.hits.hidden_chips[0].0;
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: chip.x + 1, row: chip.y, modifiers: KeyModifiers::NONE });
        let Mode::Search(s) = &app.mode else { panic!() };
        assert_eq!(s.input.text(), "*.rs", "the word and the bar are gone");
        assert!(s.hidden.is_empty() && s.hits.iter().any(|&i| s.paths[i].0 == "build/gen.rs"), "shown again");
    }

    #[test]
    fn a_new_order_lights_up_in_the_bottom_border() {
        let (_d, mut app) = fixture();
        app.on_key(ch('/'));
        wait_search(&mut app);
        assert!(app.lit(Lit::Sort).is_none());
        app.on_key(ch('S'));
        assert!(app.lit(Lit::Sort).is_some() && app.animating(), "lit, and drawn again while it fades");
        // in the list too (S and I), not only in the search
        let (_d, mut app) = fixture();
        app.on_key(ch('S'));
        assert!(app.lit(Lit::Sort).is_some() && app.animating());
        app.lit.clear();
        app.on_key(ch('I'));
        assert!(app.lit(Lit::Sort).is_some());
        // hidden files: the same light, on "hidden shown" and the count
        app.on_key(ch('H'));
        assert!(app.lit(Lit::Hidden).is_some());
        assert_eq!(crate::ui::lit_color(&app, Lit::Hidden, crate::theme::OVERLAY0), crate::theme::PEACH, "just changed: orange");
        app.lit.clear();
        assert_eq!(crate::ui::lit_color(&app, Lit::Hidden, crate::theme::OVERLAY0), crate::theme::OVERLAY0);
    }

    /// Click "n hidden" in the search's bottom border; the screen after.
    fn open_hidden_list(app: &mut App) -> String {
        let draw = |app: &mut App| {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            term.backend().buffer().clone()
        };
        let b = draw(app);
        let r = app.hits.hidden_count.expect("a count to click");
        let under: String = (r.x..r.x + r.width).map(|x| b[(x, r.y)].symbol().to_string()).collect();
        assert!(under.contains("hidden") || under.contains("skipped"), "the click lands on the count: {under:?}");
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: r.x + 1, row: r.y, modifiers: KeyModifiers::NONE });
        draw(app).content().iter().map(|c| c.symbol()).collect()
    }

    #[test]
    fn skipped_folders_are_never_read_and_the_search_says_so() {
        let (d, mut app) = fixture();
        let r = root(&d);
        for f in ["node_modules/lib/a.js", "target/debug/b.js", "src/c.js"] {
            std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
            std::fs::write(r.join(f), "").unwrap();
        }
        let hits = |app: &mut App| {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
            let Mode::Search(s) = &app.mode else { panic!() };
            let mut hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
            hits.sort();
            (hits, screen)
        };
        // the default: node_modules
        app.on_key(ch('/'));
        type_text(&mut app, "*.js");
        wait_search(&mut app);
        let (found, screen) = hits(&mut app);
        assert_eq!(found, ["src/c.js", "target/debug/b.js"]);
        assert!(screen.contains("skipped ▴"), "said, not silent");
        assert!(open_hidden_list(&mut app).contains("skipped node_modules (not read)"));
        app.on_key(key(KeyCode::Esc));
        app.go_to(&r);
        // a list of one's own replaces it
        app.cfg.search_skip = vec!["target/".into()];
        app.on_key(ch('/'));
        type_text(&mut app, "*.js");
        wait_search(&mut app);
        let (found, screen) = hits(&mut app);
        assert_eq!(found, ["node_modules/lib/a.js", "src/c.js"]);
        assert!(screen.contains("skipped target (not read)") && !screen.contains("node_modules (not read)"), "the list stays open");
    }

    #[test]
    fn folders_hidden_in_the_config_are_counted_and_can_be_shown() {
        let (d, mut app) = fixture();
        let r = root(&d);
        for f in ["junk/a.log", "junk/b.log", "deep/notes/c.log", "keep.log"] {
            std::fs::create_dir_all(r.join(f).parent().unwrap()).unwrap();
            std::fs::write(r.join(f), "").unwrap();
        }
        // a name everywhere, and a place on disk
        app.cfg.search_hide = vec!["junk/".into(), format!("{}/deep/", r.display())];
        app.on_key(ch('/'));
        type_text(&mut app, "*.log");
        wait_search(&mut app);
        let Mode::Search(s) = &app.mode else { panic!() };
        let hits: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.clone()).collect();
        assert_eq!(hits, ["keep.log"]);
        assert_eq!(s.hidden, vec![("junk/".to_string(), 2, true), (format!("{}/deep/", r.display()), 1, true)]);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("· 3 hidden ▴"), "the total at the bottom");
        let shown = open_hidden_list(&mut app);
        assert!(shown.contains("junk/"));
        // a click shows them for this search; the query and the config stay
        let chip = app.hits.hidden_chips[0].0;
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: chip.x + 1, row: chip.y, modifiers: KeyModifiers::NONE });
        let Mode::Search(s) = &app.mode else { panic!() };
        assert_eq!(s.input.text(), "*.log");
        assert_eq!(s.hits.len(), 3, "junk shown again");
        assert_eq!(app.cfg.search_hide.len(), 2);
        // searching inside a hidden place: on purpose, nothing hidden
        app.on_key(key(KeyCode::Esc));
        app.go_to(&r.join("deep"));
        app.on_key(ch('/'));
        type_text(&mut app, "*.log");
        wait_search(&mut app);
        let Mode::Search(s) = &app.mode else { panic!() };
        assert_eq!(s.hits.len(), 1);
    }

    #[test]
    fn deep_hits_fold_in_the_middle_and_the_preview_names_the_folder() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let deep = "project/build/output/linux-x64/release/package/share/doc/licenses";
        std::fs::create_dir_all(r.join(deep)).unwrap();
        std::fs::write(r.join(deep).join("EULA.pdf"), "").unwrap();
        app.on_key(ch('/'));
        type_text(&mut app, "*.pdf");
        wait_search(&mut app);
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("project/build/") && screen.contains("…/") && screen.contains("licenses/EULA.pdf"), "start, …, end");
        assert!(screen.contains("Folder"), "the whole folder in the preview");
    }

    #[test]
    fn ctrl_x_swaps_the_sides_of_two_panels() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // one list: says how to get two
        app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert!(app.panel.is_none() && app.message.as_ref().is_some_and(|m| m.0.contains("ctrl-←")));
        app.open_panel(&r.join("src"));
        app.slide = None;
        assert!(app.active_left);
        let (cwd, focus) = (app.cwd.clone(), app.focused().map(|e| e.name.clone()));
        app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        // the same list, still active, now on the right; the other one on the left
        assert!(!app.active_left);
        assert_eq!((app.cwd.clone(), app.focused().map(|e| e.name.clone())), (cwd, focus));
        assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
        app.on_key(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert!(app.active_left);
    }

    #[test]
    fn two_panels_tab_switches_and_each_keeps_its_own_state() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        for f in ["one.txt", "two.txt", "three.txt"] {
            std::fs::write(out.join(f), "o").unwrap();
        }
        app.open_panel(&out);
        let draw = |app: &mut App| {
            // the layout in place (not sliding)
            app.slide = None;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
        };
        draw(&mut app);
        let (list, panel) = (app.hits.list, app.hits.panel);
        assert!(list.x < panel.x && list.width > panel.width, "the active list on the left, wide");
        // the list here has a filter and a cursor on beta
        type_text(&mut app, "beta");
        assert_eq!(app.focused().unwrap().name, "beta.rs");
        // Tab: the other list is active, wide, on the right; m goes to the first one
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.cwd, out);
        assert!(app.filter.is_empty(), "the other list's own filter (none)");
        draw(&mut app);
        assert!(app.hits.list.x > app.hits.panel.x && app.hits.list.width > app.hits.panel.width, "the wide one moved");
        assert_eq!(app.target_dir(), r);
        assert_eq!(app.panel.as_ref().unwrap().filter, "beta", "kept for when it's active again");
        app.move_cursor(1);
        let here = app.focused().unwrap().name.clone();
        app.on_key(ch('M'));
        settle(&mut app);
        assert!(r.join(&here).is_file(), "moved to the other list's folder");
        // Tab back: folder, filter and cursor as they were; no visit in the history
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.cwd, r);
        assert_eq!(app.filter, "beta");
        assert_eq!(app.focused().unwrap().name, "beta.rs");
        assert!(!app.back.contains(&out), "each list keeps its own history");
        // Shift+Tab: the spaces (none here: it says so); Esc: the filter, then the panels
        app.on_key(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("No spaces yet")));
        app.on_key(key(KeyCode::Esc));
        assert!(app.filter.is_empty() && app.panel.is_some());
        app.on_key(key(KeyCode::Esc));
        assert!(app.panel.is_none());
    }

    #[test]
    fn the_divider_slides_into_place() {
        let (d, mut app) = fixture();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let cols = |app: &mut App| {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            (app.hits.list, app.hits.panel)
        };
        let one = cols(&mut app).0;
        let done = || Instant::now() - Duration::from_secs(1);
        // opening: at first as with one panel, the other list hardly there
        app.open_panel(&out);
        assert!(matches!(app.slide, Some((_, Slide::Open))) && app.animating());
        let (list, panel) = cols(&mut app);
        assert!(list.x <= one.x + 1 && panel.width <= 2, "starts from one panel: {list:?} {panel:?}");
        app.slide = Some((done(), Slide::Open));
        let (list, panel) = cols(&mut app);
        assert!(list.width > panel.width && panel.width > 20, "in place");
        let (wide, narrow) = (list.width, panel.width);
        // Tab: the divider starts where it was (the wide column on the left) and moves
        app.on_key(key(KeyCode::Tab));
        assert!(matches!(app.slide, Some((_, Slide::Across))));
        let (list, panel) = cols(&mut app);
        assert!(panel.x < list.x && panel.width > list.width, "still where it was: {list:?} {panel:?}");
        app.slide = Some((done(), Slide::Across));
        let (list, panel) = cols(&mut app);
        assert!(panel.x < list.x && list.width.abs_diff(wide) <= 1 && panel.width.abs_diff(narrow) <= 1, "moved across");
        assert!(!app.animating());
    }

    #[test]
    fn sizes_and_dates_fade_across_when_panels_switch() {
        let (d, mut app) = fixture();
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("one.txt"), "o").unwrap();
        app.open_panel(&out);
        app.slide = None;
        app.on_key(key(KeyCode::Tab));
        // the dates ("now") in each column, and how bright the wide one's are
        let look = |app: &mut App| {
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 20)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            let b = term.backend().buffer().clone();
            let text = |r: Rect| (r.y..r.y + r.height).map(|y| (r.x..r.x + r.width).map(|x| b[(x, y)].symbol().to_string()).collect::<String>()).collect::<String>();
            let (list, panel) = (app.hits.list, app.hits.panel);
            let at = (list.y..list.y + list.height).flat_map(|y| (list.x..list.x + list.width).map(move |x| (x, y))).find(|&(x, y)| b[(x, y)].symbol() == "n" && b[(x + 1, y)].symbol() == "o" && b[(x + 2, y)].symbol() == "w");
            let bright = at.map(|p| b[p].fg);
            (text(panel).contains("now"), bright)
        };
        // the start: the narrow one still has its dates, the wide one's are faded out
        let (narrow_dates, start) = look(&mut app);
        assert!(narrow_dates, "the dates leaving with the narrowing list");
        app.slide = Some((Instant::now() - Duration::from_secs(1), Slide::Across));
        let (narrow_dates, end) = look(&mut app);
        assert!(!narrow_dates, "gone once in place");
        let lum = |c: Option<ratatui::style::Color>| match c {
            Some(ratatui::style::Color::Rgb(r, g, b)) => r as u32 + g as u32 + b as u32,
            _ => 0,
        };
        assert!(lum(start) < lum(end), "the wide one's dates come in: {start:?} → {end:?}");
    }

    #[test]
    fn the_space_line_joins_the_list_beside_the_sidebar() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        // both folders are spaces
        app.on_key(ch('W'));
        app.go_to(&out);
        app.on_key(ch('W'));
        app.go_to(&r);
        let joined = |app: &mut App| {
            // the layout in place (a slide's timing depends on the machine's load)
            app.slide = None;
            let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(160, 30)).unwrap();
            term.draw(|f| crate::ui::draw(f, app)).unwrap();
            let b = term.backend().buffer().clone();
            // the column beside the sidebar: its frame's left edge
            let x = if app.active_left { app.hits.list.x - 1 } else { app.hits.panel.x };
            (0..30).any(|y| b[(x, y)].symbol() == "┤")
        };
        // the active list on the left: joined to its space
        app.open_panel(&out);
        assert!(app.active_left && joined(&mut app), "active list beside the sidebar");
        // Ctrl+← on a file: the other list on the left, joined to its space; still active here
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL));
        assert!(!app.active_left && app.cwd == r);
        assert!(joined(&mut app), "the other list beside the sidebar");
    }

    #[test]
    fn target_panel_takes_moves_and_swaps() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        std::fs::write(out.join("old.txt"), "o").unwrap();
        let ctrl = |c| KeyEvent::new(c, KeyModifiers::CONTROL);
        // Ctrl+← on a folder without a panel: opens it there (nothing moves)
        assert!(app.focused().unwrap().is_dir);
        app.on_key(ctrl(KeyCode::Left));
        assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
        assert!(r.join("src").exists());
        app.close_panel();
        // on a file without a panel: two panels, where they were last
        type_text(&mut app, "cargo");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ctrl(KeyCode::Left));
        assert_eq!(app.panel.as_ref().map(|p| p.dir.clone()), Some(r.join("src")));
        app.close_panel();
        app.open_panel(&out);
        assert_eq!(app.cwd, r);
        app.slide = None;
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("out") && screen.contains("old.txt"), "the panel shows the folder");
        assert!(screen.contains("move → out"), "the footer says where M goes");
        assert!(app.hits.panel.width > 0);
        // M moves the focused file into the panel's folder
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('M'));
        settle(&mut app);
        assert!(out.join("alpha.txt").exists() && !r.join("alpha.txt").exists());
        let p = app.panel.as_ref().unwrap();
        assert!(p.entries.iter().any(|e| e.name == "alpha.txt"), "the panel shows it");
        assert!(app.flash.contains_key(&out.join("alpha.txt")), "and it glows");
        // Tab switches: the list shows the other folder, the other list the old one
        app.selection.insert(r.join("beta.rs"));
        app.on_key(key(KeyCode::Tab));
        assert_eq!(app.cwd, out);
        assert_eq!(app.panel.as_ref().unwrap().dir, r);
        assert_eq!(app.selection.len(), 1, "the selection stays");
        // a click on the panel swaps back
        let h = app.hits.panel;
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let h = if h.width > 0 { app.hits.panel } else { h };
        app.on_mouse(MouseEvent { kind: MouseEventKind::Down(MouseButton::Left), column: h.x + 1, row: h.y + 1, modifiers: KeyModifiers::NONE });
        assert_eq!(app.cwd, r);
        // Esc: first the selection, then the panel
        app.on_key(key(KeyCode::Esc));
        assert!(app.selection.is_empty() && app.panel.is_some());
        app.on_key(key(KeyCode::Esc));
        assert!(app.panel.is_none());
        // without the panel, M is "here" again
        assert_eq!(app.target_dir(), r);
        // with it on the right, Ctrl+→ on a file moves nothing (it says what does); M does
        app.open_panel(&out);
        assert!(app.active_left);
        type_text(&mut app, "beta");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ctrl(KeyCode::Right));
        settle(&mut app);
        assert!(r.join("beta.rs").exists() && app.message.as_ref().is_some_and(|m| m.0.contains("moves it")));
        app.on_key(KeyEvent::new(KeyCode::Char('M'), KeyModifiers::SHIFT));
        settle(&mut app);
        assert!(out.join("beta.rs").exists() && !r.join("beta.rs").exists());
        // Ctrl+← on a file: the other list goes to the left, nothing moves, the active
        // list stays active
        type_text(&mut app, "cargo");
        app.on_key(key(KeyCode::Esc));
        app.on_key(ctrl(KeyCode::Left));
        settle(&mut app);
        assert!(r.join("Cargo.toml").exists() && !app.active_left && app.cwd == r);
        assert!(app.spaces.slot_of(&out).is_none(), "moving into the panel makes no space");
        // on a folder with the panel open: the folder goes there instead (nothing moves)
        app.on_key(key(KeyCode::Home));
        assert!(app.focused().unwrap().is_dir);
        app.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL));
        assert_eq!(app.panel.as_ref().unwrap().dir, r.join("src"));
        assert!(r.join("src").is_dir());
    }

    #[test]
    fn trashing_the_last_item_keeps_the_cursor_at_the_end() {
        let (_d, mut app) = fixture();
        // src/, alpha.txt, beta.rs, Cargo.toml: on the last one
        app.on_key(key(KeyCode::End));
        let n = app.view.len();
        app.on_key(ch('D'));
        settle(&mut app);
        assert_eq!(app.view.len(), n - 1);
        assert_eq!(app.cursor, n - 2, "the one before takes its place, not the first");
        // in the middle: the next one takes its place
        app.on_key(key(KeyCode::Home));
        app.on_key(key(KeyCode::Down));
        let next = app.entries[app.view[2]].name.clone();
        app.on_key(ch('D'));
        settle(&mut app);
        assert_eq!(app.focused().unwrap().name, next);
    }

    #[test]
    fn shift_h_in_the_search_lists_hidden_files_too() {
        let (_d, mut app) = fixture();
        app.on_key(ch('/'));
        wait_search(&mut app);
        type_text(&mut app, "hid");
        app.on_key(ch('H'));
        assert!(app.show_hidden && matches!(app.mode, Mode::Search(_)), "still searching");
        wait_search(&mut app);
        let Mode::Search(s) = &mut app.mode else { panic!() };
        s.refresh();
        assert_eq!(s.input.text(), "hid", "the query stays");
        assert!(s.hits.iter().any(|&i| s.paths[i].0 == ".hidden"));
    }

    #[test]
    fn shift_s_sorts_search_hits() {
        let (_d, mut app) = fixture();
        app.on_key(ch('/'));
        wait_search(&mut app);
        app.on_key(ch('S'));
        let Mode::Search(s) = &app.mode else { panic!("still searching") };
        assert_eq!(s.sort_label(), "name");
        let names: Vec<String> = s.hits.iter().map(|&i| s.paths[i].0.rsplit('/').next().unwrap().to_lowercase()).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        for _ in 0..4 {
            app.on_key(ch('S'));
        }
        let Mode::Search(s) = &app.mode else { panic!("still searching") };
        assert_eq!(s.sort_label(), "best match", "round again");
    }

    #[test]
    fn a_new_folder_becomes_a_space_and_pulses() {
        let (_d, mut app) = fixture();
        app.on_key(ch('N'));
        type_text(&mut app, "fresh");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        let (slot, _) = app.space_born.expect("a new space");
        assert_eq!(app.spaces.get(slot).unwrap().name(), "fresh");
        assert!(app.animating());
    }

    #[test]
    fn quick_edit_find_bar_is_drawn() {
        let (d, mut app) = fixture();
        let r = root(&d);
        std::fs::write(r.join("alpha.txt"), "one\ntwo one\n").unwrap();
        app.reload();
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        app.on_key(KeyEvent::new(KeyCode::Char('f'), KeyModifiers::CONTROL));
        type_text(&mut app, "one");
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 30)).unwrap();
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let screen: String = term.backend().buffer().content().iter().map(|c| c.symbol()).collect();
        assert!(screen.contains("Find one  1/2"), "the bar shows the text and the count");
        // Esc closes the bar, still editing (the place stays selected)
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Edit(_)));
    }

    #[test]
    fn quick_edit_leaving_with_changes() {
        let (d, mut app) = fixture();
        let r = root(&d);
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        type_text(&mut app, "y");
        // Esc asks; y saves and leaves
        app.on_key(key(KeyCode::Esc));
        app.on_key(ch('y'));
        settle(&mut app);
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "yx");
        // a binary file isn't opened
        std::fs::write(r.join("beta.rs"), [0u8, 1, 2]).unwrap();
        app.reload();
        type_text(&mut app, "beta");
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        assert!(matches!(app.mode, Mode::Normal));
        assert!(app.message.as_ref().is_some_and(|m| m.0.contains("not a text file")));
    }

    #[test]
    fn quick_edit_save_refused_when_changed_on_disk() {
        let (d, mut app) = fixture();
        let r = root(&d);
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        app.on_key(key(KeyCode::Right));
        app.on_key(key(KeyCode::Right));
        type_text(&mut app, "mine ");
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(r.join("alpha.txt"), "theirs").unwrap();
        app.on_key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        settle(&mut app);
        assert_eq!(std::fs::read_to_string(r.join("alpha.txt")).unwrap(), "theirs", "not overwritten");
        let Mode::Edit(ed) = &app.mode else { panic!("still editing") };
        assert!(ed.dirty() && !ed.saving, "the edit is kept");
        assert!(app.message.as_ref().is_some_and(|m| m.1 && m.0.contains("changed on disk")));
    }

    #[test]
    fn editing_a_content_search_hit_starts_at_the_match() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let text: String = (1..=30).map(|i| if i == 20 { "the needle is here\n".to_string() } else { format!("line {i}\n") }).collect();
        std::fs::write(r.join("notes.txt"), text).unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
        app.on_key(ch('/'));
        wait_search(&mut app);
        type_text(&mut app, "notes");
        app.on_key(key(KeyCode::Tab));
        type_text(&mut app, "NEEDLE");
        let t = Instant::now();
        while !matches!(&app.mode, Mode::Search(s) if s.grep_done && s.grepping() && s.hits.len() == 1 && !s.grep_hits.is_empty()) {
            app.tick();
            if let Mode::Search(s) = &mut app.mode {
                s.refresh();
            }
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            if t.elapsed() > Duration::from_secs(5) {
                let Mode::Search(s) = &app.mode else { panic!("left the search") };
                panic!("timed out: hits {:?} done {} grep {:?} query {:?}", s.hits.iter().map(|&i| s.paths[i].0.clone()).collect::<Vec<_>>(), s.grep_done, s.grep.text(), s.input.text());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        // → reads (at the match), → edits
        app.on_key(key(KeyCode::Right));
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        app.on_key(key(KeyCode::Right));
        let Mode::Edit(ed) = &app.mode else { panic!("editing") };
        assert_eq!((ed.row, ed.col), (19, 4), "on the word");
        assert_eq!(ed.top, 16, "the view the preview had (4 lines above the match)");
        assert_eq!(ed.find.as_deref(), Some("NEEDLE"));
        // the word is marked in the editor
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        let buf = term.backend().buffer();
        let marked = buf.content().iter().filter(|c| c.bg == crate::theme::blend(crate::theme::PEACH, crate::theme::BASE, 0.35)).count();
        assert_eq!(marked, 6);
        // Esc: back to reading in the search
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Search(_)) && app.reading);
    }

    #[test]
    fn done_messages_say_how_to_undo() {
        let (_d, mut app) = fixture();
        type_text(&mut app, "alpha");
        app.on_key(ch('D'));
        settle(&mut app);
        assert!(app.message.as_ref().is_some_and(|m| m.0.ends_with("· U to undo")), "{:?}", app.message);
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(app.message.as_ref().is_some_and(|m| m.0.starts_with("Undone") && m.0.ends_with("· Y to redo")), "{:?}", app.message);
    }

    #[test]
    fn markdown_preview_maps_back_to_the_source() {
        let (d, mut app) = fixture();
        let r = root(&d);
        let mut text = String::from("# Title\n\n");
        for i in 0..20 {
            text.push_str(&format!("Paragraph {i} starts\nand goes on\n\n"));
        }
        text.push_str("Last one with\nthe NEEDLE here\n");
        std::fs::write(r.join("doc.md"), text).unwrap();
        let mut term = ratatui::Terminal::new(ratatui::backend::TestBackend::new(140, 40)).unwrap();
        app.on_key(ch('/'));
        wait_search(&mut app);
        type_text(&mut app, "doc");
        app.on_key(key(KeyCode::Tab));
        type_text(&mut app, "needle");
        let t = Instant::now();
        while !matches!(&app.mode, Mode::Search(s) if s.grep_done && !s.grep_hits.is_empty()) {
            app.tick();
            if let Mode::Search(s) = &mut app.mode {
                s.refresh();
            }
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            assert!(t.elapsed() < Duration::from_secs(5), "content search timed out");
            std::thread::sleep(Duration::from_millis(10));
        }
        // the preview (rendered: paragraphs joined) arrives
        for _ in 0..200 {
            app.ask_preview();
            while let Ok(m) = app.rx.try_recv() {
                app.on_msg(m);
            }
            term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
            if app.preview.as_ref().is_some_and(|p| p.line_map.is_some()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let p = r.join("doc.md");
        let shown = app.preview.as_ref().unwrap().shown_line(63);
        assert!(shown < 63, "fewer lines shown than in the source");
        app.on_key(key(KeyCode::Right));
        term.draw(|f| crate::ui::draw(f, &mut app)).unwrap();
        app.on_key(key(KeyCode::Right));
        let Mode::Edit(ed) = &app.mode else { panic!("editing") };
        assert_eq!((ed.row, ed.col), (63, 4), "on the word, in the source");
        // back: the preview shows that part again
        app.on_key(key(KeyCode::Esc));
        assert!(app.preview_offset(&p) <= shown);
    }

    #[test]
    fn sending_to_another_disk_copies() {
        // two temporary folders on different file systems, when the machine has them
        let shm = std::path::Path::new("/dev/shm");
        let (d, mut app) = fixture();
        let r = root(&d);
        let Ok(other) = tempfile::tempdir_in(shm) else { return };
        if crate::drives::same_fs(&r, other.path()) {
            return;
        }
        let stick = other.path().to_path_buf();
        app.on_msg(Msg::Drives(vec![crate::drives::Drive { root: stick.clone(), label: "STICK".into(), fs: "tmpfs".into(), dev: String::new(), free: 1, total: 2, slot: None, read_only: false }]));
        type_text(&mut app, "alpha");
        app.on_key(KeyEvent::new(KeyCode::Char('('), KeyModifiers::CONTROL | KeyModifiers::SHIFT));
        settle(&mut app);
        assert!(stick.join("alpha.txt").exists() && r.join("alpha.txt").exists(), "copied, the original stays");
    }

    #[test]
    fn right_reads_in_the_search_too() {
        let (_d, mut app) = fixture();
        app.on_key(ch('/'));
        type_text(&mut app, "rs");
        wait_search(&mut app);
        let first = if let Mode::Search(s) = &app.mode { s.focused() } else { None };
        assert!(first.as_ref().is_some_and(|p| p.is_file()));
        app.on_key(key(KeyCode::Right));
        assert!(app.reading);
        let mut down = key(KeyCode::Down);
        down.modifiers = KeyModifiers::SHIFT;
        app.on_key(down);
        let Mode::Search(s) = &app.mode else { panic!("still searching") };
        assert_eq!(s.cursor, 1, "Shift+↓: the next hit");
        assert!(app.reading);
        app.on_key(key(KeyCode::Left));
        assert!(!app.reading);
        assert!(matches!(app.mode, Mode::Search(_)));
    }

    #[test]
    fn spaces_quick_move_and_tab() {
        let (d, mut app) = fixture();
        let r = root(&d);
        // W makes src a space; going deeper is remembered
        app.go_to(&r.join("src"));
        app.on_key(ch('W'));
        assert_eq!(app.spaces.slot_of(&r.join("src")), Some(0));
        std::fs::create_dir(r.join("src/deep")).unwrap();
        app.go_to(&r.join("src/deep"));
        app.go_to(&r);
        // select beta.rs, Alt+Shift+1 moves it into the space's folder
        type_text(&mut app, "beta");
        app.on_key(ch(' '));
        let mut k = ch('!');
        k.modifiers = KeyModifiers::ALT | KeyModifiers::SHIFT;
        app.on_key(k);
        settle(&mut app);
        assert!(r.join("src/beta.rs").exists());
        // Shift+1: back where we were in the space; again: its root
        app.on_key(ch('!'));
        assert_eq!(app.cwd, r.join("src/deep"));
        app.on_key(ch('!'));
        assert_eq!(app.cwd, r.join("src"));
        app.go_to(&r.join("src/deep"));
        // Tab, 1: the same through the picker
        app.go_to(&r);
        app.on_key(key(KeyCode::Tab));
        assert!(matches!(app.mode, Mode::Spaces { .. }));
        app.on_key(ch('1'));
        assert_eq!(app.cwd, r.join("src/deep"));
        assert!(matches!(app.mode, Mode::Normal));
    }

    #[test]
    fn spaces_reorder_and_remove_in_picker() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.spaces.touch(&r.join("src"));
        app.spaces.touch(&r);
        app.on_key(key(KeyCode::Tab));
        if let Mode::Spaces { cursor, .. } = &mut app.mode {
            *cursor = 0;
        }
        // Shift+Down: src moves from 1 to 2
        let mut down = key(KeyCode::Down);
        down.modifiers = KeyModifiers::SHIFT;
        app.on_key(down);
        assert_eq!(app.spaces.slot_of(&r.join("src")), Some(1));
        // K moves it back
        app.on_key(ch('K'));
        assert_eq!(app.spaces.slot_of(&r.join("src")), Some(0));
        // x removes, u brings back
        app.on_key(ch('x'));
        assert_eq!(app.spaces.slot_of(&r.join("src")), None);
        app.on_key(ch('u'));
        assert_eq!(app.spaces.slot_of(&r.join("src")), Some(0));
    }

    #[test]
    fn shift_digit_moves_the_focused_file_and_flies() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.spaces.touch(&r.join("src"));
        app.hits.list = Rect::new(20, 1, 40, 20);
        type_text(&mut app, "alpha");
        app.on_key(key(KeyCode::Esc));
        assert!(app.selection.is_empty());
        // Shift+1 goes to space 1, Ctrl+Shift+1 moves there
        let mut k = ch('!');
        k.modifiers = KeyModifiers::CONTROL | KeyModifiers::SHIFT;
        app.on_key(k);
        assert_eq!(app.flights.len(), 1);
        assert_eq!(app.flights[0].label, "alpha.txt");
        settle(&mut app);
        assert!(r.join("src/alpha.txt").exists(), "moved without a selection");
    }

    #[test]
    fn spaces_copy_from_picker() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.spaces.touch(&r.join("src"));
        type_text(&mut app, "alpha");
        app.on_key(ch(' '));
        app.on_key(key(KeyCode::Tab));
        app.on_key(ch('c'));
        app.on_key(ch('1'));
        settle(&mut app);
        assert!(r.join("src/alpha.txt").exists());
        assert!(r.join("alpha.txt").exists());
    }

    #[test]
    fn targets_become_spaces() {
        let (d, mut app) = fixture();
        app.on_key(ch('N'));
        type_text(&mut app, "out");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        assert_eq!(app.spaces.slot_of(&root(&d).join("out")), Some(0));
    }

    #[test]
    fn multi_rename_numbers() {
        let (d, mut app) = fixture();
        let r = root(&d);
        app.on_key(ch('A'));
        // only files: unselect src
        app.selection.remove(&r.join("src"));
        app.on_key(ch('R'));
        assert!(matches!(app.mode, Mode::MultiRename(_)));
        app.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        type_text(&mut app, "file-$n");
        app.on_key(key(KeyCode::Enter));
        settle(&mut app);
        // list order: alpha.txt, beta.rs, Cargo.toml
        assert!(r.join("file-1.txt").exists());
        assert!(r.join("file-2.rs").exists());
        assert!(r.join("file-3.toml").exists());
        assert_eq!(app.selection.len(), 3);
        assert!(app.selection.contains(&r.join("file-2.rs")));
        app.on_key(ch('U'));
        settle(&mut app);
        assert!(r.join("beta.rs").exists());
    }

    #[test]
    fn search_and_jump() {
        let (d, mut app) = fixture();
        app.on_key(ch('/'));
        assert!(matches!(app.mode, Mode::Search(_)));
        type_text(&mut app, "main");
        wait_search(&mut app);
        // Enter opens the file with its app; the search stays
        app.on_key(key(KeyCode::Enter));
        assert!(matches!(app.mode, Mode::Search(_)));
        assert!(app.message.as_ref().is_some_and(|(t, _, _)| t.starts_with("Opened")));
        app.on_key(ch(' '));
        assert!(app.selection.contains(&root(&d).join("src/main.rs")));
        // Esc closes it at the hit's folder
        if let Mode::Search(s) = &mut app.mode {
            s.cursor = 0;
        }
        app.on_key(key(KeyCode::Esc));
        assert!(matches!(app.mode, Mode::Normal));
        assert_eq!(app.cwd, root(&d).join("src"));
        assert_eq!(app.focused().unwrap().name, "main.rs");
    }
}
