//! File operations, the journal, and undo.
//!
//! Every operation becomes a [`Batch`] of [`Step`]s that record what was done. Undoing a
//! batch runs the inverse of each step in reverse order and returns the inverse batch,
//! which is what redo undoes again. Each step checks that the world still looks the way
//! the step left it (a copied file unchanged, a moved file still there, the old place
//! still free) and refuses otherwise. Deleting always goes to the trash.
//!
//! Every step is written to the journal *before* it runs, and again with its result.
use anyhow::{Context, Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// What a file looked like after a step: to see whether it changed since.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub mtime_ms: i64,
}

impl Stamp {
    pub fn of(p: &Path) -> Option<Stamp> {
        let m = std::fs::symlink_metadata(p).ok()?;
        if m.is_dir() {
            // folders: only that it is still a folder (contents may change, trash keeps them)
            return Some(Stamp { size: u64::MAX, mtime_ms: 0 });
        }
        let mtime_ms = m.modified().ok()?.duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
        Some(Stamp { size: m.len(), mtime_ms })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Step {
    /// Renamed or moved.
    Moved { from: PathBuf, to: PathBuf },
    /// Copied; `stamp` is the copy right after copying.
    Copied { from: PathBuf, to: PathBuf, stamp: Stamp },
    /// Put into the trash.
    Trashed { path: PathBuf },
    /// Taken back out of the trash.
    Restored { path: PathBuf },
    /// A new, empty folder or file.
    Created { path: PathBuf, dir: bool },
    /// An empty folder or file removed again (undo of Created).
    Removed { path: PathBuf, dir: bool },
    /// A copied file removed again because the original is still there, unchanged
    /// (undo of Copied). Redo copies it again.
    Uncopied { from: PathBuf, to: PathBuf },
    /// Deleted for good: cannot be undone.
    Deleted { path: PathBuf },
    /// A file's content replaced (a quick edit saved); the old content is in `backup`,
    /// `stamp` is the file right after writing.
    Rewrote { path: PathBuf, backup: PathBuf, stamp: Stamp },
    /// A folder packed into a zip (written, read back and checked); `stamp` is the zip
    /// right after. The folder goes to the trash in the next step.
    Packed { from: PathBuf, to: PathBuf, stamp: Stamp },
    /// Files and folders packed into a new zip (`:pack`; written, read back and checked);
    /// they stay where they are. `stamp` is the zip right after.
    Archived { from: Vec<PathBuf>, to: PathBuf, stamp: Stamp },
    /// Permissions changed (`chmod`): the bits before and after.
    Chmoded { path: PathBuf, from: u32, to: u32 },
}

impl Step {
    /// The path this step leaves behind (to focus or flash it), if any.
    pub fn result(&self) -> Option<&Path> {
        match self {
            Step::Moved { to, .. } | Step::Copied { to, .. } | Step::Packed { to, .. } | Step::Archived { to, .. } => Some(to),
            Step::Restored { path } | Step::Created { path, .. } | Step::Rewrote { path, .. } | Step::Chmoded { path, .. } => Some(path),
            _ => None,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Batch {
    pub label: String,
    pub steps: Vec<Step>,
    /// Unix seconds.
    pub time: i64,
    /// Something to say with the result (what an unpacking left out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Moved out of this collection (with M while it was shown): its rows leave with the
    /// files, and come back on undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<PathBuf>,
}

impl Batch {
    pub fn new(label: impl Into<String>) -> Batch {
        Batch { label: label.into(), steps: Vec::new(), time: now_secs(), note: None, collection: None }
    }
    pub fn undoable(&self) -> bool {
        !self.steps.is_empty() && !self.steps.iter().any(|s| matches!(s, Step::Deleted { .. }))
    }
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// One item of a sync: copied from one side to its place on the other, both as they
/// were when compared (`to_was` None: nothing there).
#[derive(Clone, Debug)]
pub struct SyncCopy {
    pub from: PathBuf,
    pub to: PathBuf,
    pub from_was: Stamp,
    pub to_was: Option<Stamp>,
}

/// One move of a sync: an item that moved, moved on one side to where the other side has
/// it (folders made as needed). `from_was`: as compared, when known.
#[derive(Clone, Debug, PartialEq)]
pub struct SyncMove {
    pub from: PathBuf,
    pub to: PathBuf,
    pub from_was: Option<Stamp>,
}

/// What to do when a target name exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conflict {
    Skip,
    /// The existing file goes to the trash first.
    Overwrite,
    /// "name (2).ext".
    KeepBoth,
    /// A copy goes on where an earlier one stopped: into the folder there, only what's
    /// missing; a file there of the same size and date stays, another goes to the trash
    /// and is copied again. (A move: as Skip.)
    Resume,
}

/// What a copy does with names the target's file system can't hold (FAT, exFAT: no
/// `: ? * " < > | \`, no control characters, no trailing dot or space).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Names {
    /// Nothing is copied; the names are reported ([`Event::Done`]'s `names`) to ask.
    #[default]
    Refuse,
    /// Those items are left out (a copy only: a move would trash them uncopied).
    Skip,
    /// Copied with each character it can't hold as `_` (a copy only: a move checks that
    /// the copy matches before the original goes, and undo would bring the new names back).
    Replace,
}

#[derive(Clone, Debug)]
pub enum Request {
    /// `under`: the items keep their folders from there on (`under/a/b/x.txt` goes to
    /// `dest/a/b/x.txt`, the folders made as needed); None: all straight into `dest`.
    Copy { sources: Vec<PathBuf>, dest: PathBuf, conflict: Conflict, names: Names, under: Option<PathBuf> },
    Move { sources: Vec<PathBuf>, dest: PathBuf, conflict: Conflict, names: Names, under: Option<PathBuf> },
    Trash { paths: Vec<PathBuf> },
    Delete { paths: Vec<PathBuf> },
    Rename { pairs: Vec<(PathBuf, PathBuf)> },
    Create { path: PathBuf, dir: bool },
    /// A new folder (an existing one: as it is), the items moved into it: one batch, one
    /// undo.
    Group { dir: PathBuf, sources: Vec<PathBuf> },
    /// A copy of one item under another name (beside it, or anywhere).
    Duplicate { source: PathBuf, target: PathBuf },
    /// Replace a file's content (a quick edit saved). `expect`: the file as it was when
    /// loaded; anything else on disk now and nothing is written.
    Write { path: PathBuf, content: Vec<u8>, expect: Stamp },
    /// Each folder into a zip beside it, checked; then, unless `keep`, the folder to the
    /// trash (`:zip_each`).
    Zip { folders: Vec<PathBuf>, keep: bool },
    /// Files and folders into one new zip `to`, checked; then, unless `keep`, they go to
    /// the trash (`:zip`).
    Pack { sources: Vec<PathBuf>, to: PathBuf, keep: bool },
    /// Unpack each archive beside it (one item at its top as it is, several into a
    /// folder named after it); then trash the archive unless `keep` (`:extract`; else
    /// `:unzip`).
    Unzip { archives: Vec<PathBuf>, keep: bool },
    /// Two folders synchronized: each item copied to its place on the other side, what's
    /// there first to the trash. Each as compared: anything changed since, and it stops.
    Sync { copies: Vec<SyncCopy>, moves: Vec<SyncMove> },
    /// Permissions changed as `chmod` takes them (`644`, `+x`, `g-w`), on each item, and
    /// with `recursive` on everything inside folders. Links are left alone.
    Chmod { paths: Vec<PathBuf>, spec: String, recursive: bool },
    Undo(Batch),
    Redo(Batch),
}

impl Request {
    /// The paths this request reads or changes, for telling whether two requests can
    /// run side by side: sources, and what they become (`dest/<name>`, not all of
    /// `dest`). `None`: anything (undo and redo).
    pub fn touches(&self) -> Option<Vec<PathBuf>> {
        let into = |sources: &[PathBuf], dest: &Path, under: Option<&Path>| {
            let mut v = sources.to_vec();
            v.extend(sources.iter().filter_map(|s| Some(folder_for(s, dest, under).join(s.file_name()?))));
            v
        };
        Some(match self {
            Request::Copy { sources, dest, under, .. } | Request::Move { sources, dest, under, .. } => into(sources, dest, under.as_deref()),
            Request::Trash { paths } | Request::Delete { paths } | Request::Chmod { paths, .. } => paths.clone(),
            Request::Rename { pairs } => pairs.iter().flat_map(|(a, b)| [a.clone(), b.clone()]).collect(),
            Request::Create { path, .. } | Request::Write { path, .. } => vec![path.clone()],
            Request::Group { dir, sources } => [dir.clone()].into_iter().chain(into(sources, dir, None)).collect(),
            Request::Duplicate { source, target } => vec![source.clone(), target.clone()],
            Request::Sync { copies, moves } => copies.iter().map(|c| (&c.from, &c.to)).chain(moves.iter().map(|m| (&m.from, &m.to))).flat_map(|(a, b)| [a.clone(), b.clone()]).collect(),
            Request::Pack { sources, to, .. } => sources.iter().cloned().chain([to.clone()]).collect(),
            Request::Zip { folders, .. } => folders.iter().flat_map(|f| [f.clone(), f.with_file_name(format!("{}.zip", f.file_name().unwrap_or_default().to_string_lossy()))]).collect(),
            Request::Unzip { archives, .. } => archives.iter().flat_map(|a| [a.clone(), a.with_file_name(crate::archive::unpacked_name(a))]).collect(),
            Request::Undo(_) | Request::Redo(_) => return None,
        })
    }

    /// Done in an instant whatever the size: making something, renaming, moving on the
    /// same file system (a rename too). A move to another drive is a copy: not quick.
    pub fn quick(&self) -> bool {
        match self {
            Request::Create { .. } | Request::Rename { .. } => true,
            Request::Chmod { recursive, .. } => !recursive,
            Request::Move { sources, dest, .. } => sources.iter().all(|s| same_device(s, dest)),
            // (the folder is new: beside them, on their drive if they're on the one shown)
            Request::Group { dir, sources } => dir.parent().is_some_and(|p| sources.iter().all(|s| same_device(s, p))),
            _ => false,
        }
    }

    pub fn label(&self) -> String {
        let n = |v: usize| if v == 1 { "1 item".to_string() } else { format!("{v} items") };
        match self {
            Request::Copy { sources, .. } => format!("Copy {}", n(sources.len())),
            Request::Duplicate { .. } => "Duplicate 1 item".to_string(),
            Request::Move { sources, .. } => format!("Move {}", n(sources.len())),
            Request::Trash { paths } => format!("Trash {}", n(paths.len())),
            Request::Delete { paths } => format!("Delete {}", n(paths.len())),
            Request::Rename { pairs } => format!("Rename {}", n(pairs.len())),
            Request::Create { path, dir } => {
                format!("New {} {}", if *dir { "folder" } else { "file" }, path.file_name().unwrap_or_default().to_string_lossy())
            }
            Request::Write { path, .. } => format!("Save {}", path.file_name().unwrap_or_default().to_string_lossy()),
            Request::Group { dir, sources } => format!("Group {} into {}", n(sources.len()), dir.file_name().unwrap_or_default().to_string_lossy()),
            Request::Pack { sources, to, .. } => format!("Zip {} into {}", if sources.len() == 1 { sources[0].file_name().unwrap_or_default().to_string_lossy().into_owned() } else { n(sources.len()) }, to.file_name().unwrap_or_default().to_string_lossy()),
            Request::Zip { folders, .. } if folders.len() == 1 => format!("Zip {}", folders[0].file_name().unwrap_or_default().to_string_lossy()),
            Request::Zip { folders, .. } => format!("Zip each of {}", n(folders.len())),
            Request::Unzip { archives, keep } => {
                let verb = if *keep { "Extract" } else { "Unzip" };
                match archives.as_slice() {
                    [one] => format!("{verb} {}", one.file_name().unwrap_or_default().to_string_lossy()),
                    many => format!("{verb} {}", n(many.len())),
                }
            }
            Request::Sync { copies, moves } => format!("Sync {}", n(copies.len() + moves.len())),
            Request::Chmod { paths, spec, recursive } => format!("chmod {}{spec}: {}", if *recursive { "-R " } else { "" }, n(paths.len())),
            Request::Undo(b) => format!("Undo: {}", b.label),
            Request::Redo(b) => format!("Redo: {}", b.label),
        }
    }
}

/// The trash, behind a trait so tests never touch the user's real trash.
pub trait TrashBin: Send + Sync {
    fn trash(&self, p: &Path) -> Result<()>;
    /// Take the most recently trashed item that came from `original` back out.
    fn restore(&self, original: &Path) -> Result<()>;
}

pub struct SystemTrash;

impl TrashBin for SystemTrash {
    fn trash(&self, p: &Path) -> Result<()> {
        trash::delete(p).map_err(|e| match &e {
            // the OS's words, not the debug form
            #[cfg(all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))]
            trash::Error::FileSystem { source, .. } => anyhow!("can't move it to the trash: {source}"),
            trash::Error::Os { description, .. } | trash::Error::Unknown { description } => {
                anyhow!("can't move it to the trash: {description}")
            }
            _ => anyhow!("trash: {e}"),
        })
    }

    #[cfg(any(windows, all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android"))))]
    fn restore(&self, original: &Path) -> Result<()> {
        let items = trash::os_limited::list().map_err(|e| anyhow!("trash: {e}"))?;
        let item = items
            .into_iter()
            .filter(|i| i.original_path() == original)
            .max_by_key(|i| i.time_deleted)
            .ok_or_else(|| anyhow!("{} is no longer in the trash", original.display()))?;
        trash::os_limited::restore_all([item]).map_err(|e| anyhow!("restore: {e}"))
    }

    #[cfg(not(any(windows, all(unix, not(target_os = "macos"), not(target_os = "ios"), not(target_os = "android")))))]
    fn restore(&self, original: &Path) -> Result<()> {
        bail!("restoring from the trash isn't supported here: put back {} in Finder", original.display())
    }
}

/// A trash in a plain folder (tests).
#[cfg_attr(not(test), allow(dead_code))]
pub struct FolderTrash {
    pub dir: PathBuf,
    items: std::sync::Mutex<Vec<(PathBuf, PathBuf)>>,
}

#[cfg_attr(not(test), allow(dead_code))]
impl FolderTrash {
    pub fn new(dir: PathBuf) -> FolderTrash {
        std::fs::create_dir_all(&dir).ok();
        FolderTrash { dir, items: Default::default() }
    }
}

impl TrashBin for FolderTrash {
    fn trash(&self, p: &Path) -> Result<()> {
        let mut items = self.items.lock().unwrap();
        let slot = self.dir.join(items.len().to_string());
        std::fs::rename(p, &slot)?;
        items.push((p.to_path_buf(), slot));
        Ok(())
    }
    fn restore(&self, original: &Path) -> Result<()> {
        let mut items = self.items.lock().unwrap();
        let i = items.iter().rposition(|(o, _)| o == original).ok_or_else(|| anyhow!("not in trash"))?;
        let (o, slot) = items.remove(i);
        std::fs::rename(slot, o)?;
        Ok(())
    }
}

/// Progress of a running operation.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub label: String,
    pub done: u64,
    pub total: u64,
    pub current: String,
    /// Inside `current` (a folder), the file being copied now, from there on (empty:
    /// none yet, or not a folder). A folder's items are copied by name, depth first, so
    /// what sorts before it is done (`Path`'s order) and what sorts after waits.
    pub within: PathBuf,
    /// Where the items go (copies and moves): they show up there one by one.
    pub dest: Option<PathBuf>,
}

/// The journal: one JSON line per event, appended.
pub struct Journal {
    path: Option<PathBuf>,
}

impl Journal {
    pub fn at(path: Option<PathBuf>) -> Journal {
        if let Some(d) = path.as_ref().and_then(|p| p.parent()) {
            let _ = std::fs::create_dir_all(d);
        }
        Journal { path }
    }

    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("journal.jsonl"))
    }

    /// A new file for saved content (old content kept for undo, new content staged),
    /// beside the journal.
    pub fn backup_path(&self, of: &Path, what: &str) -> PathBuf {
        let dir = self.path.as_ref().and_then(|p| p.parent()).map(|d| d.join("saved")).unwrap_or_else(|| std::env::temp_dir().join("lazyfile-saved"));
        let _ = std::fs::create_dir_all(&dir);
        let name = of.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        dir.join(format!("{nanos}-{what}-{name}"))
    }

    /// Remove saved contents older than `days` (undoing a save that old then fails).
    pub fn prune_saved(&self, days: u64) {
        let Some(dir) = self.path.as_ref().and_then(|p| p.parent()).map(|d| d.join("saved")) else { return };
        let Ok(rd) = std::fs::read_dir(&dir) else { return };
        let max = Duration::from_secs(days * 24 * 3600);
        for e in rd.flatten() {
            if e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > max) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }

    fn write(&self, event: &str, label: &str, detail: &serde_json::Value) {
        let Some(p) = &self.path else { return };
        let line = serde_json::json!({ "t": now_secs(), "event": event, "op": label, "detail": detail });
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
            let _ = writeln!(f, "{line}");
        }
    }
}

pub struct Ctx<'a> {
    pub trash: &'a dyn TrashBin,
    pub journal: &'a Journal,
    pub cancel: &'a AtomicBool,
    pub progress: &'a mut dyn FnMut(&Progress),
}

/// Run a request. Returns the batch of what was done, and the first error (the batch
/// then holds the steps done before it: they can still be undone).
pub fn run(req: Request, ctx: &mut Ctx) -> (Batch, Option<String>) {
    let label = req.label();
    let mut batch = Batch::new(label.clone());
    ctx.journal.write("start", &label, &serde_json::Value::Null);
    SKIPPED.with(|n| n.set(0));
    BAD_NAMES.with(|b| b.borrow_mut().clear());
    let names = match &req {
        Request::Copy { names, .. } | Request::Move { names, .. } => *names,
        _ => Names::Refuse,
    };
    NAMES.with(|n| n.set((names, 0)));
    let res = match req {
        Request::Copy { sources, dest, conflict, under, .. } => transfer(&sources, &dest, conflict, false, under.as_deref(), &mut batch, ctx),
        Request::Duplicate { source, target } => duplicate(&source, &target, &mut batch, ctx),
        Request::Move { sources, dest, conflict, under, .. } => transfer(&sources, &dest, conflict, true, under.as_deref(), &mut batch, ctx),
        // (an item inside another of them went with it)
        Request::Trash { paths } => outermost(&paths).try_for_each(|p| do_step(Planned::Trash(p.clone()), &mut batch, ctx)),
        Request::Delete { paths } => outermost(&paths).try_for_each(|p| do_step(Planned::Delete(p.clone()), &mut batch, ctx)),
        Request::Rename { pairs } => rename_all(&pairs, &mut batch, ctx),
        // a folder: the missing folders on the way made too, the outermost first (one batch:
        // undone together, the innermost first)
        Request::Create { path, dir: true } => {
            let mut missing: Vec<PathBuf> = path.ancestors().take_while(|p| !exists(p)).map(Path::to_path_buf).collect();
            missing.reverse();
            if missing.is_empty() {
                Err(anyhow!("{} exists", path.display()))
            } else {
                missing.into_iter().try_for_each(|p| do_step(Planned::Create(p, true), &mut batch, ctx))
            }
        }
        Request::Create { path, dir } => do_step(Planned::Create(path, dir), &mut batch, ctx),
        // the folder (and those missing on the way), then the moves into it
        Request::Group { dir, sources } => {
            let mut missing: Vec<PathBuf> = dir.ancestors().take_while(|p| !exists(p)).map(Path::to_path_buf).collect();
            missing.reverse();
            missing
                .into_iter()
                .try_for_each(|p| do_step(Planned::Create(p, true), &mut batch, ctx))
                .and_then(|()| transfer(&sources, &dir, Conflict::Skip, true, None, &mut batch, ctx))
        }
        Request::Write { path, content, expect } => {
            // the new content goes to a file first: the journal and the step name files only
            let staged = ctx.journal.backup_path(&path, "new");
            let res = match std::fs::write(&staged, &content) {
                Ok(()) => do_step(Planned::Rewrite { path, source: staged.clone(), expect }, &mut batch, ctx),
                Err(e) => Err(anyhow!("can't stage the new content: {e}")),
            };
            // written (or not): the staged copy isn't needed; undo keeps the old content
            let _ = std::fs::remove_file(&staged);
            res
        }
        Request::Zip { folders, keep } => zip_all(&folders, keep, &mut batch, ctx),
        Request::Pack { sources, to, keep } => pack_all(&sources, &to, keep, &mut batch, ctx),
        Request::Unzip { archives, keep } => unzip_all(&archives, keep, &mut batch, ctx),
        Request::Sync { copies, moves } => sync_all(&copies, &moves, &mut batch, ctx),
        Request::Chmod { paths, spec, recursive } => match crate::modes::parse(&spec) {
            Ok(spec) => paths.iter().try_for_each(|p| chmod_tree(p, &spec, recursive, &mut batch, ctx)),
            Err(e) => Err(anyhow!(e)),
        },
        Request::Undo(b) | Request::Redo(b) => {
            batch.label = b.label.clone();
            batch.collection = b.collection.clone();
            invert(&b, &mut batch, ctx)
        }
    };
    let skipped = SKIPPED.with(|n| n.get());
    if skipped > 0 {
        let s = if skipped == 1 { "" } else { "s" };
        batch.note = Some(format!("{skipped} link{s} or special file{s} inside not unpacked"));
    }
    let (rule, changed) = NAMES.with(|n| n.replace((Names::Refuse, 0)));
    if changed > 0 {
        let s = if changed == 1 { "" } else { "s" };
        batch.note = Some(match rule {
            Names::Skip => format!("{changed} item{s} the drive can't name left out"),
            _ => format!("{changed} name{s} the drive can't hold copied with _"),
        });
    }
    let err = res.err().map(|e| format!("{e:#}"));
    ctx.journal.write(if err.is_some() { "failed" } else { "done" }, &label, &serde_json::json!({ "error": err }));
    (batch, err)
}

/// One planned change, before it runs.
#[derive(Debug, Clone, Serialize)]
enum Planned {
    Copy(PathBuf, PathBuf),
    Move(PathBuf, PathBuf),
    Trash(PathBuf),
    Delete(PathBuf),
    Restore(PathBuf),
    Create(PathBuf, bool),
    Remove(PathBuf, bool),
    Uncopy(PathBuf, PathBuf),
    /// Put `source`'s content into `path`, which must still be as `expect` says.
    Rewrite { path: PathBuf, source: PathBuf, expect: Stamp },
    /// Pack a folder into a zip.
    Pack(PathBuf, PathBuf),
    /// Pack files and folders into a new zip (they stay).
    PackAll(Vec<PathBuf>, PathBuf),
    /// Unpack an item of an archive (a path through it, or the archive itself: all of
    /// it) to a new path.
    Extract(PathBuf, PathBuf),
    /// Permissions `from` → `to`; the item must still have `from`.
    Chmod { path: PathBuf, from: u32, to: u32 },
}

fn do_step(p: Planned, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if ctx.cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    let detail = serde_json::to_value(&p).unwrap_or_default();
    ctx.journal.write("step", &batch.label, &detail);
    let step = match p {
        Planned::Copy(from, to) => {
            // (where in it the copy is, for the marks: relative to this item)
            COPYING.with(|c| *c.borrow_mut() = from.clone());
            if let Err(e) = copy_any(&from, &to, ctx) {
                // a folder stopped (or failed) part way: what's copied whole stays (hours
                // of copying aren't thrown away; the file being written went), as a step
                // of its own, so undo removes it; and the message says how much it is
                let folder = std::fs::symlink_metadata(&to).is_ok_and(|m| m.is_dir());
                if let Some(stamp) = Stamp::of(&to).filter(|_| folder) {
                    let mut got = Vec::new();
                    walk_items(&to, &mut got, &mut |_| true);
                    let files = got.iter().filter(|i| !i.2).count();
                    let bytes: u64 = got.iter().map(|i| i.1).sum();
                    let step = Step::Copied { from: from.clone(), to: to.clone(), stamp };
                    ctx.journal.write("ok", &batch.label, &serde_json::to_value(&step).unwrap_or_default());
                    batch.steps.push(step);
                    let why = if ctx.cancel.load(Ordering::Relaxed) { "Stopped".to_string() } else { format!("{e:#}") };
                    let s = if files == 1 { "" } else { "s" };
                    bail!("{why}: {files} file{s} ({}) copied so far are in {}{PARTIAL}", crate::listing::human_size(bytes), crate::ui::tilde(&to));
                }
                // (a file: nothing half-written stays)
                return Err(e);
            }
            let stamp = Stamp::of(&to).ok_or_else(|| anyhow!("copy of {} vanished", from.display()))?;
            Step::Copied { from, to, stamp }
        }
        Planned::Move(from, to) => {
            move_any(&from, &to, ctx)?;
            Step::Moved { from, to }
        }
        Planned::Trash(path) => {
            ctx.trash.trash(&path).with_context(|| path.display().to_string())?;
            Step::Trashed { path }
        }
        Planned::Delete(path) => {
            let m = std::fs::symlink_metadata(&path)?;
            if m.is_dir() { std::fs::remove_dir_all(&path)? } else { std::fs::remove_file(&path)? }
            Step::Deleted { path }
        }
        Planned::Restore(path) => {
            if exists(&path) {
                bail!("{} exists again: not restoring over it", path.display());
            }
            ctx.trash.restore(&path)?;
            Step::Restored { path }
        }
        Planned::Create(path, dir) => {
            if exists(&path) {
                bail!("{} exists", path.display());
            }
            if dir {
                std::fs::create_dir(&path)?;
            } else {
                std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
            }
            Step::Created { path, dir }
        }
        Planned::Uncopy(from, to) => {
            std::fs::remove_file(&to)?;
            Step::Uncopied { from, to }
        }
        Planned::Rewrite { path, source, expect } => {
            if Stamp::of(&path) != Some(expect) {
                bail!("{} changed on disk since it was opened: not saving over it", path.display());
            }
            // the old content first, then the new one written beside it and renamed over
            let backup = ctx.journal.backup_path(&path, "old");
            std::fs::copy(&path, &backup).with_context(|| format!("backup of {}", path.display()))?;
            replace_content(&path, &source)?;
            let stamp = Stamp::of(&path).ok_or_else(|| anyhow!("{} vanished", path.display()))?;
            Step::Rewrote { path, backup, stamp }
        }
        Planned::Pack(from, to) => {
            if exists(&to) {
                bail!("{} exists", to.display());
            }
            let part = to.with_file_name(format!("{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
            if exists(&part) {
                bail!("{} is there (left from an earlier try?): remove it first", part.display());
            }
            let cancel: &AtomicBool = ctx.cancel;
            let packed = crate::pack::zip_items(std::slice::from_ref(&from), &part, cancel, &mut |n| report(ctx, n, false), &mut |p| packing(std::slice::from_ref(&from), p))?;
            if let Err(e) = crate::pack::check(&part, &packed, cancel, &mut |n| report(ctx, n, false)) {
                let _ = std::fs::remove_file(&part);
                return Err(e.context(format!("checking the zip of {}: the folder stays", from.display())));
            }
            if exists(&to) {
                let _ = std::fs::remove_file(&part);
                bail!("{} appeared meanwhile", to.display());
            }
            std::fs::rename(&part, &to)?;
            let stamp = Stamp::of(&to).ok_or_else(|| anyhow!("{} vanished", to.display()))?;
            Step::Packed { from, to, stamp }
        }
        Planned::PackAll(from, to) => {
            let part = to.with_file_name(format!("{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
            if exists(&to) {
                bail!("{} exists", to.display());
            }
            if exists(&part) {
                bail!("{} is there (left from an earlier try?): remove it first", part.display());
            }
            let cancel: &AtomicBool = ctx.cancel;
            let packed = crate::pack::zip_items(&from, &part, cancel, &mut |n| report(ctx, n, false), &mut |p| packing(&from, p))?;
            if let Err(e) = crate::pack::check(&part, &packed, cancel, &mut |n| report(ctx, n, false)) {
                let _ = std::fs::remove_file(&part);
                return Err(e.context(format!("checking {}", to.display())));
            }
            if exists(&to) {
                let _ = std::fs::remove_file(&part);
                bail!("{} appeared meanwhile", to.display());
            }
            std::fs::rename(&part, &to)?;
            let stamp = Stamp::of(&to).ok_or_else(|| anyhow!("{} vanished", to.display()))?;
            Step::Archived { from, to, stamp }
        }
        Planned::Extract(from, to) => {
            let (archive, inner) = crate::archive::split(&from).ok_or_else(|| anyhow!("{} isn't in an archive", from.display()))?;
            let cancel: &AtomicBool = ctx.cancel;
            let left = crate::archive::extract(&archive, &inner, &to, cancel, &mut |n| report(ctx, n, false)).map_err(|e| anyhow!("{}: {e}", from.display()))?;
            SKIPPED.with(|n| n.set(n.get() + left.skipped));
            let stamp = Stamp::of(&to).ok_or_else(|| anyhow!("{} vanished", to.display()))?;
            // undone like a copy whose original isn't there: to the trash, if unchanged
            Step::Copied { from, to, stamp }
        }
        Planned::Remove(path, dir) => {
            if dir { std::fs::remove_dir(&path)? } else { std::fs::remove_file(&path)? }
            Step::Removed { path, dir }
        }
        Planned::Chmod { path, from, to } => {
            let m = std::fs::symlink_metadata(&path).with_context(|| path.display().to_string())?;
            if m.file_type().is_symlink() {
                bail!("{} is a link: its permissions are its target's", path.display());
            }
            if crate::modes::of(&m) != from {
                bail!("{}: permissions changed meanwhile ({:o}, not {from:o}): not changing them", path.display(), crate::modes::of(&m));
            }
            crate::modes::set(&path, to).with_context(|| path.display().to_string())?;
            Step::Chmoded { path, from, to }
        }
    };
    ctx.journal.write("ok", &batch.label, &serde_json::to_value(&step).unwrap_or_default());
    batch.steps.push(step);
    Ok(())
}

pub fn exists(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok()
}

/// The path with links and `..` resolved, like `canonicalize`; but on Windows without the
/// `\\?\` it puts in front (`\\?\C:\x` → `C:\x`, `\\?\UNC\host\share` → `\\host\share`),
/// which would show in titles, copied paths and snapshots. Kept where only that form
/// leads to the file (a name ending in a dot or a space).
pub fn real_path(p: &Path) -> std::io::Result<PathBuf> {
    let real = std::fs::canonicalize(p)?;
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        let mut parts = real.components();
        let plain = match parts.next() {
            Some(Component::Prefix(pre)) => match pre.kind() {
                Prefix::VerbatimDisk(d) => Some(PathBuf::from(format!("{}:", d as char))),
                Prefix::VerbatimUNC(host, share) => Some(PathBuf::from(format!(r"\\{}\{}", host.to_string_lossy(), share.to_string_lossy()))),
                _ => None,
            },
            _ => None,
        };
        if let Some(mut plain) = plain {
            plain.extend(parts);
            if std::fs::canonicalize(&plain).is_ok_and(|c| c == real) {
                return Ok(plain);
            }
        }
    }
    Ok(real)
}

/// Where `src` would land in `dest` and whether that name is taken.
pub fn clashes(sources: &[PathBuf], dest: &Path, under: Option<&Path>) -> Vec<PathBuf> {
    sources
        .iter()
        .filter_map(|s| {
            let t = folder_for(s, dest, under).join(s.file_name()?);
            (t != *s && exists(&t)).then_some(t)
        })
        .collect()
}

/// The end of the message of a copy stopped part way (what's copied stays, a step).
const PARTIAL: &str = " (kept until you say otherwise)";

/// A copy stopped part way: the folder holding what it copied (asked about: keep it, or
/// to the trash).
pub fn partial_copy(batch: &Batch, error: Option<&str>) -> Option<PathBuf> {
    if !error?.ends_with(PARTIAL) {
        return None;
    }
    match batch.steps.last()? {
        Step::Copied { to, .. } => Some(to.clone()),
        _ => None,
    }
}

/// `paths` without those inside another of them.
fn outermost(paths: &[PathBuf]) -> impl Iterator<Item = &PathBuf> {
    paths.iter().filter(|p| !paths.iter().any(|q| q != *p && p.starts_with(q)))
}

/// The folder an item goes into: `dest`, or with its folders kept from `under` on
/// (`under/a/b/x.txt`: `dest/a/b`).
pub fn folder_for(src: &Path, dest: &Path, under: Option<&Path>) -> PathBuf {
    match (under, src.parent()) {
        (Some(u), Some(parent)) => parent.strip_prefix(u).map_or_else(|_| dest.to_path_buf(), |rel| dest.join(rel)),
        _ => dest.to_path_buf(),
    }
}

/// Where the items of a selection from several folders start to differ, for keeping
/// their folders: the folder holding the deepest folder they share, so that one is
/// made too (`…/Reviews/a/x.txt` and `…/Reviews/b/y.txt`: from `…` on, `Reviews/a/x.txt`).
/// None: one folder holds them all (nothing to keep).
pub fn keep_from(sources: &[PathBuf]) -> Option<PathBuf> {
    let first = sources.first()?.parent()?;
    if sources.iter().all(|s| s.parent() == Some(first)) {
        return None;
    }
    let mut shared = first.to_path_buf();
    for s in sources {
        while !s.starts_with(&shared) {
            shared = shared.parent()?.to_path_buf();
        }
    }
    Some(shared.parent().map_or(shared.clone(), Path::to_path_buf))
}

#[allow(clippy::too_many_arguments)]
fn transfer(sources: &[PathBuf], dest: &Path, conflict: Conflict, moving: bool, under: Option<&Path>, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if !dest.is_dir() {
        bail!("{} is not a folder", dest.display());
    }
    // nothing to write there: said at once, before the sources are walked (that takes
    // minutes for a big tree on a slow drive)
    if let Some(why) = crate::drives::cant_write(dest) {
        bail!("{why}");
    }
    // what leaves this disk (a copy, or a move to another one) must fit there
    let crossing: Vec<&PathBuf> = sources.iter().filter(|s| !moving || !crate::drives::same_fs(s, dest)).collect();
    if moving && let Some(s) = sources.iter().find(|s| in_archive(s)) {
        bail!("{} is inside an archive: moving out comes later, copy it out instead", s.display());
    }
    // counted first (the free space, the time left): on a slow drive a big tree takes a
    // while, so it says how far it is, and Ctrl+C stops it
    let mut items = Vec::new();
    let label = batch.label.clone();
    let cancel = ctx.cancel;
    let mut counted = 0usize;
    let resuming = conflict == Conflict::Resume && !moving;
    for s in &crossing {
        // resuming: only what's missing there counts (for the space, the time left)
        let there = resuming.then(|| target_of(s, dest, under)).filter(|t| exists(t));
        let mut tick = |v: &[Item]| {
            if v.len() >= counted + 500 {
                counted = v.len();
                let bytes: u64 = v.iter().map(|i| i.1).sum();
                let p = Progress { label: format!("{label}: counting… {} items, {}", v.len(), crate::listing::human_size(bytes)), ..Default::default() };
                PROGRESS.with(|q| *q.borrow_mut() = p);
                report(ctx, 0, false);
            }
            !cancel.load(Ordering::Relaxed)
        };
        let walked = match &there {
            Some(t) => walk_missing(s, t, &mut items, &mut tick),
            None => items_of(s, &mut items, &mut tick),
        };
        if !walked {
            bail!("cancelled");
        }
    }
    // names the target can't hold: none copied, the paths reported to ask what to do;
    // asked already: left out or with _, and the rest must fit
    let fs = crate::drives::fs_type(dest).unwrap_or_default();
    if crate::drives::fat_names(&fs) && !crossing.is_empty() {
        match NAMES.with(|n| n.get().0) {
            Names::Refuse => {
                let mut bad = Vec::new();
                for s in &crossing {
                    // the folders kept on the way count too
                    if let (Some(u), Some(parent)) = (under, s.parent()) {
                        for a in parent.ancestors().take_while(|a| a.starts_with(u) && *a != u) {
                            if a.file_name().is_some_and(|n| !crate::drives::fat_name_ok(&n.to_string_lossy())) && !bad.contains(&a.to_path_buf()) {
                                bad.push(a.to_path_buf());
                            }
                        }
                    }
                    bad_names_below(s, &mut bad);
                }
                if !bad.is_empty() {
                    let n = bad.len();
                    let first = bad.iter().take(2).map(|p| shown_path(p, dest)).collect::<Vec<_>>().join(", ");
                    BAD_NAMES.with(|b| *b.borrow_mut() = bad);
                    bail!("{} ({fs}) can't hold {n} name{}: {first}{}", dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), if n == 1 { "" } else { "s" }, if n > 2 { ", …" } else { "" });
                }
            }
            Names::Skip if moving => bail!("a move can't leave names out: copy instead"),
            Names::Replace if moving => bail!("a move can't change names: copy instead"),
            Names::Skip => items.retain(|i| crate::drives::fat_name_ok(&i.0)),
            Names::Replace => items.iter_mut().for_each(|i| i.0 = crate::drives::fat_name(&i.0)),
        }
    }
    if !crossing.is_empty()
        && let Some(problem) = crate::drives::check_fit(
            &items,
            &crate::drives::fs_type(dest).unwrap_or_default(),
            crate::drives::space(dest).map(|(free, _)| free),
            &dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dest.display().to_string()),
        )
    {
        bail!("{problem}");
    }
    // (what crosses to another disk is copied: its bytes, a move's too, so the time left shows;
    // a rename on the same disk is instant and counts nothing)
    let total: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    // (folders kept: the items land below dest, not in it; shown when all is done)
    let prog = Progress { label: batch.label.clone(), done: 0, total, current: String::new(), within: PathBuf::new(), dest: under.is_none().then(|| dest.to_path_buf()) };
    PROGRESS.with(|p| *p.borrow_mut() = prog.clone());
    let top = dest;
    for src in sources {
        let Some(name) = src.file_name() else { continue };
        // its folders kept: made as needed, the outermost first (each a step: undone too);
        // their names under the copy's rule, like the items'
        let kept;
        let dest = match under {
            None => top,
            Some(u) => {
                let rel = src.parent().and_then(|p| p.strip_prefix(u).ok()).unwrap_or(Path::new(""));
                let mut d = top.to_path_buf();
                let mut from = u.to_path_buf();
                let mut left_out = false;
                for c in rel.iter() {
                    let Some(n) = target_name(&c.to_string_lossy(), &d, &from) else {
                        left_out = true;
                        break;
                    };
                    from.push(c);
                    d.push(n);
                    if !exists(&d) {
                        do_step(Planned::Create(d.clone(), true), batch, ctx)?;
                    } else if !d.is_dir() {
                        bail!("{} is in the way of a folder", d.display());
                    }
                }
                if left_out {
                    continue;
                }
                kept = d;
                kept.as_path()
            }
        };
        // a name the target can't hold, asked about: left out, or with _
        let fixed;
        let name = match target_name(&name.to_string_lossy(), dest, src.parent().unwrap_or(Path::new(""))) {
            Some(n) if n == name.to_string_lossy() => name,
            Some(n) => {
                fixed = std::ffi::OsString::from(n);
                fixed.as_os_str()
            }
            None => continue,
        };
        // (also through a link: dest may be a link to a folder inside src)
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        let src_is_dir = std::fs::symlink_metadata(src).is_ok_and(|m| m.is_dir());
        if dest.starts_with(src) || (src_is_dir && real(dest).starts_with(real(src))) {
            bail!("can't put {} into itself", src.display());
        }
        let mut target = dest.join(name);
        if target == *src {
            if moving {
                continue; // already here
            }
            // copy into its own folder: a duplicate
            target = crate::listing::free_name(dest, &name.to_string_lossy());
        } else if exists(&target) {
            match conflict {
                Conflict::Skip => continue,
                Conflict::Resume if moving || in_archive(src) => continue,
                Conflict::Resume => {
                    start_item(ctx, &name.to_string_lossy());
                    fill(src, &target, batch, ctx)?;
                    continue;
                }
                Conflict::KeepBoth => target = crate::listing::free_name(dest, &name.to_string_lossy()),
                Conflict::Overwrite => do_step(Planned::Trash(target.clone()), batch, ctx)?,
            }
        }
        start_item(ctx, &name.to_string_lossy());
        if moving {
            do_step(Planned::Move(src.clone(), target), batch, ctx)?;
        } else if in_archive(src) {
            do_step(Planned::Extract(src.clone(), target), batch, ctx)?;
        } else {
            do_step(Planned::Copy(src.clone(), target), batch, ctx)?;
        }
    }
    Ok(())
}

/// Where `src` lands in `dest` (its folders from `under` on kept, as named).
fn target_of(src: &Path, dest: &Path, under: Option<&Path>) -> PathBuf {
    let name = src.file_name().unwrap_or_default();
    match under.and_then(|u| src.parent()?.strip_prefix(u).ok()) {
        Some(rel) => dest.join(rel).join(name),
        None => dest.join(name),
    }
}

/// Copied already: the same kind, and for a file the same size and date (to 2 s: FAT
/// keeps no finer).
fn copied_already(src: &std::fs::Metadata, there: &std::fs::Metadata) -> bool {
    if src.is_dir() || there.is_dir() || src.file_type().is_symlink() || there.file_type().is_symlink() {
        return src.file_type() == there.file_type();
    }
    let near = match (src.modified(), there.modified()) {
        (Ok(a), Ok(b)) => a.duration_since(b).or_else(|_| b.duration_since(a)).is_ok_and(|d| d <= Duration::from_secs(2)),
        _ => false,
    };
    src.len() == there.len() && near
}

/// [`walk_items`], only what a resumed copy of `src` to `there` still has to copy.
fn walk_missing(src: &Path, there: &Path, out: &mut Vec<Item>, tick: &mut dyn FnMut(&[Item]) -> bool) -> bool {
    let (Ok(m), Ok(t)) = (std::fs::symlink_metadata(src), std::fs::symlink_metadata(there)) else {
        return walk_items(src, out, tick);
    };
    if !(m.is_dir() && t.is_dir()) {
        return if copied_already(&m, &t) { true } else { walk_items(src, out, tick) };
    }
    if !tick(out) {
        return false;
    }
    let Ok(rd) = std::fs::read_dir(src) else { return true };
    for e in rd.flatten() {
        if !walk_missing(&e.path(), &there.join(e.file_name()), out, tick) {
            return false;
        }
    }
    true
}

/// A copy resumed: `src` into `there`, which exists. Folders on both sides: gone through;
/// what's missing: copied (a folder as one step); a file copied already: stays; another
/// in its place goes to the trash first (an older or half copy) and is copied again. A
/// file where a folder goes (or the other way): refused, nothing guessed.
fn fill(src: &Path, there: &Path, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if ctx.cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    let m = std::fs::symlink_metadata(src).with_context(|| src.display().to_string())?;
    let Ok(t) = std::fs::symlink_metadata(there) else {
        return do_step(Planned::Copy(src.to_path_buf(), there.to_path_buf()), batch, ctx);
    };
    if m.is_dir() && t.is_dir() {
        let mut names: Vec<_> = std::fs::read_dir(src).with_context(|| src.display().to_string())?.flatten().map(|e| e.file_name()).collect();
        names.sort();
        for n in names {
            fill(&src.join(&n), &there.join(&n), batch, ctx)?;
        }
        return Ok(());
    }
    if copied_already(&m, &t) {
        return Ok(());
    }
    if m.is_dir() != t.is_dir() {
        bail!("{} is in the way: a {} where a {} goes", there.display(), if t.is_dir() { "folder" } else { "file" }, if m.is_dir() { "folder" } else { "file" });
    }
    do_step(Planned::Trash(there.to_path_buf()), batch, ctx)?;
    do_step(Planned::Copy(src.to_path_buf(), there.to_path_buf()), batch, ctx)
}

/// The name an item of folder `from` gets in `dest` under the running copy's rule
/// ([`Names`]): its own; with `_` for what the target can't hold; None: left out. Only
/// names the target can't hold are touched, and only when the copy was asked to. A
/// changed name is free in `dest` and in `from` (`Icon\r` beside `Icon_` becomes
/// `Icon_ (2)`, whichever is copied first).
fn target_name(name: &str, dest: &Path, from: &Path) -> Option<String> {
    let (rule, _) = NAMES.with(|n| n.get());
    if rule == Names::Refuse || crate::drives::fat_name_ok(name) {
        return Some(name.to_string());
    }
    NAMES.with(|n| n.set((rule, n.get().1 + 1)));
    match rule {
        Names::Skip => None,
        _ => {
            let fixed = crate::drives::fat_name(name);
            let free = |n: &str| !exists(&dest.join(n)) && !exists(&from.join(n));
            if free(&fixed) {
                return Some(fixed);
            }
            let (stem, ext) = match fixed.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
                _ => (fixed.clone(), String::new()),
            };
            (2..).map(|i| format!("{stem} ({i}){ext}")).find(|n| free(n))
        }
    }
}

/// The items at and below `p` whose names FAT and exFAT can't hold (links not followed).
fn bad_names_below(p: &Path, out: &mut Vec<PathBuf>) {
    if p.file_name().is_some_and(|n| !crate::drives::fat_name_ok(&n.to_string_lossy())) {
        out.push(p.to_path_buf());
    }
    if std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
        && let Ok(rd) = std::fs::read_dir(p)
    {
        for e in rd.flatten() {
            bad_names_below(&e.path(), out);
        }
    }
}

/// A path for a message: from the copied item's folder on, what can't be seen made
/// visible (`Movies/Icon\r`).
pub fn shown_path(p: &Path, _dest: &Path) -> String {
    let parts: Vec<String> = p.iter().rev().take(3).map(|c| crate::drives::visible_name(&c.to_string_lossy())).collect();
    let mut parts: Vec<String> = parts.into_iter().rev().collect();
    if p.iter().count() > 3 {
        parts.insert(0, "…".into());
    }
    parts.join("/")
}

/// The names the request just run found the target can't hold (taken: cleared).
pub fn take_bad_names() -> Vec<PathBuf> {
    BAD_NAMES.with(|b| std::mem::take(&mut *b.borrow_mut()))
}

/// A path through an archive file (`pack.zip/docs`), not a real item.
pub fn in_archive(p: &Path) -> bool {
    !exists(p) && crate::archive::split(p).is_some()
}

/// [`walk_items`], also for items inside an archive (from its index).
/// Every item below `p` (and it). `tick` hears how far it got; false: stop (then false).
fn items_of(p: &Path, out: &mut Vec<Item>, tick: &mut dyn FnMut(&[Item]) -> bool) -> bool {
    if in_archive(p) {
        out.extend(crate::archive::items_below(p).unwrap_or_default());
        true
    } else {
        walk_items(p, out, tick)
    }
}

/// Unpack each archive beside it, then trash it unless `keep`: one item at its top comes
/// out as it is (`photos.zip` holding `photos/`), several go into a new folder named
/// after the archive. An existing name is refused. Stops at the first error.
fn unzip_all(archives: &[PathBuf], keep: bool, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    let mut plan = Vec::new();
    let mut items = Vec::new();
    for a in archives {
        let format = crate::archive::detect(a).ok_or_else(|| anyhow!("{} isn't an archive (zip, tar, tar.gz)", a.display()))?;
        if format == crate::archive::Format::Snapshot {
            bail!("{} is a snapshot: names, sizes and dates, no files to unpack", a.display());
        }
        let l = crate::archive::index(a).map_err(|e| anyhow!("{}: {e}", a.display()))?;
        let dir = a.parent().context("no folder to unpack into")?;
        let top = l.items("").cloned().unwrap_or_default();
        let (from, to) = match top.as_slice() {
            [] => bail!("{} is empty", a.display()),
            [(name, ..)] => (a.join(name), dir.join(name)),
            _ => (a.clone(), dir.join(crate::archive::unpacked_name(a))),
        };
        if exists(&to) {
            bail!("{} exists beside {}: nothing unpacked", to.file_name().unwrap_or_default().to_string_lossy(), a.file_name().unwrap_or_default().to_string_lossy());
        }
        if plan.iter().any(|(_, t, _): &(PathBuf, PathBuf, &PathBuf)| *t == to) {
            bail!("two archives would unpack to {}", to.display());
        }
        items.extend(crate::archive::items_below(&from).unwrap_or_default());
        plan.push((from, to, a));
    }
    if let Some(dir) = archives.first().and_then(|a| a.parent())
        && let Some(problem) = crate::drives::check_fit(&items, &crate::drives::fs_type(dir).unwrap_or_default(), crate::drives::space(dir).map(|(free, _)| free), &dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.display().to_string()))
    {
        bail!("{problem}");
    }
    let total: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    PROGRESS.with(|p| *p.borrow_mut() = Progress { label: batch.label.clone(), done: 0, total, current: String::new(), within: PathBuf::new(), dest: None });
    for (from, to, a) in plan {
        start_item(ctx, &a.file_name().unwrap_or_default().to_string_lossy());
        do_step(Planned::Extract(from, to), batch, ctx)?;
        if !keep {
            do_step(Planned::Trash(a.clone()), batch, ctx)?;
        }
    }
    Ok(())
}

/// One item copied under another name; nothing is ever overwritten.
fn duplicate(source: &Path, target: &Path, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if exists(target) {
        bail!("{} exists already", target.file_name().unwrap_or_default().to_string_lossy());
    }
    if target.starts_with(source) {
        bail!("can't put {} into itself", source.display());
    }
    let dest = target.parent().context("no folder to put it in")?;
    let mut items = Vec::new();
    walk_items(source, &mut items, &mut |_| true);
    if let Some(problem) = crate::drives::check_fit(&items, &crate::drives::fs_type(dest).unwrap_or_default(), crate::drives::space(dest).map(|(free, _)| free), &dest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()) {
        bail!("{problem}");
    }
    let total: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    PROGRESS.with(|p| *p.borrow_mut() = Progress { label: batch.label.clone(), done: 0, total, current: String::new(), within: PathBuf::new(), dest: Some(dest.to_path_buf()) });
    start_item(ctx, &target.file_name().unwrap_or_default().to_string_lossy());
    do_step(Planned::Copy(source.to_path_buf(), target.to_path_buf()), batch, ctx)
}

/// An item to copy, as `walk_items` lists it: name, size, folder.
type Item = (String, u64, bool);

/// A sync: first the moves (each on its side, the folders it goes into made), then the
/// copies: each item checked to be as compared, what's in its place to the trash, then
/// copied there (the date kept). The copies must fit on each side first. Stops at the
/// first error.
fn sync_all(copies: &[SyncCopy], moves: &[SyncMove], batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    // what goes to each folder must fit there
    let mut by_dest: Vec<(PathBuf, Vec<Item>)> = Vec::new();
    for c in copies {
        let dest = c.to.parent().context("no folder to put it in")?.to_path_buf();
        let at = match by_dest.iter().position(|(d, _)| crate::drives::same_fs(d, &dest)) {
            Some(i) => i,
            None => {
                by_dest.push((dest, Vec::new()));
                by_dest.len() - 1
            }
        };
        walk_items(&c.from, &mut by_dest[at].1, &mut |_| true);
    }
    for (dest, items) in &by_dest {
        if let Some(problem) = crate::drives::check_fit(items, &crate::drives::fs_type(dest).unwrap_or_default(), crate::drives::space(dest).map(|(free, _)| free), &dest.display().to_string()) {
            bail!("{problem}");
        }
    }
    let total: u64 = by_dest.iter().flat_map(|(_, i)| i).filter(|i| !i.2).map(|i| i.1).sum();
    PROGRESS.with(|p| *p.borrow_mut() = Progress { label: batch.label.clone(), done: 0, total, current: String::new(), within: PathBuf::new(), dest: None });
    for m in moves {
        if !exists(&m.from) || m.from_was.is_some_and(|was| Stamp::of(&m.from) != Some(was)) {
            bail!("{} changed since it was compared: compare again", m.from.display());
        }
        if exists(&m.to) {
            bail!("{} is there now: compare again", m.to.display());
        }
        if m.to.starts_with(&m.from) {
            bail!("can't put {} into itself", m.from.display());
        }
        // the folders it goes into, from the outermost one missing
        let mut missing: Vec<&Path> = m.to.ancestors().skip(1).take_while(|a| !exists(a)).collect();
        missing.reverse();
        for dir in missing {
            do_step(Planned::Create(dir.to_path_buf(), true), batch, ctx)?;
        }
        start_item(ctx, &m.from.file_name().unwrap_or_default().to_string_lossy());
        do_step(Planned::Move(m.from.clone(), m.to.clone()), batch, ctx)?;
    }
    for c in copies {
        if Stamp::of(&c.from) != Some(c.from_was) {
            bail!("{} changed since it was compared: compare again", c.from.display());
        }
        if Stamp::of(&c.to) != c.to_was {
            bail!("{} changed since it was compared: compare again", c.to.display());
        }
        if !c.to.parent().is_some_and(Path::is_dir) {
            bail!("{} is gone", c.to.parent().unwrap_or(&c.to).display());
        }
        if c.to_was.is_some() {
            do_step(Planned::Trash(c.to.clone()), batch, ctx)?;
        }
        start_item(ctx, &c.from.file_name().unwrap_or_default().to_string_lossy());
        do_step(Planned::Copy(c.from.clone(), c.to.clone()), batch, ctx)?;
    }
    Ok(())
}

/// Zip each folder beside itself (checked), then trash it. Stops at the first error.
fn zip_all(folders: &[PathBuf], keep: bool, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if let Some(why) = folders.iter().filter_map(|f| f.parent()).find_map(crate::drives::cant_write) {
        bail!("{why}");
    }
    let mut items = Vec::new();
    for f in folders {
        let m = std::fs::symlink_metadata(f).with_context(|| f.display().to_string())?;
        if !m.is_dir() {
            bail!("{} isn't a folder: only folders are zipped", f.display());
        }
        walk_items(f, &mut items, &mut |_| true);
    }
    let bytes: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    // the zip is written beside the folder before the folder goes: room for it all
    if let Some(parent) = folders.first().and_then(|f| f.parent())
        && let Some((free, _)) = crate::drives::space(parent)
        && free < bytes
    {
        bail!("not enough room for the zip beside the folder ({} free, up to {} needed)", crate::listing::human_size(free), crate::listing::human_size(bytes));
    }
    // read twice: packing, then checking
    let prog = Progress { label: batch.label.clone(), done: 0, total: bytes * 2, current: String::new(), within: PathBuf::new(), dest: None };
    PROGRESS.with(|p| *p.borrow_mut() = prog.clone());
    for f in folders {
        let name = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let to = f.with_file_name(format!("{name}.zip"));
        if exists(&to) {
            bail!("{} exists", to.display());
        }
        start_item(ctx, &name);
        do_step(Planned::Pack(f.clone(), to), batch, ctx)?;
        // (the zip checked first: only then may the folder go)
        if !keep {
            do_step(Planned::Trash(f.clone()), batch, ctx)?;
        }
    }
    Ok(())
}

/// Pack files and folders into one new zip `to` (checked); then, unless `keep`, they go
/// to the trash.
fn pack_all(sources: &[PathBuf], to: &Path, keep: bool, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    if exists(to) {
        bail!("{} exists", to.display());
    }
    if let Some(why) = to.parent().and_then(crate::drives::cant_write) {
        bail!("{why}");
    }
    let mut items = Vec::new();
    for s in sources {
        std::fs::symlink_metadata(s).with_context(|| s.display().to_string())?;
        walk_items(s, &mut items, &mut |_| true);
    }
    let bytes: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    if let Some(parent) = to.parent()
        && let Some((free, _)) = crate::drives::space(parent)
        && free < bytes
    {
        bail!("not enough room for the zip ({} free, up to {} needed)", crate::listing::human_size(free), crate::listing::human_size(bytes));
    }
    // read twice: packing, then checking
    let prog = Progress { label: batch.label.clone(), done: 0, total: bytes * 2, current: String::new(), within: PathBuf::new(), dest: None };
    PROGRESS.with(|p| *p.borrow_mut() = prog.clone());
    start_item(ctx, &to.file_name().unwrap_or_default().to_string_lossy());
    do_step(Planned::PackAll(sources.to_vec(), to.to_path_buf()), batch, ctx)?;
    // (the zip checked first: only then may they go)
    if !keep {
        sources.iter().try_for_each(|s| do_step(Planned::Trash(s.clone()), batch, ctx))?;
    }
    Ok(())
}

/// Renames in two phases when names swap (a→b, b→a): through temporary names.
fn rename_all(pairs: &[(PathBuf, PathBuf)], batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    let pairs: Vec<&(PathBuf, PathBuf)> = pairs.iter().filter(|(a, b)| a != b).collect();
    let sources: std::collections::HashSet<&PathBuf> = pairs.iter().map(|(a, _)| a).collect();
    let mut targets = std::collections::HashSet::new();
    for (a, b) in &pairs {
        if !targets.insert(b) {
            bail!("two items would be named {}", b.display());
        }
        // a target that exists and isn't itself being renamed away
        // (a case-only rename on a case-insensitive file system is fine)
        if exists(b) && !sources.contains(b) && !same_file(a, b) {
            bail!("{} exists", b.display());
        }
    }
    let chained = pairs.iter().any(|(_, b)| sources.contains(b));
    if !chained {
        for (a, b) in &pairs {
            do_step(Planned::Move(a.clone(), b.clone()), batch, ctx)?;
        }
        return Ok(());
    }
    let mut temps = Vec::new();
    for (i, (a, b)) in pairs.iter().enumerate() {
        let tmp = a.with_file_name(format!(".lazyfile-rename-{}-{i}", std::process::id()));
        do_step(Planned::Move(a.clone(), tmp.clone()), batch, ctx)?;
        temps.push((tmp, b.clone()));
    }
    for (tmp, b) in temps {
        do_step(Planned::Move(tmp, b), batch, ctx)?;
    }
    Ok(())
}

/// The inverse of every step of `b`, last first.
fn invert(b: &Batch, out: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    for s in b.steps.iter().rev() {
        let planned = match s {
            Step::Moved { from, to } => {
                if !exists(to) {
                    bail!("{} is gone", to.display());
                }
                if exists(from) {
                    bail!("{} exists again", from.display());
                }
                Planned::Move(to.clone(), from.clone())
            }
            Step::Copied { to, stamp, .. } => {
                match Stamp::of(to) {
                    None => bail!("{} is gone", to.display()),
                    Some(now) if now != *stamp => bail!("{} changed since it was copied: not removing it", to.display()),
                    _ => {}
                }
                // a file whose original is still there, unchanged (copies keep the
                // mtime): nothing is lost by removing it. Otherwise: the trash.
                let is_file = stamp.size != u64::MAX;
                match s {
                    Step::Copied { from, .. } if is_file && Stamp::of(from) == Some(*stamp) => Planned::Uncopy(from.clone(), to.clone()),
                    _ => Planned::Trash(to.clone()),
                }
            }
            Step::Uncopied { from, to } => Planned::Copy(from.clone(), to.clone()),
            Step::Trashed { path } => Planned::Restore(path.clone()),
            Step::Restored { path } => Planned::Trash(path.clone()),
            Step::Created { path, dir } => {
                let empty = if *dir {
                    std::fs::read_dir(path).map(|mut d| d.next().is_none()).unwrap_or(false)
                } else {
                    std::fs::metadata(path).map(|m| m.len() == 0).unwrap_or(false)
                };
                // something was put into it since: the trash keeps it
                if empty { Planned::Remove(path.clone(), *dir) } else { Planned::Trash(path.clone()) }
            }
            Step::Removed { path, dir } => Planned::Create(path.clone(), *dir),
            // the zip goes (to the trash), if unchanged; the folder comes back in the
            // step before (undone after this one)
            Step::Packed { to, stamp, .. } | Step::Archived { to, stamp, .. } => {
                if Stamp::of(to) != Some(*stamp) {
                    bail!("{} changed since it was made: not removing it", to.display());
                }
                Planned::Trash(to.clone())
            }
            Step::Deleted { path } => bail!("{} was deleted for good", path.display()),
            // back to the old bits, if nobody changed them since
            Step::Chmoded { path, from, to } => Planned::Chmod { path: path.clone(), from: *to, to: *from },
            // back to the old content, if nobody changed the file since
            Step::Rewrote { path, backup, stamp } => {
                if Stamp::of(path) != Some(*stamp) {
                    bail!("{} changed since it was saved: not undoing over it", path.display());
                }
                Planned::Rewrite { path: path.clone(), source: backup.clone(), expect: *stamp }
            }
        };
        do_step(planned, out, ctx)?;
    }
    Ok(())
}

/// `chmod` one item, and with `recursive` everything inside a folder (links are left
/// alone, never followed). A folder you'd still enter afterwards changes first (so its
/// contents can be reached), one you wouldn't after its contents.
fn chmod_tree(path: &Path, spec: &crate::modes::Spec, recursive: bool, batch: &mut Batch, ctx: &mut Ctx) -> Result<()> {
    let m = std::fs::symlink_metadata(path).with_context(|| path.display().to_string())?;
    if m.file_type().is_symlink() {
        return Ok(());
    }
    let from = crate::modes::of(&m);
    // (Windows: only read-only, only files)
    let to = crate::modes::effective(from, spec.apply(from, m.is_dir()), m.is_dir());
    let change = |batch: &mut Batch, ctx: &mut Ctx| match to {
        Some(to) => do_step(Planned::Chmod { path: path.to_path_buf(), from, to }, batch, ctx),
        None => Ok(()),
    };
    if !(recursive && m.is_dir()) {
        return change(batch, ctx);
    }
    let enterable = cfg!(not(unix)) || to.unwrap_or(from) & 0o500 == 0o500;
    if enterable {
        change(batch, ctx)?;
    }
    let mut children: Vec<PathBuf> = std::fs::read_dir(path).with_context(|| path.display().to_string())?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    children.sort();
    for c in &children {
        chmod_tree(c, spec, true, batch, ctx)?;
    }
    if !enterable {
        change(batch, ctx)?;
    }
    Ok(())
}

/// Write `source`'s bytes into `path` without a moment of a half-written file: into a
/// temporary file beside it (same permissions), then renamed over it.
fn replace_content(path: &Path, source: &Path) -> Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("{} has no folder", path.display()))?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = dir.join(format!(".{name}.lazyfile-saving"));
    std::fs::copy(source, &tmp).with_context(|| format!("writing {}", tmp.display()))?;
    if let Ok(m) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, m.permissions());
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        bail!("saving {}: {e}", path.display());
    }
    Ok(())
}

/// Two items hold the same: the same names and sizes all the way down (a copy checked
/// against its original).
fn same_tree(a: &Path, b: &Path) -> bool {
    let (mut x, mut y) = (Vec::new(), Vec::new());
    walk_items(a, &mut x, &mut |_| true);
    walk_items(b, &mut y, &mut |_| true);
    // (the top's own name may differ: a copy under another name)
    for v in [&mut x, &mut y] {
        if let Some(top) = v.first_mut() {
            top.0.clear();
        }
    }
    x.sort();
    y.sort();
    x == y
}

/// Every item below `p` (and `p`): name, size, is folder; symlinks not followed.
fn walk_items(p: &Path, out: &mut Vec<(String, u64, bool)>, tick: &mut dyn FnMut(&[Item]) -> bool) -> bool {
    let Ok(m) = std::fs::symlink_metadata(p) else { return true };
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    out.push((name, if m.is_dir() { 0 } else { m.len() }, m.is_dir()));
    if !tick(out) {
        return false;
    }
    if m.is_dir()
        && let Ok(rd) = std::fs::read_dir(p)
    {
        for e in rd.flatten() {
            if !walk_items(&e.path(), out, tick) {
                return false;
            }
        }
    }
    true
}

thread_local! {
    static PROGRESS: std::cell::RefCell<Progress> = Default::default();
    /// The item [`copy_whole`] copies now (for [`Progress::within`]).
    static COPYING: std::cell::RefCell<PathBuf> = Default::default();
    static LAST_REPORT: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    /// Links and special files an unpacking left out, in the running request.
    static SKIPPED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// What the running copy does with names the target can't hold, and how many it
    /// left out or changed.
    static NAMES: std::cell::Cell<(Names, usize)> = const { std::cell::Cell::new((Names::Refuse, 0)) };
    /// The items whose names the target can't hold, found by the running request.
    static BAD_NAMES: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A zip being written got to file `p` of one of `items`: that item is the one worked on,
/// `p` where in it (sent with the next report), as a copy says it.
fn packing(items: &[PathBuf], p: &Path) {
    let Some(top) = items.iter().find(|t| p.starts_with(t)) else { return };
    let name = top.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    PROGRESS.with(|g| {
        let mut g = g.borrow_mut();
        g.current = name;
        g.within = p.strip_prefix(top).map(Path::to_path_buf).unwrap_or_default();
    });
}

/// The next item of a batch starts: one progress (bytes done and the item's name), sent now.
fn start_item(ctx: &mut Ctx, name: &str) {
    let p = PROGRESS.with(|p| {
        let mut p = p.borrow_mut();
        p.current = name.to_string();
        p.within = PathBuf::new();
        p.clone()
    });
    LAST_REPORT.with(|l| l.set(Some(Instant::now())));
    (ctx.progress)(&p);
}

fn report(ctx: &mut Ctx, bytes: u64, force: bool) {
    let p = PROGRESS.with(|p| {
        let mut p = p.borrow_mut();
        p.done += bytes;
        p.clone()
    });
    // tests see every report
    let every = if cfg!(test) { Duration::ZERO } else { Duration::from_millis(100) };
    let due = LAST_REPORT.with(|l| l.get().is_none_or(|t| t.elapsed() >= every));
    if due || force {
        LAST_REPORT.with(|l| l.set(Some(Instant::now())));
        (ctx.progress)(&p);
    }
}

/// Copy a file, folder (recursively) or symlink (as a link, never followed).
/// [`copy_any`], all or nothing: stopped or failed part way, what it made of `to` goes
/// again (all of it new: `to` didn't exist, and the original is untouched), so nothing
/// half-copied is left behind outside the journal. Links inside are removed, never followed.
fn copy_whole(from: &Path, to: &Path, ctx: &mut Ctx) -> Result<()> {
    if exists(to) {
        bail!("{} exists", to.display());
    }
    COPYING.with(|c| *c.borrow_mut() = from.to_path_buf());
    let res = copy_any(from, to, ctx);
    if res.is_err() && exists(to) {
        let _ = match std::fs::symlink_metadata(to) {
            Ok(m) if m.is_dir() => std::fs::remove_dir_all(to),
            _ => std::fs::remove_file(to),
        };
    }
    res
}

fn copy_any(from: &Path, to: &Path, ctx: &mut Ctx) -> Result<()> {
    if exists(to) {
        bail!("{} exists", to.display());
    }
    let m = std::fs::symlink_metadata(from).with_context(|| from.display().to_string())?;
    if m.file_type().is_symlink() {
        let target = std::fs::read_link(from)?;
        make_symlink(&target, to)?;
    } else if m.is_dir() {
        std::fs::create_dir(to).with_context(|| to.display().to_string())?;
        // by name: the order the list can tell done from waiting by ([`Progress::within`])
        let mut entries = std::fs::read_dir(from)?.collect::<std::io::Result<Vec<_>>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if ctx.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let Some(name) = target_name(&e.file_name().to_string_lossy(), to, from) else { continue };
            let name = if name == e.file_name().to_string_lossy() { e.file_name() } else { std::ffi::OsString::from(name) };
            copy_any(&e.path(), &to.join(name), ctx)?;
        }
        let _ = std::fs::set_permissions(to, m.permissions());
    } else {
        copy_file(from, to, &m, ctx).with_context(|| from.display().to_string())?;
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path, meta: &std::fs::Metadata, ctx: &mut Ctx) -> Result<()> {
    // where in the item it is (sent with the next report)
    let within = COPYING.with(|c| from.strip_prefix(&*c.borrow()).map(Path::to_path_buf).unwrap_or_default());
    PROGRESS.with(|p| p.borrow_mut().within = within);
    let mut src = std::fs::File::open(from)?;
    let mut dst = std::fs::OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut buf = vec![0u8; 1 << 20];
    let mut copied = 0u64;
    let res = (|| -> Result<()> {
        loop {
            if ctx.cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            dst.write_all(&buf[..n])?;
            copied += n as u64;
            report(ctx, n as u64, false);
        }
        dst.flush()?;
        // a source that ends early without an error (phones, network drives) is no copy
        if copied < meta.len() {
            bail!("only {copied} of {} bytes could be read: not copied", meta.len());
        }
        Ok(())
    })();
    if let Err(e) = res {
        drop(dst);
        // a half-written copy is ours to remove
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    let _ = dst.set_permissions(meta.permissions());
    if let Ok(t) = meta.modified() {
        let _ = dst.set_modified(t);
    }
    Ok(())
}

#[cfg(unix)]
fn make_symlink(target: &Path, at: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, at)?;
    Ok(())
}

#[cfg(windows)]
fn make_symlink(target: &Path, at: &Path) -> Result<()> {
    let r = if target.is_dir() { std::os::windows::fs::symlink_dir(target, at) } else { std::os::windows::fs::symlink_file(target, at) };
    r.map_err(|e| anyhow!("symlink: {e}"))
}

/// Rename; across file systems: copy, then trash the source.
fn move_any(from: &Path, to: &Path, ctx: &mut Ctx) -> Result<()> {
    if exists(to) && !same_file(from, to) {
        bail!("{} exists", to.display());
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            copy_whole(from, to, ctx)?;
            // the copy checked before the original goes
            if !same_tree(from, to) {
                bail!("the copy of {} doesn't match it: the original stays where it is", from.display());
            }
            ctx.trash.trash(from).with_context(|| format!("copied, but can't trash the original {}", from.display()))
        }
        Err(e) => Err(anyhow!("{}: {e}", from.display())),
    }
}

#[cfg(unix)]
fn same_device(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let dev = |p: &Path| std::fs::symlink_metadata(p).ok().map(|m| m.dev());
    // a source that can't be read: not quick (the move reports the error in turn)
    matches!((dev(a), dev(b)), (Some(x), Some(y)) if x == y)
}

/// Windows: the same drive letter (or share); a volume mounted in a folder counts as
/// the same, and its move just isn't quick.
#[cfg(windows)]
fn same_device(a: &Path, b: &Path) -> bool {
    let drive = |p: &Path| {
        std::fs::symlink_metadata(p).ok()?;
        let p = std::path::absolute(p).ok()?;
        match p.components().next() {
            Some(std::path::Component::Prefix(x)) => Some(x.as_os_str().to_string_lossy().to_lowercase()),
            _ => None,
        }
    };
    matches!((drive(a), drive(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(not(any(unix, windows)))]
fn same_device(_a: &Path, _b: &Path) -> bool {
    false
}

/// Two sets of paths share something: one path is the other or inside it.
pub fn overlap(a: &Option<Vec<PathBuf>>, b: &Option<Vec<PathBuf>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.iter().any(|x| b.iter().any(|y| x.starts_with(y) || y.starts_with(x))),
        _ => true,
    }
}

/// `a` and `b` are the same file: `b` is `a` in other letter case on a file system that
/// ignores case (Windows, macOS), so renaming `a` to `b` overwrites nothing. On Linux
/// `x.png` and `X.png` are two files.
pub fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        matches!((std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)), (Ok(x), Ok(y)) if x.dev() == y.dev() && x.ino() == y.ino())
    }
    #[cfg(not(unix))]
    {
        // the parents resolved (the names themselves may be links), then the names
        let resolve = |p: &Path| p.parent().and_then(|d| std::fs::canonicalize(d).ok()).zip(p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        a.file_name().map(|n| n.to_string_lossy().to_lowercase()) == b.file_name().map(|n| n.to_string_lossy().to_lowercase())
            && resolve(a).is_some_and(|x| Some(x) == resolve(b))
            && exists(a)
    }
}

/// The worker thread: runs requests strictly in order.
pub struct Worker {
    pub tx: std::sync::mpsc::Sender<Request>,
    pub cancel: Arc<AtomicBool>,
}

pub enum Event {
    Progress(Progress),
    /// `names`: a copy or move refused for names the target can't hold: the request, to
    /// send again with a rule ([`Names`]), and those items.
    Done { batch: Batch, error: Option<String>, kind: DoneKind, names: Option<(Request, Vec<PathBuf>)> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoneKind {
    Do,
    Undo,
    Redo,
}

impl Worker {
    pub fn spawn(trash: Arc<dyn TrashBin>, journal: Journal, out: impl Fn(Event) + Send + 'static) -> Worker {
        let (tx, rx) = std::sync::mpsc::channel::<Request>();
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        std::thread::Builder::new()
            .name("ops".into())
            .spawn(move || {
                for req in rx {
                    c.store(false, Ordering::Relaxed);
                    let kind = match req {
                        Request::Undo(_) => DoneKind::Undo,
                        Request::Redo(_) => DoneKind::Redo,
                        _ => DoneKind::Do,
                    };
                    let mut progress = |p: &Progress| out(Event::Progress(p.clone()));
                    let mut ctx = Ctx { trash: trash.as_ref(), journal: &journal, cancel: &c, progress: &mut progress };
                    let again = matches!(req, Request::Copy { .. } | Request::Move { .. }).then(|| req.clone());
                    let (batch, error) = run(req, &mut ctx);
                    let bad = take_bad_names();
                    let names = again.filter(|_| !bad.is_empty()).map(|r| (r, bad));
                    out(Event::Done { batch, error, kind, names });
                }
            })
            .expect("spawn ops worker");
        Worker { tx, cancel }
    }
}

/// The undo stack on disk, so undo survives a restart.
pub fn undo_path() -> Option<PathBuf> {
    dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("undo.json"))
}

pub fn load_undo(path: Option<&Path>) -> Vec<Batch> {
    path.and_then(|p| std::fs::read_to_string(p).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn save_undo(path: Option<&Path>, stack: &[Batch]) {
    let Some(p) = path else { return };
    let keep = &stack[stack.len().saturating_sub(100)..];
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(s) = serde_json::to_string(keep) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, s).is_ok() {
            let _ = std::fs::rename(tmp, p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn real_paths_resolve_dots_without_windows_long_form() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("a/b")).unwrap();
        let r = real_path(&d.path().join("a/b/..")).unwrap();
        assert!(r.ends_with("a") && r.is_absolute() && r.is_dir(), "{}", r.display());
        assert_eq!(fs::canonicalize(&r).unwrap(), fs::canonicalize(d.path().join("a")).unwrap(), "the same place");
        // (Windows) no \\?\ in front, as the title and copied paths would show it
        assert!(!r.to_string_lossy().starts_with(r"\\?\"), "{}", r.display());
        assert!(real_path(&d.path().join("missing")).is_err());
    }

    struct T {
        _d: tempfile::TempDir,
        root: PathBuf,
        trash: FolderTrash,
        journal: Journal,
    }

    #[test]
    fn a_copy_stopped_part_way_keeps_what_it_copied_and_says_how_much() {
        let t = setup();
        for i in 1..=5 {
            t.write(&format!("videos/clip-00{i}.mp4"), &"x".repeat(1000));
        }
        fs::create_dir(t.p("stick")).unwrap();
        // stopped once the second file is under way
        let cancel = AtomicBool::new(false);
        let mut p = |x: &Progress| {
            if x.done >= 1500 {
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let mut ctx = Ctx { trash: &t.trash, journal: &t.journal, cancel: &cancel, progress: &mut p };
        let (b, e) = run(Request::Copy { sources: vec![t.p("videos")], dest: t.p("stick"), conflict: Conflict::Skip, names: Names::Refuse, under: None }, &mut ctx);
        let e = e.expect("stopped");
        // the files copied whole stay; the one being written went
        let kept: Vec<_> = fs::read_dir(t.p("stick/videos")).unwrap().flatten().map(|e| fs::metadata(e.path()).unwrap().len()).collect();
        assert!(!kept.is_empty() && kept.len() < 5 && kept.iter().all(|&n| n == 1000), "{kept:?}");
        let n = kept.len();
        assert!(e.starts_with("Stopped: ") && e.contains(&format!("{n} file")) && partial_copy(&b, Some(&e)) == Some(t.p("stick/videos")), "{e}");
        assert_eq!(fs::read_dir(t.p("videos")).unwrap().count(), 5, "the original untouched");
        // a step of its own: undo removes what was copied
        assert_eq!(b.steps.len(), 1);
        let cancel = AtomicBool::new(false);
        let mut p = |_: &Progress| {};
        let mut ctx = Ctx { trash: &t.trash, journal: &t.journal, cancel: &cancel, progress: &mut p };
        let (_, e) = run(Request::Undo(b), &mut ctx);
        assert!(e.is_none(), "{e:?}");
        assert!(!t.p("stick/videos").exists());
    }

    fn setup() -> T {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        fs::create_dir(&root).unwrap();
        let trash = FolderTrash::new(d.path().join("trash"));
        let journal = Journal::at(Some(d.path().join("journal.jsonl")));
        T { root, trash, journal, _d: d }
    }

    impl T {
        fn run(&self, req: Request) -> (Batch, Option<String>) {
            let cancel = AtomicBool::new(false);
            let mut p = |_: &Progress| {};
            let mut ctx = Ctx { trash: &self.trash, journal: &self.journal, cancel: &cancel, progress: &mut p };
            run(req, &mut ctx)
        }
        fn run_reporting(&self, req: Request) -> Vec<Progress> {
            let cancel = AtomicBool::new(false);
            let mut seen = Vec::new();
            let mut p = |x: &Progress| seen.push(x.clone());
            let mut ctx = Ctx { trash: &self.trash, journal: &self.journal, cancel: &cancel, progress: &mut p };
            let (_, e) = run(req, &mut ctx);
            assert!(e.is_none(), "{e:?}");
            seen
        }
        fn ok(&self, req: Request) -> Batch {
            let (b, e) = self.run(req);
            assert!(e.is_none(), "{e:?}");
            b
        }
        fn p(&self, rel: &str) -> PathBuf {
            self.root.join(rel)
        }
        fn write(&self, rel: &str, text: &str) {
            let p = self.p(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, text).unwrap();
        }
        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.p(rel)).unwrap()
        }
    }

    #[test]
    fn a_resumed_copy_adds_only_whats_missing_and_undoes() {
        let t = setup();
        for i in 1..=4 {
            t.write(&format!("videos/clip-00{i}.mp4"), &format!("clip {i} ").repeat(100));
        }
        t.write("videos/2024/a.mov", "a");
        // an earlier copy stopped: clip-001 copied whole (its date kept), clip-002 an older
        // copy of another size, the rest (and the folder 2024) missing
        let same = t.p("stick/videos/clip-001.mp4");
        fs::create_dir_all(same.parent().unwrap()).unwrap();
        fs::copy(t.p("videos/clip-001.mp4"), &same).unwrap();
        let when = fs::metadata(t.p("videos/clip-001.mp4")).unwrap().modified().unwrap();
        fs::File::options().write(true).open(&same).unwrap().set_modified(when).unwrap();
        t.write("stick/videos/clip-002.mp4", "half");
        let copy = Request::Copy { sources: vec![t.p("videos")], dest: t.p("stick"), conflict: Conflict::Resume, names: Names::Refuse, under: None };
        // only what's missing counts: clips 2-4 and a.mov
        let seen = t.run_reporting(copy.clone());
        assert_eq!(seen.last().unwrap().total, 3 * 700 + 1, "{:?}", seen.last());
        for i in 1..=4 {
            assert_eq!(t.read(&format!("stick/videos/clip-00{i}.mp4")), t.read(&format!("videos/clip-00{i}.mp4")));
        }
        assert_eq!(t.read("stick/videos/2024/a.mov"), "a");
        // again, the same way, to see its steps (all there now: nothing to do)
        let b = t.ok(copy);
        assert!(b.steps.is_empty(), "{:?}", b.steps);
        // undone: back to what the earlier copy left (the older clip-002 from the trash)
        fs::remove_dir_all(t.p("stick")).unwrap();
        fs::create_dir_all(same.parent().unwrap()).unwrap();
        fs::copy(t.p("videos/clip-001.mp4"), &same).unwrap();
        fs::File::options().write(true).open(&same).unwrap().set_modified(when).unwrap();
        t.write("stick/videos/clip-002.mp4", "half");
        let b = t.ok(Request::Copy { sources: vec![t.p("videos")], dest: t.p("stick"), conflict: Conflict::Resume, names: Names::Refuse, under: None });
        assert!(!b.steps.iter().any(|s| matches!(s, Step::Copied { to, .. } if *to == same)), "clip-001 stayed");
        assert_eq!(b.steps.iter().filter(|s| matches!(s, Step::Trashed { .. })).count(), 1);
        let (_, e) = t.run(Request::Undo(b));
        assert!(e.is_none(), "{e:?}");
        let mut left: Vec<_> = fs::read_dir(t.p("stick/videos")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["clip-001.mp4", "clip-002.mp4"]);
        assert_eq!(t.read("stick/videos/clip-002.mp4"), "half");
    }

    #[test]
    fn copy_and_undo() {
        let t = setup();
        t.write("a/one.txt", "1");
        t.write("a/sub/two.txt", "2");
        fs::create_dir(t.p("b")).unwrap();
        let b = t.ok(Request::Copy { sources: vec![t.p("a")], dest: t.p("b"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert_eq!(t.read("b/a/sub/two.txt"), "2");
        assert_eq!(t.read("a/one.txt"), "1");
        let inv = t.ok(Request::Undo(b));
        assert!(!t.p("b/a").exists());
        assert!(t.p("a/one.txt").exists());
        // redo: undo the inverse
        t.ok(Request::Redo(inv));
        assert_eq!(t.read("b/a/one.txt"), "1");
    }

    #[test]
    fn sync_copies_both_ways_and_undoes_as_one() {
        let t = setup();
        t.write("l/new.txt", "new");
        t.write("l/doc.txt", "newer");
        t.write("r/doc.txt", "old");
        t.write("r/sub/only.txt", "o");
        fs::create_dir_all(t.p("l/sub")).unwrap();
        let s = |rel: &str| Stamp::of(&t.p(rel)).unwrap();
        let copies = vec![
            SyncCopy { from: t.p("l/new.txt"), to: t.p("r/new.txt"), from_was: s("l/new.txt"), to_was: None },
            SyncCopy { from: t.p("l/doc.txt"), to: t.p("r/doc.txt"), from_was: s("l/doc.txt"), to_was: Some(s("r/doc.txt")) },
            SyncCopy { from: t.p("r/sub/only.txt"), to: t.p("l/sub/only.txt"), from_was: s("r/sub/only.txt"), to_was: None },
        ];
        let b = t.ok(Request::Sync { copies: copies.clone(), moves: Vec::new() });
        assert_eq!((t.read("r/new.txt"), t.read("r/doc.txt"), t.read("l/sub/only.txt")), ("new".into(), "newer".into(), "o".into()));
        // one undo: the copies gone, the overwritten one back
        t.ok(Request::Undo(b));
        assert!(!t.p("r/new.txt").exists() && !t.p("l/sub/only.txt").exists());
        assert_eq!(t.read("r/doc.txt"), "old");
        // changed since compared: nothing is overwritten
        t.write("r/doc.txt", "edited meanwhile");
        let (_, e) = t.run(Request::Sync { copies: vec![copies[1].clone()], moves: Vec::new() });
        assert!(e.is_some_and(|e| e.contains("changed since")));
        assert_eq!(t.read("r/doc.txt"), "edited meanwhile");
    }

    #[test]
    fn sync_moves_on_one_side_and_undoes_as_one() {
        let t = setup();
        t.write("r/docs/report.txt", "report");
        t.write("r/photos/a.jpg", "a");
        t.write("l/new.txt", "new");
        fs::create_dir_all(t.p("l")).unwrap();
        let moves = vec![
            // a file into a folder that isn't there yet (made, then removed on undo)
            SyncMove { from: t.p("r/docs/report.txt"), to: t.p("r/2026/q4/report.txt"), from_was: Stamp::of(&t.p("r/docs/report.txt")) },
            // a folder as a whole
            SyncMove { from: t.p("r/photos"), to: t.p("r/archive-photos"), from_was: None },
        ];
        let copies = vec![SyncCopy { from: t.p("l/new.txt"), to: t.p("r/new.txt"), from_was: Stamp::of(&t.p("l/new.txt")).unwrap(), to_was: None }];
        let b = t.ok(Request::Sync { copies, moves: moves.clone() });
        assert_eq!((t.read("r/2026/q4/report.txt"), t.read("r/archive-photos/a.jpg"), t.read("r/new.txt")), ("report".into(), "a".into(), "new".into()));
        assert!(!t.p("r/docs/report.txt").exists() && !t.p("r/photos").exists());
        // one undo: back where they were, the folders made for them gone, the copy gone
        t.ok(Request::Undo(b));
        assert_eq!((t.read("r/docs/report.txt"), t.read("r/photos/a.jpg")), ("report".into(), "a".into()));
        assert!(!t.p("r/2026").exists() && !t.p("r/archive-photos").exists() && !t.p("r/new.txt").exists());
        // the target there meanwhile: stops, nothing moved over it
        t.write("r/archive-photos", "in the way");
        let (_, e) = t.run(Request::Sync { copies: Vec::new(), moves: vec![moves[1].clone()] });
        assert!(e.is_some_and(|e| e.contains("is there now")));
        assert!(t.p("r/photos/a.jpg").exists());
        // changed since compared: stops
        t.write("r/docs/report.txt", "edited");
        let (_, e) = t.run(Request::Sync { copies: Vec::new(), moves: vec![moves[0].clone()] });
        assert!(e.is_some_and(|e| e.contains("changed since")));
    }

    #[test]
    fn copy_keeps_mtime() {
        let t = setup();
        t.write("f.txt", "x");
        let old = SystemTime::now() - Duration::from_secs(3600 * 24 * 30);
        fs::File::options().write(true).open(t.p("f.txt")).unwrap().set_modified(old).unwrap();
        fs::create_dir(t.p("d")).unwrap();
        t.ok(Request::Copy { sources: vec![t.p("f.txt")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        let m = fs::metadata(t.p("d/f.txt")).unwrap().modified().unwrap();
        assert!(m.duration_since(old).unwrap_or_default() < Duration::from_secs(2));
    }

    #[test]
    fn copy_into_same_folder_duplicates() {
        let t = setup();
        t.write("f.txt", "x");
        t.ok(Request::Copy { sources: vec![t.p("f.txt")], dest: t.root.clone(), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert_eq!(t.read("f (2).txt"), "x");
    }

    #[test]
    fn undo_refuses_changed_copy() {
        let t = setup();
        t.write("f.txt", "x");
        fs::create_dir(t.p("d")).unwrap();
        let b = t.ok(Request::Copy { sources: vec![t.p("f.txt")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        t.write("d/f.txt", "changed!");
        let (_, e) = t.run(Request::Undo(b));
        assert!(e.unwrap().contains("changed"));
        assert_eq!(t.read("d/f.txt"), "changed!");
    }

    #[test]
    fn move_and_undo() {
        let t = setup();
        t.write("f.txt", "x");
        fs::create_dir(t.p("d")).unwrap();
        let b = t.ok(Request::Move { sources: vec![t.p("f.txt")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(!t.p("f.txt").exists());
        assert_eq!(t.read("d/f.txt"), "x");
        t.ok(Request::Undo(b));
        assert_eq!(t.read("f.txt"), "x");
        assert!(!t.p("d/f.txt").exists());
    }

    #[test]
    fn move_undo_refuses_when_place_taken() {
        let t = setup();
        t.write("f.txt", "x");
        fs::create_dir(t.p("d")).unwrap();
        let b = t.ok(Request::Move { sources: vec![t.p("f.txt")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        t.write("f.txt", "new");
        let (_, e) = t.run(Request::Undo(b));
        assert!(e.is_some());
        assert_eq!(t.read("f.txt"), "new");
        assert_eq!(t.read("d/f.txt"), "x");
    }

    #[test]
    fn move_into_itself_refused() {
        let t = setup();
        fs::create_dir_all(t.p("a/b")).unwrap();
        let (_, e) = t.run(Request::Move { sources: vec![t.p("a")], dest: t.p("a/b"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(e.unwrap().contains("itself"));
        assert!(t.p("a/b").exists());
    }

    #[test]
    fn a_copy_is_checked_against_its_original() {
        let t = setup();
        t.write("a/sub/f.txt", "abc");
        t.write("a/g.txt", "x");
        fs::create_dir(t.p("d")).unwrap();
        t.ok(Request::Copy { sources: vec![t.p("a")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(same_tree(&t.p("a"), &t.p("d/a")));
        // one byte short, one file missing: not the same
        fs::write(t.p("d/a/sub/f.txt"), "ab").unwrap();
        assert!(!same_tree(&t.p("a"), &t.p("d/a")));
        fs::write(t.p("d/a/sub/f.txt"), "abc").unwrap();
        fs::remove_file(t.p("d/a/g.txt")).unwrap();
        assert!(!same_tree(&t.p("a"), &t.p("d/a")));
    }

    #[test]
    fn a_source_that_ends_early_is_no_copy() {
        let t = setup();
        t.write("short.jpg", "abc");
        t.write("full.jpg", "abcdef");
        let full = fs::metadata(t.p("full.jpg")).unwrap();
        let cancel = AtomicBool::new(false);
        let mut p = |_: &Progress| {};
        let mut ctx = Ctx { trash: &t.trash, journal: &t.journal, cancel: &cancel, progress: &mut p };
        let e = copy_file(&t.p("short.jpg"), &t.p("copy.jpg"), &full, &mut ctx).unwrap_err();
        assert!(e.to_string().contains("only 3 of 6 bytes"), "{e}");
        assert!(!t.p("copy.jpg").exists());
    }

    #[test]
    #[cfg(unix)]
    fn copy_into_a_link_to_inside_itself_refused() {
        let t = setup();
        t.write("a/sub/f.txt", "x");
        std::os::unix::fs::symlink(t.p("a/sub"), t.p("into")).unwrap();
        let (_, err) = t.run(Request::Copy { sources: vec![t.p("a")], dest: t.p("into"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(err.is_some_and(|e| e.contains("into itself")));
        assert!(!t.p("a/sub/a").exists(), "nothing copied");
    }

    #[test]
    fn conflicts() {
        let t = setup();
        t.write("f.txt", "new");
        t.write("d/f.txt", "old");
        let src = vec![t.p("f.txt")];
        assert_eq!(clashes(&src, &t.p("d"), None), vec![t.p("d/f.txt")]);
        t.ok(Request::Copy { sources: src.clone(), dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert_eq!(t.read("d/f.txt"), "old");
        t.ok(Request::Copy { sources: src.clone(), dest: t.p("d"), conflict: Conflict::KeepBoth, names: Names::Refuse, under: None });
        assert_eq!(t.read("d/f (2).txt"), "new");
        let b = t.ok(Request::Copy { sources: src.clone(), dest: t.p("d"), conflict: Conflict::Overwrite, names: Names::Refuse, under: None });
        assert_eq!(t.read("d/f.txt"), "new");
        // undo: the copy goes, the old file comes back from the trash
        t.ok(Request::Undo(b));
        assert_eq!(t.read("d/f.txt"), "old");
    }

    #[test]
    fn trash_and_restore() {
        let t = setup();
        t.write("f.txt", "x");
        let b = t.ok(Request::Trash { paths: vec![t.p("f.txt")] });
        assert!(!t.p("f.txt").exists());
        t.ok(Request::Undo(b));
        assert_eq!(t.read("f.txt"), "x");
    }

    #[test]
    fn zip_checks_then_trashes_and_undo_brings_the_folder_back() {
        let t = setup();
        t.write("photos/2026/a.jpg", "jpeg bytes");
        t.write("photos/notes.txt", "notes notes notes");
        let b = t.ok(Request::Zip { folders: vec![t.p("photos")], keep: false });
        assert!(!t.p("photos").exists(), "the folder went to the trash");
        assert!(t.p("photos.zip").exists() && !t.p("photos.zip.part").exists());
        let mut z = zip::ZipArchive::new(fs::File::open(t.p("photos.zip")).unwrap()).unwrap();
        let mut s = String::new();
        std::io::Read::read_to_string(&mut z.by_name("photos/notes.txt").unwrap(), &mut s).unwrap();
        assert_eq!(s, "notes notes notes");
        drop(z);
        // undo: the folder back, the zip in the trash; redo: the other way again
        let u = t.ok(Request::Undo(b.clone()));
        assert_eq!(t.read("photos/2026/a.jpg"), "jpeg bytes");
        assert!(!t.p("photos.zip").exists());
        t.ok(Request::Redo(u));
        assert!(!t.p("photos").exists() && t.p("photos.zip").exists());
    }

    #[test]
    fn zip_refuses_files_a_taken_name_and_undo_over_a_changed_zip() {
        let t = setup();
        t.write("f.txt", "x");
        assert!(t.run(Request::Zip { folders: vec![t.p("f.txt")], keep: false }).1.is_some(), "only folders");
        t.write("p/a", "1");
        t.write("p.zip", "mine");
        assert!(t.run(Request::Zip { folders: vec![t.p("p")], keep: false }).1.is_some());
        assert_eq!(t.read("p.zip"), "mine", "not overwritten");
        assert!(t.p("p/a").exists(), "the folder stays");
        fs::remove_file(t.p("p.zip")).unwrap();
        let b = t.ok(Request::Zip { folders: vec![t.p("p")], keep: false });
        // the zip changed since: undo brings the folder back, then refuses to remove the
        // zip (nothing is lost)
        fs::write(t.p("p.zip"), "changed").unwrap();
        assert!(t.run(Request::Undo(b)).1.is_some());
        assert_eq!(t.read("p.zip"), "changed");
        assert_eq!(t.read("p/a"), "1");
    }

    #[test]
    fn delete_is_not_undoable() {
        let t = setup();
        t.write("f.txt", "x");
        let b = t.ok(Request::Delete { paths: vec![t.p("f.txt")] });
        assert!(!b.undoable());
        assert!(!t.p("f.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn chmod_undo_redo_and_never_through_links() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        let mode = |rel: &str| fs::symlink_metadata(t.p(rel)).unwrap().permissions().mode() & 0o7777;
        let set = |rel: &str, m: u32| fs::set_permissions(t.p(rel), fs::Permissions::from_mode(m)).unwrap();
        t.write("run.sh", "#!/bin/sh");
        t.write("notes.txt", "n");
        set("run.sh", 0o644);
        set("notes.txt", 0o644);
        std::os::unix::fs::symlink(t.p("notes.txt"), t.p("link")).unwrap();
        let req = |paths: &[&str], spec: &str, recursive| Request::Chmod { paths: paths.iter().map(|p| t.p(p)).collect(), spec: spec.into(), recursive };
        let b = t.ok(req(&["run.sh", "link"], "u+x", false));
        assert_eq!(mode("run.sh"), 0o744);
        assert_eq!(mode("notes.txt"), 0o644, "a link is left alone, its target too");
        assert!(matches!(&b.steps[..], [Step::Chmoded { from: 0o644, to: 0o744, .. }]));
        let u = t.ok(Request::Undo(b.clone()));
        assert_eq!(mode("run.sh"), 0o644);
        t.ok(Request::Redo(u));
        assert_eq!(mode("run.sh"), 0o744);
        // changed by someone else since: undo refuses
        set("run.sh", 0o700);
        let (_, e) = t.run(Request::Undo(b));
        assert!(e.unwrap().contains("changed meanwhile"));
        assert_eq!(mode("run.sh"), 0o700);
        // nothing to change: no step
        assert!(t.ok(req(&["notes.txt"], "644", false)).steps.is_empty());
        // a mistake: nothing happens
        assert!(t.run(req(&["notes.txt"], "u+q", false)).1.is_some());
    }

    #[cfg(unix)]
    #[test]
    fn chmod_r_with_x_and_a_folder_closed_last() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        let mode = |rel: &str| fs::symlink_metadata(t.p(rel)).unwrap().permissions().mode() & 0o7777;
        t.write("tree/a.txt", "a");
        t.write("tree/sub/b.sh", "b");
        fs::set_permissions(t.p("tree/a.txt"), fs::Permissions::from_mode(0o600)).unwrap();
        fs::set_permissions(t.p("tree/sub/b.sh"), fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(t.p("tree/sub"), fs::Permissions::from_mode(0o700)).unwrap();
        let b = t.ok(Request::Chmod { paths: vec![t.p("tree")], spec: "go+rX".into(), recursive: true });
        assert_eq!(mode("tree/a.txt") & 0o077, 0o044, "a file nobody runs: readable, not executable");
        assert_eq!(mode("tree/sub/b.sh") & 0o077, 0o055, "a script: runnable by all");
        assert_eq!(mode("tree/sub") & 0o077, 0o055, "folders: enterable");
        t.ok(Request::Undo(b));
        assert_eq!(mode("tree/sub"), 0o700);
        assert_eq!(mode("tree/a.txt"), 0o600);
        // taking your own way in away: the contents first, then the folder
        let b = t.ok(Request::Chmod { paths: vec![t.p("tree/sub")], spec: "u-x".into(), recursive: true });
        assert!(matches!(b.steps.last(), Some(Step::Chmoded { path, .. }) if path.ends_with("sub")), "the folder last");
        t.ok(Request::Undo(b));
        assert_eq!(mode("tree/sub"), 0o700);
        assert_eq!(mode("tree/sub/b.sh"), 0o700);
    }

    #[test]
    fn create_and_undo() {
        let t = setup();
        let b = t.ok(Request::Create { path: t.p("new"), dir: true });
        assert!(t.p("new").is_dir());
        t.ok(Request::Undo(b.clone()));
        assert!(!t.p("new").exists());
        // with content put into it since: goes to the trash, not lost
        let b = t.ok(Request::Create { path: t.p("new"), dir: true });
        t.write("new/inside.txt", "keep");
        t.ok(Request::Undo(b));
        assert!(!t.p("new").exists());
        assert!(fs::read_dir(&t.trash.dir).unwrap().count() == 1);
    }

    #[test]
    fn rename_swap() {
        let t = setup();
        t.write("a", "A");
        t.write("b", "B");
        let b = t.ok(Request::Rename { pairs: vec![(t.p("a"), t.p("b")), (t.p("b"), t.p("a"))] });
        assert_eq!(t.read("a"), "B");
        assert_eq!(t.read("b"), "A");
        t.ok(Request::Undo(b));
        assert_eq!(t.read("a"), "A");
    }

    #[test]
    fn rename_refuses_existing_and_duplicates() {
        let t = setup();
        t.write("a", "A");
        t.write("b", "B");
        t.write("c", "C");
        let (_, e) = t.run(Request::Rename { pairs: vec![(t.p("a"), t.p("c"))] });
        assert!(e.unwrap().contains("exists"));
        let (_, e) = t.run(Request::Rename { pairs: vec![(t.p("a"), t.p("x")), (t.p("b"), t.p("x"))] });
        assert!(e.unwrap().contains("two items"));
        assert_eq!(t.read("a"), "A");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_copied_as_links() {
        let t = setup();
        t.write("target/big.txt", "data");
        fs::create_dir(t.p("d")).unwrap();
        std::os::unix::fs::symlink(t.p("target"), t.p("link")).unwrap();
        t.ok(Request::Copy { sources: vec![t.p("link")], dest: t.p("d"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(fs::symlink_metadata(t.p("d/link")).unwrap().file_type().is_symlink());
    }

    #[test]
    fn journal_written() {
        let t = setup();
        t.write("f.txt", "x");
        t.ok(Request::Trash { paths: vec![t.p("f.txt")] });
        let j = fs::read_to_string(t.journal.path.as_ref().unwrap()).unwrap();
        let events: Vec<&str> = j.lines().map(|l| if l.contains("\"step\"") { "step" } else if l.contains("\"ok\"") { "ok" } else { "other" }).collect();
        // the step is journaled before its result
        let s = events.iter().position(|e| *e == "step").unwrap();
        let o = events.iter().position(|e| *e == "ok").unwrap();
        assert!(s < o);
    }

    #[test]
    fn save_is_checked_journaled_and_undoable() {
        let t = setup();
        let f = t.p("notes.md");
        // different lengths: the stamps differ even within one millisecond
        fs::write(&f, "old text\n").unwrap();
        let expect = Stamp::of(&f).unwrap();
        let b = t.ok(Request::Write { path: f.clone(), content: b"new\n".to_vec(), expect });
        assert_eq!(fs::read_to_string(&f).unwrap(), "new\n");
        assert!(matches!(&b.steps[..], [Step::Rewrote { .. }]));
        // undo: the old content back
        let u = t.ok(Request::Undo(b.clone()));
        assert_eq!(fs::read_to_string(&f).unwrap(), "old text\n");
        // redo
        t.ok(Request::Redo(u));
        assert_eq!(fs::read_to_string(&f).unwrap(), "new\n");
        // changed on disk since loading: refused, nothing written
        let (_, e) = t.run(Request::Write { path: f.clone(), content: b"other".to_vec(), expect });
        assert!(e.is_some_and(|e| e.contains("changed on disk")));
        assert_eq!(fs::read_to_string(&f).unwrap(), "new\n");
        // no temporary file left beside it
        assert_eq!(fs::read_dir(&t.root).unwrap().count(), 1);
    }

    #[test]
    fn undoing_a_save_refuses_when_changed_since() {
        let t = setup();
        let f = t.p("a.txt");
        fs::write(&f, "one").unwrap();
        let b = t.ok(Request::Write { path: f.clone(), content: b"two".to_vec(), expect: Stamp::of(&f).unwrap() });
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&f, "three!").unwrap();
        let (_, e) = t.run(Request::Undo(b));
        assert!(e.is_some_and(|e| e.contains("changed since it was saved")));
        assert_eq!(fs::read_to_string(&f).unwrap(), "three!");
    }

    #[test]
    fn undo_stack_persists() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("undo.json");
        let mut b = Batch::new("Move 1 item");
        b.steps.push(Step::Moved { from: "/a".into(), to: "/b".into() });
        save_undo(Some(&p), &[b]);
        let back = load_undo(Some(&p));
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].steps[0], Step::Moved { from: "/a".into(), to: "/b".into() });
    }

    #[test]
    fn progress_names_the_item_and_never_goes_back() {
        let t = setup();
        let big = "x".repeat(300_000);
        for i in 0..3 {
            for j in 0..40 {
                t.write(&format!("src/item{i}/f{j}.bin"), &big);
            }
        }
        fs::create_dir(t.p("out")).unwrap();
        let sources = (0..3).map(|i| t.p(&format!("src/item{i}"))).collect();
        let seen = t.run_reporting(Request::Copy { sources, dest: t.p("out"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        let mut last_done = 0;
        let mut started = false;
        for p in &seen {
            started |= !p.current.is_empty();
            assert!(!started || !p.current.is_empty(), "a report without the item's name");
            assert!(p.done >= last_done, "bytes done went back: {} after {}", p.done, last_done);
            last_done = p.done;
        }
        let names: Vec<&str> = seen.iter().map(|p| p.current.as_str()).collect();
        assert!(names.contains(&"item0") && names.contains(&"item2"));
    }

    #[test]
    fn what_requests_touch_and_which_are_quick() {
        let t = setup();
        t.write("a/x.txt", "x");
        fs::create_dir(t.p("b")).unwrap();
        let copy = Request::Copy { sources: vec![t.p("a/x.txt")], dest: t.p("b"), conflict: Conflict::Skip, names: Names::Refuse, under: None };
        assert_eq!(copy.touches(), Some(vec![t.p("a/x.txt"), t.p("b/x.txt")]));
        let in_b = Some(vec![t.p("b/other.txt")]);
        assert!(!overlap(&copy.touches(), &in_b), "another name in the same folder is free");
        assert!(overlap(&copy.touches(), &Some(vec![t.p("a")])), "the folder holding a source isn't");
        assert!(overlap(&copy.touches(), &Request::Undo(Batch::new("x")).touches()), "undo touches anything");
        assert!(Request::Move { sources: vec![t.p("a/x.txt")], dest: t.p("b"), conflict: Conflict::Skip, names: Names::Refuse, under: None }.quick());
        assert!(!copy.quick());
        assert!(!Request::Move { sources: vec![t.p("gone")], dest: t.p("b"), conflict: Conflict::Skip, names: Names::Refuse, under: None }.quick());
    }

    #[cfg(unix)]
    #[test]
    fn names_a_fat_drive_cant_hold_are_asked_about() {
        let t = setup();
        // a Mac folder's custom icon file ends in a carriage return; ':' FAT has no room for
        t.write("src/Icon\r", "icon");
        t.write("src/ok.txt", "fine");
        t.write("src/deep/a:b.txt", "colon");
        t.write("stick/.keep", "");
        crate::drives::TEST_FS.with(|f| *f.borrow_mut() = Some("exfat".into()));
        let copy = |names| Request::Copy { sources: vec![t.p("src")], dest: t.p("stick"), conflict: Conflict::Skip, names, under: None };
        // refused: nothing copied, the paths told (what can't be seen made visible)
        let (_, e) = t.run(copy(Names::Refuse));
        let bad = take_bad_names();
        assert!(e.as_ref().is_some_and(|e| e.contains("can't hold 2 names") && e.contains("Icon\\r")), "{e:?}");
        assert_eq!(bad.len(), 2);
        assert!(!t.p("stick/src").exists(), "nothing copied");
        // skipped: the rest copied, said in the note
        let b = t.ok(copy(Names::Skip));
        assert!(t.p("stick/src/ok.txt").exists() && !t.p("stick/src/Icon\r").exists() && !t.p("stick/src/deep/a:b.txt").exists());
        assert!(b.note.as_ref().is_some_and(|n| n.contains("2 items")), "{:?}", b.note);
        std::fs::remove_dir_all(t.p("stick/src")).unwrap();
        // replaced: with _, and a free name when that is taken
        t.write("src/Icon_", "taken");
        let b = t.ok(copy(Names::Replace));
        assert_eq!(std::fs::read_to_string(t.p("stick/src/Icon_")).unwrap(), "taken");
        assert_eq!(std::fs::read_to_string(t.p("stick/src/Icon_ (2)")).unwrap(), "icon");
        assert!(t.p("stick/src/deep/a_b.txt").exists());
        assert!(b.note.as_ref().is_some_and(|n| n.contains("with _")), "{:?}", b.note);
        // undone like any copy
        t.ok(Request::Undo(b));
        assert!(!t.p("stick/src").exists());
        // (a move to another drive refuses both: its copy is checked against the original
        // before that goes; one drive here, so a move is a rename and nothing to check)
        crate::drives::TEST_FS.with(|f| *f.borrow_mut() = None);
    }

    #[test]
    fn a_folder_is_copied_by_name_and_says_where_it_is() {
        let t = setup();
        for f in ["v/b/2.txt", "v/a/1.txt", "v/c.txt", "v/b/1.txt"] {
            t.write(f, "x");
        }
        fs::create_dir(t.p("out")).unwrap();
        let seen = t.run_reporting(Request::Copy { sources: vec![t.p("v")], dest: t.p("out"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        let mut within: Vec<PathBuf> = seen.iter().map(|p| p.within.clone()).filter(|w| !w.as_os_str().is_empty()).collect();
        within.dedup();
        // depth first, by name: what sorts before the file being copied is done
        assert_eq!(within, ["a/1.txt", "b/1.txt", "b/2.txt", "c.txt"].map(PathBuf::from));
    }

    #[test]
    fn a_big_copy_says_how_far_its_counting_got() {
        let t = setup();
        for i in 0..1200 {
            t.write(&format!("big/f{i:04}.txt"), "x");
        }
        fs::create_dir(t.p("out")).unwrap();
        let seen = t.run_reporting(Request::Copy { sources: vec![t.p("big")], dest: t.p("out"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
        assert!(seen.iter().any(|p| p.label.contains("counting… 1000 items")), "{:?}", seen.iter().map(|p| &p.label).take(3).collect::<Vec<_>>());
        assert!(t.p("out/big/f1199.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cant_be_written_is_refused_before_anything_is_counted() {
        use std::os::unix::fs::PermissionsExt;
        let t = setup();
        t.write("src/a.txt", "x");
        fs::create_dir(t.p("locked")).unwrap();
        fs::set_permissions(t.p("locked"), fs::Permissions::from_mode(0o555)).unwrap();
        // (root may write anywhere: nothing to see then)
        if crate::drives::cant_write(&t.p("locked")).is_some() {
            let (_, err) = t.run(Request::Copy { sources: vec![t.p("src")], dest: t.p("locked"), conflict: Conflict::Skip, names: Names::Refuse, under: None });
            assert!(err.as_deref().is_some_and(|e| e.contains("no permission to write")), "{err:?}");
        }
        fs::set_permissions(t.p("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        assert!(crate::drives::cant_write(&t.p("locked")).is_none());
    }

    #[test]
    fn items_from_several_folders_keep_their_folders() {
        let t = setup();
        for f in ["reviews/a 2001/rating.txt", "reviews/b 2002/rating.txt", "reviews/c/deep/rating.txt", "reviews/c/deep/other.txt"] {
            t.write(f, f);
        }
        let src: Vec<PathBuf> = ["reviews/a 2001/rating.txt", "reviews/b 2002/rating.txt", "reviews/c/deep/rating.txt"].map(|f| t.p(f)).to_vec();
        // from the folder holding the one they share: that one is made too
        assert_eq!(keep_from(&src), Some(t.root.clone()));
        assert_eq!(keep_from(&src[..1]), None, "one folder: nothing to keep");
        // a folder there already is used (and stays when undone)
        t.write("out/reviews/b 2002/notes.txt", "mine");
        let under = keep_from(&src);
        assert_eq!(clashes(&src, &t.p("out"), under.as_deref()), Vec::<PathBuf>::new());
        let b = t.ok(Request::Copy { sources: src.clone(), dest: t.p("out"), conflict: Conflict::Skip, names: Names::Refuse, under: under.clone() });
        for f in ["a 2001/rating.txt", "b 2002/rating.txt", "c/deep/rating.txt"] {
            assert_eq!(fs::read_to_string(t.p(&format!("out/reviews/{f}"))).unwrap(), format!("reviews/{f}"));
        }
        assert!(!t.p("out/reviews/c/deep/other.txt").exists(), "only what was selected");
        // copied again: clashes found where they go
        assert_eq!(clashes(&src, &t.p("out"), under.as_deref()).len(), 3);
        // undone: the copies and the folders made for them; what was there stays
        t.ok(Request::Undo(b));
        assert!(!t.p("out/reviews/a 2001").exists() && !t.p("out/reviews/c").exists());
        assert!(t.p("out/reviews/b 2002/notes.txt").exists());
        assert!(!t.p("out/reviews/b 2002/rating.txt").exists());
        // a move: the same places, the originals gone
        t.ok(Request::Move { sources: src.clone(), dest: t.p("out"), conflict: Conflict::Skip, names: Names::Refuse, under });
        assert!(t.p("out/reviews/c/deep/rating.txt").exists() && !t.p("reviews/c/deep/rating.txt").exists());
        assert!(t.p("reviews/c/deep/other.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_kept_folder_a_fat_drive_cant_name_is_asked_about() {
        let t = setup();
        t.write("r/what?/x.txt", "x");
        t.write("r/fine/y.txt", "y");
        t.write("stick/.keep", "");
        crate::drives::TEST_FS.with(|f| *f.borrow_mut() = Some("exfat".into()));
        let src = vec![t.p("r/what?/x.txt"), t.p("r/fine/y.txt")];
        let copy = |names| Request::Copy { sources: src.clone(), dest: t.p("stick"), conflict: Conflict::Skip, names, under: keep_from(&src) };
        let (_, e) = t.run(copy(Names::Refuse));
        assert_eq!(take_bad_names(), [t.p("r/what?")]);
        assert!(e.is_some() && !t.p("stick/r").exists());
        t.ok(copy(Names::Replace));
        assert!(t.p("stick/r/what_/x.txt").exists() && t.p("stick/r/fine/y.txt").exists());
        crate::drives::TEST_FS.with(|f| *f.borrow_mut() = None);
    }

    #[test]
    fn packing_says_which_item_and_where_in_it() {
        let t = setup();
        for f in ["a/z.txt", "a/b/1.txt", "c/2.txt"] {
            t.write(f, f);
        }
        let seen = t.run_reporting(Request::Pack { sources: vec![t.p("a"), t.p("c")], to: t.p("out.zip"), keep: true });
        let mut at: Vec<(String, PathBuf)> = seen.iter().filter(|p| !p.within.as_os_str().is_empty()).map(|p| (p.current.clone(), p.within.clone())).collect();
        at.dedup();
        // each item named as it's packed; inside, by name and depth first
        assert_eq!(at, [("a".into(), "b/1.txt".into()), ("a".into(), "z.txt".into()), ("c".into(), "2.txt".into())]);
        // zipping a folder too
        let seen = t.run_reporting(Request::Zip { folders: vec![t.p("c")], keep: true });
        assert!(seen.iter().any(|p| p.current == "c" && p.within == Path::new("2.txt")));
    }
}

