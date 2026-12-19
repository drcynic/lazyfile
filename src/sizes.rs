//! Folder sizes, computed in the background and cached.
//!
//! - The shown folder's subfolders are scanned in list order. Navigating elsewhere
//!   replaces the queue and cancels the running scan; subtrees finished so far are kept.
//! - Every folder's total is stored. A total confirmed in this session (and whose folder
//!   mtime hasn't changed) is reused for a while instead of rescanned.
//! - Totals loaded from disk are estimates and shown with `~`: a folder's mtime doesn't
//!   change when a file deep inside grows, so only a rescan confirms them.
//! - Folders scanned as roots (shown in a list, or focused) also get [`Stats`]: their
//!   files by extension and by size, collected on the same walk.
//! - Never follows symlinks, stays on one file system, counts hard links once, and
//!   skips network and pseudo file systems unless asked.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

/// A confirmed total is reused (not rescanned) for this long, if the folder's mtime is unchanged.
const REUSE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug)]
pub struct Node {
    pub bytes: u64,
    pub files: u64,
    mtime: i64,
    /// When this session's scan confirmed it; None: loaded from disk (an estimate).
    confirmed: Option<Instant>,
    /// What the folder holds, for folders scanned as roots.
    stats: Option<Box<Stats>>,
}

/// The files below a folder by extension and by size.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// extension ("" for none) → (files, bytes)
    pub exts: HashMap<String, (u64, u64)>,
    /// Files per size bucket (see `search::size_bucket`).
    pub sizes: [u64; crate::search::SIZE_BUCKETS],
    /// The same in four steps per bucket (see `search::size_fine`).
    pub fine: Vec<u64>,
}

impl Stats {
    pub(crate) fn add(&mut self, name: &str, bytes: u64) {
        let e = crate::search::extension(name);
        match self.exts.get_mut(e.as_ref()) {
            Some(c) => {
                c.0 += 1;
                c.1 += bytes;
            }
            None => {
                self.exts.insert(e.into_owned(), (1, bytes));
            }
        }
        self.sizes[crate::search::size_bucket(bytes)] += 1;
        self.fine.resize(crate::search::SIZE_FINE, 0);
        self.fine[crate::search::size_fine(bytes)] += 1;
    }

    fn merge(&mut self, o: &Stats) {
        for (k, (n, b)) in &o.exts {
            let c = self.exts.entry(k.clone()).or_default();
            c.0 += n;
            c.1 += b;
        }
        for (a, b) in self.sizes.iter_mut().zip(o.sizes) {
            *a += b;
        }
        self.fine.resize(crate::search::SIZE_FINE, 0);
        for (a, b) in self.fine.iter_mut().zip(&o.fine) {
            *a += b;
        }
    }

    /// Extensions by number of files, most first: (extension, files, bytes).
    pub fn sorted_exts(&self) -> Vec<(String, usize, u64)> {
        let mut v: Vec<(String, usize, u64)> = self.exts.iter().map(|(k, (n, b))| (k.clone(), *n as usize, *b)).collect();
        v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Size {
    Exact(u64),
    Estimate(u64),
    Scanning,
    Unknown,
}

#[derive(Default)]
struct State {
    nodes: HashMap<PathBuf, Node>,
    queue: Vec<PathBuf>,
    /// The root being scanned now.
    scanning: Option<PathBuf>,
    /// Folders asked for (shown in a list): these are saved.
    asked: HashSet<PathBuf>,
    /// What is known so far of folders waiting or being counted: at first the sum of
    /// their known subfolders, then the running total of the scan. Shown as an estimate.
    partial: HashMap<PathBuf, u64>,
    /// The indexes of drives that have one (config `index`).
    indexes: Vec<crate::index::Index>,
    /// Stats computed from an index, until the index changes.
    index_stats: HashMap<PathBuf, Stats>,
    /// Folders to count in full when nothing else waits (a drive being indexed); kept
    /// when navigating, resumed after being interrupted.
    background: Vec<PathBuf>,
    /// Folders asked to be counted in full, until done.
    background_wanted: HashSet<PathBuf>,
    /// Drives whose unfinished index is being filled in: folders it has, unchanged, are
    /// taken from it instead of read again (`:index_drive` counts afresh).
    resuming: HashSet<PathBuf>,
}

/// How far a drive's index is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IndexState {
    Complete,
    /// Not complete; being counted now (or waiting its turn).
    Filling,
    Unfinished,
}

pub struct Sizes {
    state: Arc<(Mutex<State>, Condvar)>,
    generation: Arc<AtomicU64>,
    cache_file: Option<PathBuf>,
    pub enabled: bool,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    path: PathBuf,
    bytes: u64,
    files: u64,
    mtime: i64,
}

fn dir_mtime(m: &std::fs::Metadata) -> i64 {
    m.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A folder's mtime, as `fs::metadata` gives it. On Windows the metadata of a folder
/// listing (`DirEntry::metadata`) comes from the parent's index, whose copy of a
/// subfolder's date can lag behind (NTFS updates it lazily): read the folder itself, or
/// a total checked against the direct date would be rescanned for nothing.
fn folder_mtime(path: &Path, listed: &std::fs::Metadata) -> i64 {
    if cfg!(windows)
        && let Ok(m) = std::fs::symlink_metadata(path)
    {
        return dir_mtime(&m);
    }
    dir_mtime(listed)
}

impl Sizes {
    pub fn default_cache() -> Option<PathBuf> {
        dirs::cache_dir().map(|d| d.join("lazyfile").join("sizes.json"))
    }

    /// Start the scanner. `done` is called when a folder's total is known.
    pub fn start(enabled: bool, scan_network: bool, cache_file: Option<PathBuf>, done: impl Fn() + Send + 'static) -> Sizes {
        let mut st = State::default();
        if let Some(saved) = cache_file.as_ref().and_then(|f| std::fs::read(f).ok()).and_then(|b| serde_json::from_slice::<Vec<Saved>>(&b).ok()) {
            for s in saved {
                st.asked.insert(s.path.clone());
                st.nodes.insert(s.path, Node { bytes: s.bytes, files: s.files, mtime: s.mtime, confirmed: None, stats: None });
            }
        }
        let state = Arc::new((Mutex::new(st), Condvar::new()));
        let generation = Arc::new(AtomicU64::new(0));
        if enabled {
            let (s, g) = (state.clone(), generation.clone());
            std::thread::Builder::new()
                .name("sizes".into())
                .spawn(move || scanner(s, g, scan_network, done))
                .expect("spawn size scanner");
        }
        Sizes { state, generation, cache_file, enabled }
    }

    /// Scan these folders next (replaces what was queued, cancels the running scan
    /// unless it is one of them).
    pub fn want(&self, dirs: Vec<PathBuf>) {
        if !self.enabled {
            return;
        }
        let (m, cv) = &*self.state;
        let mut st = m.lock().unwrap();
        let fresh = |p: &PathBuf, st: &State| {
            st.nodes.get(p).is_some_and(|n| n.confirmed.is_some_and(|c| c.elapsed() < REUSE) && std::fs::metadata(p).map(|m| dir_mtime(&m) == n.mtime).unwrap_or(false))
        };
        let queue: Vec<PathBuf> = dirs.into_iter().filter(|p| !fresh(p, &st)).collect();
        for p in &queue {
            st.asked.insert(p.clone());
        }
        let unknown: HashSet<&PathBuf> = queue.iter().filter(|p| !st.nodes.contains_key(*p)).collect();
        if !unknown.is_empty() {
            let mut sums: HashMap<PathBuf, u64> = HashMap::new();
            for (path, n) in &st.nodes {
                if let Some(parent) = path.parent().map(Path::to_path_buf)
                    && unknown.contains(&parent)
                {
                    *sums.entry(parent).or_default() += n.bytes;
                }
            }
            for (p, b) in sums {
                let v = st.partial.entry(p).or_default();
                *v = (*v).max(b);
            }
        }
        let keep_running = st.scanning.as_ref().is_some_and(|s| queue.contains(s));
        if !keep_running {
            self.generation.fetch_add(1, Ordering::Relaxed);
        }
        st.queue = queue;
        if let Some(s) = st.scanning.clone() {
            st.queue.retain(|p| *p != s);
        }
        cv.notify_all();
    }

    /// Forget a folder's total (something changed inside): the next `want` rescans it.
    pub fn invalidate(&self, p: &Path) {
        let (m, _) = &*self.state;
        let mut st = m.lock().unwrap();
        for a in p.ancestors() {
            if let Some(n) = st.nodes.get_mut(a) {
                n.confirmed = None;
            }
        }
    }

    pub fn get(&self, p: &Path) -> Size {
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        match st.nodes.get(p) {
            Some(n) if n.confirmed.is_some() => Size::Exact(n.bytes),
            _ if st.scanning.as_deref() == Some(p) || st.queue.iter().any(|q| q == p) => match st.nodes.get(p) {
                Some(n) => Size::Estimate(n.bytes),
                None => match st.partial.get(p) {
                    Some(&b) if b > 0 => Size::Estimate(b),
                    _ => Size::Scanning,
                },
            },
            Some(n) => Size::Estimate(n.bytes),
            None => Size::Unknown,
        }
    }

    /// What a folder holds, once a scan of it as a root collected it; on a drive with
    /// an index, from the index until then.
    pub fn stats(&self, p: &Path) -> Option<Stats> {
        let (m, _) = &*self.state;
        let mut st = m.lock().unwrap();
        if let Some(s) = st.nodes.get(p).and_then(|n| n.stats.as_deref()) {
            return Some(s.clone());
        }
        if let Some(s) = st.index_stats.get(p) {
            return Some(s.clone());
        }
        let ix = st.indexes.iter().find(|i| p.starts_with(&i.root))?;
        let s = ix.stats(ix.rel(p)?)?;
        st.index_stats.insert(p.to_path_buf(), s.clone());
        Some(s)
    }

    /// Use the index kept in `file` for the drive mounted at `root`: read in the
    /// background, its folder totals show at once as estimates; the scanner keeps it up
    /// to date from then on.
    pub fn attach_index(&self, root: PathBuf, file: PathBuf) {
        let state = self.state.clone();
        let enabled = self.enabled;
        std::thread::spawn(move || {
            let ix = crate::index::Index::load(&root, &file);
            let totals = ix.totals();
            let (m, _) = &*state;
            let mut st = m.lock().unwrap();
            if st.indexes.iter().any(|i| i.root == root) {
                return;
            }
            for (rel, (bytes, files)) in totals {
                let path = root.join(&rel);
                if st.nodes.get(&path).is_some_and(|n| n.confirmed.is_some()) {
                    continue;
                }
                let mtime = ix.dirs.get(&rel).map_or(0, |d| d.mtime);
                st.nodes.insert(path, Node { bytes, files, mtime, confirmed: None, stats: None });
            }
            // a count stopped before the end (lazyfile closed): carry on filling the gaps
            let unfinished = !ix.complete() && !ix.dirs.is_empty();
            st.indexes.push(ix);
            if unfinished && enabled {
                st.resuming.insert(root.clone());
                st.background_wanted.insert(root.clone());
                if !st.background.contains(&root) {
                    st.background.push(root);
                }
                state.1.notify_all();
            }
        });
    }

    /// How far the index of the drive holding `p` is (None: no index).
    pub fn index_state(&self, p: &Path) -> Option<(IndexState, Option<std::time::SystemTime>)> {
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        let ix = st.indexes.iter().find(|i| p.starts_with(&i.root))?;
        let state = if ix.complete() {
            IndexState::Complete
        } else if st.background.contains(&ix.root) || st.scanning.as_deref() == Some(ix.root.as_path()) {
            IndexState::Filling
        } else {
            IndexState::Unfinished
        };
        Some((state, ix.saved))
    }

    /// The drive at `root` went away: save its index and let go of it.
    pub fn detach_index(&self, root: &Path) {
        let (m, _) = &*self.state;
        let mut st = m.lock().unwrap();
        let Some(i) = st.indexes.iter().position(|i| i.root == root) else { return };
        let mut ix = st.indexes.remove(i);
        st.index_stats.retain(|p, _| !p.starts_with(root));
        drop(st);
        std::thread::spawn(move || {
            let _ = ix.save();
        });
    }

    /// What the drive's index knows below `root`, as search items (empty: no index).
    pub fn index_items(&self, root: &Path, hidden: bool, max: usize) -> Vec<crate::search::Item> {
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        st.indexes.iter().find(|i| root.starts_with(&i.root)).and_then(|i| Some(i.items(i.rel(root)?, hidden, max))).unwrap_or_default()
    }

    /// Count `root` in full in the background (after what's shown), resuming when
    /// navigating interrupts it: fills a drive's index.
    pub fn count_all(&self, root: &Path) {
        if !self.enabled {
            return;
        }
        let (m, cv) = &*self.state;
        let mut st = m.lock().unwrap();
        // asked for: counted afresh, nothing taken from the index
        st.resuming.remove(root);
        st.background_wanted.insert(root.to_path_buf());
        if !st.background.iter().any(|b| b == root) {
            st.background.push(root.to_path_buf());
        }
        cv.notify_all();
    }

    /// When the index a folder's estimate comes from was saved (None: not from an index,
    /// or confirmed by now).
    pub fn index_age(&self, p: &Path) -> Option<std::time::SystemTime> {
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        if st.nodes.get(p).is_some_and(|n| n.confirmed.is_some()) {
            return None;
        }
        st.indexes.iter().find(|i| p.starts_with(&i.root)).and_then(|i| i.saved)
    }

    /// Collect a folder's stats soon (the focused folder): scanned before the queue,
    /// without cancelling the running scan.
    pub fn want_stats(&self, p: &Path) {
        if !self.enabled {
            return;
        }
        let (m, cv) = &*self.state;
        let mut st = m.lock().unwrap();
        if st.nodes.get(p).is_some_and(|n| n.stats.is_some()) || st.scanning.as_deref() == Some(p) {
            return;
        }
        st.queue.retain(|q| q != p);
        st.queue.insert(0, p.to_path_buf());
        st.asked.insert(p.to_path_buf());
        cv.notify_all();
    }

    pub fn files(&self, p: &Path) -> Option<u64> {
        let (m, _) = &*self.state;
        m.lock().unwrap().nodes.get(p).map(|n| n.files)
    }

    pub fn busy(&self) -> bool {
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        st.scanning.is_some() || !st.queue.is_empty() || !st.background.is_empty()
    }

    /// Save the totals of folders that were shown (at most 20 000).
    pub fn save(&self) {
        {
            let (m, _) = &*self.state;
            for ix in &mut m.lock().unwrap().indexes {
                let _ = ix.save();
            }
        }
        let Some(f) = &self.cache_file else { return };
        let (m, _) = &*self.state;
        let st = m.lock().unwrap();
        let saved: Vec<Saved> = st
            .asked
            .iter()
            .filter_map(|p| st.nodes.get(p).map(|n| Saved { path: p.clone(), bytes: n.bytes, files: n.files, mtime: n.mtime }))
            .take(20_000)
            .collect();
        drop(st);
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(b) = serde_json::to_vec(&saved) {
            let tmp = f.with_extension("json.tmp");
            if std::fs::write(&tmp, b).is_ok() {
                let _ = std::fs::rename(tmp, f);
            }
        }
    }
}

fn scanner(state: Arc<(Mutex<State>, Condvar)>, generation: Arc<AtomicU64>, scan_network: bool, done: impl Fn()) {
    loop {
        let (root, my_gen) = {
            let (m, cv) = &*state;
            let mut st = m.lock().unwrap();
            st.scanning = None;
            while st.queue.is_empty() && st.background.is_empty() {
                st = cv.wait(st).unwrap();
            }
            let root = if st.queue.is_empty() { st.background.remove(0) } else { st.queue.remove(0) };
            st.scanning = Some(root.clone());
            (root, generation.load(Ordering::Relaxed))
        };
        // read again for every folder: drives and phones come and go while lazyfile runs
        // (read once, a share mounted later passed for local, a phone for remote)
        if !scan_network && Mounts::read().is_remote(&root) {
            continue;
        }
        let Ok(meta) = std::fs::symlink_metadata(&root) else { continue };
        let mut seen = HashSet::new();
        let (index, resume) = {
            let st = state.0.lock().unwrap();
            (st.indexes.iter().find(|i| root.starts_with(&i.root)).map(|i| i.attached), st.resuming.contains(&root))
        };
        let mut ctx = Scan { state: &state, generation: &generation, my_gen, dev: dev_of(&meta), seen: &mut seen, index, resume };
        let mut stats = Stats::default();
        let finished = ctx.dir(&root, &meta, Some(&mut stats), true).is_some();
        let mut st = state.0.lock().unwrap();
        if finished {
            st.background.retain(|b| *b != root);
            st.background_wanted.remove(&root);
            st.resuming.remove(&root);
            drop(st);
            done();
        } else if st.background_wanted.contains(&root) && !st.background.contains(&root) {
            // interrupted by navigating: later, from where it got (what's indexed is kept)
            st.background.push(root);
        }
    }
}

struct Scan<'a> {
    state: &'a (Mutex<State>, Condvar),
    generation: &'a AtomicU64,
    my_gen: u64,
    dev: u64,
    seen: &'a mut HashSet<(u64, u64)>,
    /// The folders read go into a drive's index (attached then: totals confirmed before
    /// aren't reused, they never went into the index).
    index: Option<Instant>,
    /// Filling in an unfinished index: folders in it, unchanged, aren't read again.
    resume: bool,
}

impl Scan<'_> {
    /// Total of one folder (bytes, files); None when cancelled. With `stats`, its files
    /// are also counted by extension and size; `root` stores them with the folder.
    fn dir(&mut self, path: &Path, meta: &std::fs::Metadata, mut stats: Option<&mut Stats>, root: bool) -> Option<(u64, u64)> {
        if self.generation.load(Ordering::Relaxed) != self.my_gen {
            return None;
        }
        let mtime = folder_mtime(path, meta);
        {
            let st = self.state.0.lock().unwrap();
            // a fresh total is reused; when stats are wanted, only if it has them
            if let Some(n) = st.nodes.get(path)
                && n.mtime == mtime
                && n.confirmed.is_some_and(|c| c.elapsed() < REUSE && self.index.is_none_or(|a| c > a))
                && (stats.is_none() || n.stats.is_some())
            {
                if let (Some(acc), Some(own)) = (stats.as_deref_mut(), n.stats.as_deref()) {
                    acc.merge(own);
                }
                return Some((n.bytes, n.files));
            }
            // filling in an index: a folder it has (so all below it), unchanged, is taken
            // from it; only the gaps are read
            if self.resume
                && !root
                && let Some(n) = st.nodes.get(path).filter(|n| n.confirmed.is_none() && n.mtime == mtime)
                && let Some(ix) = st.indexes.iter().find(|i| path.starts_with(&i.root))
                && ix.rel(path).is_some_and(|r| ix.has(r, mtime))
            {
                if let Some(acc) = stats.as_deref_mut()
                    && let Some(own) = ix.rel(path).and_then(|r| ix.stats(r))
                {
                    acc.merge(&own);
                }
                return Some((n.bytes, n.files));
            }
        }
        let (mut bytes, mut files) = (0u64, 0u64);
        let mut entry = crate::index::Dir { mtime, ..Default::default() };
        if let Ok(rd) = std::fs::read_dir(path) {
            for e in rd.flatten() {
                let Ok(m) = e.metadata() else { continue }; // lstat: links aren't followed
                if m.file_type().is_symlink() {
                    continue;
                }
                if m.is_dir() {
                    if dev_of(&m) != self.dev {
                        continue; // another file system
                    }
                    let (b, f) = self.dir(&e.path(), &m, stats.as_deref_mut(), false)?;
                    bytes += b;
                    files += f;
                    if self.index.is_some() {
                        entry.subdirs.push(e.file_name().to_string_lossy().into_owned());
                    }
                    if root {
                        let mut st = self.state.0.lock().unwrap();
                        let v = st.partial.entry(path.to_path_buf()).or_default();
                        *v = (*v).max(bytes);
                    }
                } else {
                    if self.index.is_some() {
                        entry.files.push(crate::index::FileRec { name: e.file_name().to_string_lossy().into_owned(), size: m.len(), mtime: dir_mtime(&m) });
                    }
                    if let Some(key) = hard_link_key(&m)
                        && !self.seen.insert(key)
                    {
                        continue;
                    }
                    bytes += m.len();
                    files += 1;
                    if let Some(s) = stats.as_deref_mut() {
                        s.add(&e.file_name().to_string_lossy(), m.len());
                    }
                }
            }
        }
        let own = if root { stats.map(|s| Box::new(s.clone())) } else { None };
        let mut st = self.state.0.lock().unwrap();
        st.partial.remove(path);
        if self.index.is_some()
            && let Some(ix) = st.indexes.iter_mut().find(|i| path.starts_with(&i.root))
        {
            let rel = path.strip_prefix(&ix.root).unwrap_or(path).to_path_buf();
            ix.update(&rel, entry);
            st.index_stats.retain(|p, _| !path.starts_with(p));
        }
        st.nodes.insert(path.to_path_buf(), Node { bytes, files, mtime, confirmed: Some(Instant::now()), stats: own });
        Some((bytes, files))
    }
}

#[cfg(unix)]
fn dev_of(m: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.dev()
}

#[cfg(not(unix))]
fn dev_of(_m: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(unix)]
fn hard_link_key(m: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    (m.nlink() > 1).then(|| (m.dev(), m.ino()))
}

#[cfg(not(unix))]
fn hard_link_key(_m: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// On a network or FUSE mount (or a Windows share): not read in the background.
pub fn is_remote(p: &Path) -> bool {
    p.to_string_lossy().starts_with(r"\\") || Mounts::read().is_remote(p)
}

/// Mount points and their file system types (Linux: /proc/mounts).
struct Mounts(Vec<(PathBuf, String)>);

impl Mounts {
    fn read() -> Mounts {
        let text = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let mut v: Vec<(PathBuf, String)> = text
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let _dev = it.next()?;
                let mp = it.next()?.replace("\\040", " ");
                let ty = it.next()?.to_string();
                Some((PathBuf::from(mp), ty))
            })
            .collect();
        // longest mount point first
        v.sort_by_key(|(p, _)| std::cmp::Reverse(p.as_os_str().len()));
        Mounts(v)
    }

    fn is_remote(&self, p: &Path) -> bool {
        let Some((_, ty)) = self.0.iter().find(|(mp, _)| p.starts_with(mp)) else { return false };
        const SKIP: [&str; 14] = ["nfs", "nfs4", "cifs", "smb3", "smbfs", "sshfs", "fuse.sshfs", "fuse.rclone", "9p", "proc", "sysfs", "devtmpfs", "afs", "davfs"];
        // phones over USB (ifuse) are local, like a stick: counted
        SKIP.contains(&ty.as_str()) || ty.starts_with("fuse.") && ty != "fuse.portal" && ty != crate::phones::FS
    }
}

/// "~1.2G" / "1.2G" / "…" for the size column.
pub fn label(s: Size) -> String {
    match s {
        Size::Exact(b) => crate::listing::human_size(b),
        Size::Estimate(b) => format!("~{}", crate::listing::human_size(b)),
        Size::Scanning => "…".into(),
        Size::Unknown => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_are_counted_network_mounts_not() {
        let m = Mounts(vec![(PathBuf::from("/run/user/1000/lazyfile/phones/Phone"), "fuse.ifuse".to_string()), (PathBuf::from("/mnt/share"), "cifs".to_string()), (PathBuf::from("/mnt/cloud"), "fuse.rclone".to_string())]);
        assert!(!m.is_remote(Path::new("/run/user/1000/lazyfile/phones/Phone/DCIM")));
        assert!(m.is_remote(Path::new("/mnt/share/x")) && m.is_remote(Path::new("/mnt/cloud")));
    }

    fn wait(s: &Sizes, p: &Path) -> Size {
        let t = Instant::now();
        loop {
            let v = s.get(p);
            if matches!(v, Size::Exact(_)) || t.elapsed() > Duration::from_secs(5) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_drive_index_gives_sizes_and_stats_at_once_in_the_next_session() {
        let d = tempfile::tempdir().unwrap();
        let drive = d.path().join("drive");
        std::fs::create_dir_all(drive.join("photos/2026")).unwrap();
        std::fs::write(drive.join("photos/2026/a.jpg"), vec![0u8; 3000]).unwrap();
        std::fs::write(drive.join("photos/b.txt"), vec![0u8; 10]).unwrap();
        let file = d.path().join("index/some-uuid.gz");
        let until = |f: &dyn Fn() -> bool| {
            let t = Instant::now();
            while !f() && t.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        // first session: the scanner fills the index as it reads
        let s = Sizes::start(true, false, None, || {});
        s.attach_index(drive.clone(), file.clone());
        until(&|| s.state.0.lock().unwrap().indexes.len() == 1);
        s.want(vec![drive.join("photos")]);
        assert_eq!(wait(&s, &drive.join("photos")), Size::Exact(3010));
        s.detach_index(&drive);
        until(&|| file.exists());
        // next session, nothing scanned: the index's totals as estimates, its stats, its age
        let s2 = Sizes::start(false, false, None, || {});
        s2.attach_index(drive.clone(), file.clone());
        until(&|| s2.state.0.lock().unwrap().indexes.len() == 1);
        assert_eq!(s2.get(&drive.join("photos")), Size::Estimate(3010));
        assert_eq!(s2.get(&drive.join("photos/2026")), Size::Estimate(3000));
        assert_eq!(s2.files(&drive.join("photos")), Some(2));
        let st = s2.stats(&drive.join("photos")).expect("stats from the index");
        assert_eq!(st.sizes.iter().sum::<u64>(), 2);
        assert!(s2.index_age(&drive.join("photos")).is_some());
        assert!(s2.index_age(&d.path().join("elsewhere")).is_none());
        // a third session, with a file gone: the scan corrects the index
        std::fs::remove_dir_all(drive.join("photos/2026")).unwrap();
        let s3 = Sizes::start(true, false, None, || {});
        s3.attach_index(drive.clone(), file.clone());
        until(&|| s3.state.0.lock().unwrap().indexes.len() == 1);
        s3.want(vec![drive.join("photos")]);
        assert_eq!(wait(&s3, &drive.join("photos")), Size::Exact(10));
        assert!(s3.index_age(&drive.join("photos")).is_none(), "confirmed: no longer from the index");
        let st = s3.state.0.lock().unwrap();
        assert!(!st.indexes[0].dirs.contains_key(Path::new("photos/2026")), "the gone folder left the index");
    }

    #[test]
    fn counting_a_drive_in_full_fills_its_index_even_with_folders_counted_before() {
        let d = tempfile::tempdir().unwrap();
        let drive = d.path().join("drive");
        std::fs::create_dir_all(drive.join("a/deep")).unwrap();
        std::fs::create_dir_all(drive.join("b")).unwrap();
        std::fs::write(drive.join("a/deep/x"), vec![0u8; 100]).unwrap();
        std::fs::write(drive.join("b/y"), vec![0u8; 10]).unwrap();
        let s = Sizes::start(true, false, None, || {});
        // counted before there was an index
        s.want(vec![drive.join("a")]);
        assert_eq!(wait(&s, &drive.join("a")), Size::Exact(100));
        s.attach_index(drive.clone(), d.path().join("ix.gz"));
        let t = Instant::now();
        while s.state.0.lock().unwrap().indexes.is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        s.count_all(&drive);
        assert_eq!(wait(&s, &drive), Size::Exact(110));
        let st = s.state.0.lock().unwrap();
        for rel in ["", "a", "a/deep", "b"] {
            assert!(st.indexes[0].dirs.contains_key(Path::new(rel)), "{rel:?} in the index");
        }
        assert!(st.background.is_empty() && st.background_wanted.is_empty());
    }

    #[test]
    fn an_unfinished_index_is_filled_in_without_reading_what_it_has() {
        let d = tempfile::tempdir().unwrap();
        let drive = d.path().join("drive");
        let file = d.path().join("ix.gz");
        std::fs::create_dir_all(drive.join("a/deep")).unwrap();
        std::fs::create_dir_all(drive.join("b")).unwrap();
        std::fs::write(drive.join("a/deep/x.jpg"), vec![0u8; 100]).unwrap();
        std::fs::write(drive.join("b/y.txt"), vec![0u8; 10]).unwrap();
        // the last session: a count stopped inside b (b and the top never went in)
        let mut ix = crate::index::Index::load(&drive, &file);
        for (rel, mtime) in [("a/deep", &drive.join("a/deep")), ("a", &drive.join("a"))] {
            let m = std::fs::metadata(mtime).unwrap();
            let mut dir = crate::index::Dir { mtime: dir_mtime(&m), ..Default::default() };
            if rel == "a/deep" {
                dir.files.push(crate::index::FileRec { name: "x.jpg".into(), size: 100, mtime: 0 });
            }
            ix.update(Path::new(rel), dir);
        }
        assert!(!ix.complete());
        ix.save().unwrap();
        // since then x grew, but its folder's date didn't change: the index's 100 stays
        std::fs::write(drive.join("a/deep/x.jpg"), vec![0u8; 200]).unwrap();
        let s = Sizes::start(true, false, None, || {});
        s.attach_index(drive.clone(), file.clone());
        let t = Instant::now();
        while s.state.0.lock().unwrap().indexes.is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        // charts for the unfinished top at once, from what the index has
        assert!(s.stats(&drive).is_some_and(|st| st.exts.contains_key("jpg")));
        // it carries on by itself: only b is read
        assert_eq!(wait(&s, &drive), Size::Exact(110), "a from the index, b read");
        assert_eq!(s.index_state(&drive).map(|x| x.0), Some(IndexState::Complete));
        {
            let st = s.state.0.lock().unwrap();
            assert!(st.indexes[0].dirs.contains_key(Path::new("b")) && st.resuming.is_empty());
        }
    }

    #[test]
    fn a_waiting_parent_shows_the_sum_of_its_known_subfolders() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        // no scanner thread: the parent stays queued
        let mut s = Sizes::start(false, false, None, || {});
        s.enabled = true;
        {
            let (m, _) = &*s.state;
            let mut st = m.lock().unwrap();
            for (name, bytes) in [("a", 1000), ("b", 500)] {
                st.nodes.insert(root.join(name), Node { bytes, files: 1, mtime: 0, confirmed: Some(Instant::now()), stats: None });
            }
            st.nodes.insert(root.join("a/deep"), Node { bytes: 7, files: 1, mtime: 0, confirmed: None, stats: None });
        }
        assert_eq!(s.get(&root), Size::Unknown);
        s.want(vec![root.clone()]);
        assert_eq!(s.get(&root), Size::Estimate(1500), "direct subfolders only");
        assert_eq!(label(s.get(&root)), "~1.5k");
        // nothing known: the scanning mark
        s.want(vec![d.path().join("other")]);
        assert_eq!(s.get(&d.path().join("other")), Size::Scanning);
    }

    #[test]
    fn a_parent_reuses_the_totals_of_subfolders_scanned_before() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/b/one"), vec![0u8; 1000]).unwrap();
        let s = Sizes::start(true, false, None, || {});
        s.want(vec![root.join("a")]);
        assert_eq!(wait(&s, &root.join("a")), Size::Exact(1000));
        // a file deep inside: a/b's date changes, a's doesn't
        std::fs::write(root.join("a/b/two"), vec![0u8; 500]).unwrap();
        s.want(vec![root.clone()]);
        assert_eq!(wait(&s, &root), Size::Exact(1000), "a's total reused, not rescanned");
    }

    #[test]
    fn totals_and_cache() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("a/one"), vec![0u8; 1000]).unwrap();
        std::fs::write(root.join("a/b/two"), vec![0u8; 500]).unwrap();
        let cache = d.path().join("sizes.json");
        let s = Sizes::start(true, false, Some(cache.clone()), || {});
        s.want(vec![root.join("a")]);
        assert_eq!(wait(&s, &root.join("a")), Size::Exact(1500));
        // subfolders are known too
        assert_eq!(s.get(&root.join("a/b")), Size::Exact(500));
        assert_eq!(s.files(&root.join("a")), Some(2));
        // the root has stats; a folder whose total came along has none until asked
        let st = s.stats(&root.join("a")).expect("stats of a root");
        assert_eq!(st.exts.get("").copied(), Some((2, 1500)));
        assert_eq!(st.sizes[crate::search::size_bucket(1000)], 1);
        assert!(s.stats(&root.join("a/b")).is_none());
        s.want_stats(&root.join("a/b"));
        let t = Instant::now();
        while s.stats(&root.join("a/b")).is_none() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.stats(&root.join("a/b")).unwrap().sizes.iter().sum::<u64>(), 1);
        s.save();
        // a new session: an estimate until rescanned
        let s2 = Sizes::start(false, false, Some(cache), || {});
        assert_eq!(s2.get(&root.join("a")), Size::Estimate(1500));
        assert_eq!(label(s2.get(&root.join("a"))), "~1.5k");
    }

    #[cfg(unix)]
    #[test]
    fn links_not_followed_hardlinks_once() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("r");
        std::fs::create_dir_all(root.join("x")).unwrap();
        std::fs::write(root.join("x/f"), vec![0u8; 100]).unwrap();
        std::fs::hard_link(root.join("x/f"), root.join("x/g")).unwrap();
        std::fs::create_dir(d.path().join("big")).unwrap();
        std::fs::write(d.path().join("big/huge"), vec![0u8; 10_000]).unwrap();
        std::os::unix::fs::symlink(d.path().join("big"), root.join("x/link")).unwrap();
        let s = Sizes::start(true, false, None, || {});
        s.want(vec![root.join("x")]);
        assert_eq!(wait(&s, &root.join("x")), Size::Exact(100));
    }

    #[test]
    fn invalidate_makes_estimate() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        std::fs::create_dir(&a).unwrap();
        std::fs::write(a.join("f"), "12345").unwrap();
        let s = Sizes::start(true, false, None, || {});
        s.want(vec![a.clone()]);
        assert_eq!(wait(&s, &a), Size::Exact(5));
        s.invalidate(&a.join("f"));
        assert_eq!(s.get(&a), Size::Estimate(5));
        s.want(vec![a.clone()]);
        assert_eq!(wait(&s, &a), Size::Exact(5));
    }
}
