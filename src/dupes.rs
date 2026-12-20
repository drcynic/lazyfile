//! The duplicate index: files lazyfile has seen, with their size, date and hashes, to say
//! when the same content is in another folder (`agentic/plans/duplicates.md`).
//!
//! - Staged: the size first (most files have no other of their size), then a quick hash of
//!   the first and last 64 KB, then a full hash (xxh3-128) only where those match.
//! - An entry is stale when the file's size or date changed: hashed again.
//! - Kept as text in the state folder; local only. Symlinks and empty files are never
//!   indexed, and a file is never its own copy (the same path, or a hard link to it).
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const HEADER: &str = "#lazyfile-hashes 1";
/// What the quick hash reads at each end.
const QUICK: u64 = 64 * 1024;
/// The most files kept (the oldest seen go first).
pub const CAP: usize = 500_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub size: u64,
    /// The modification time, nanoseconds since 1970.
    pub mtime: u128,
    pub quick: Option<u64>,
    pub full: Option<u128>,
    /// When it was last seen (an order for the cap).
    pub seen: u64,
}

#[derive(Debug, Default)]
pub struct HashIndex {
    pub files: HashMap<PathBuf, Entry>,
    /// The paths of each size (the first stage).
    by_size: HashMap<u64, Vec<PathBuf>>,
    pub dirty: bool,
    seen: u64,
}

/// A file's size and modification time (None: not a regular file, a symlink, empty, gone).
fn stat(path: &Path) -> Option<(u64, u128)> {
    let m = std::fs::symlink_metadata(path).ok()?;
    if !m.file_type().is_file() || m.len() == 0 {
        return None;
    }
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    Some((m.len(), t))
}

/// The first and last 64 KB (all of a smaller file), with the size.
pub fn quick_hash(path: &Path, size: u64) -> Option<u64> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    h.update(&size.to_le_bytes());
    let mut buf = vec![0u8; QUICK.min(size) as usize];
    f.read_exact(&mut buf).ok()?;
    h.update(&buf);
    if size > QUICK {
        let tail = QUICK.min(size - QUICK);
        f.seek(SeekFrom::Start(size - tail)).ok()?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf).ok()?;
        h.update(&buf);
    }
    Some(h.digest())
}

/// All of the file's bytes (xxh3-128).
pub fn full_hash(path: &Path) -> Option<u128> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return Some(h.digest128()),
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// Two paths for one file: the same path, or a hard link (never a copy).
fn same_file(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(x), Ok(y)) = (std::fs::metadata(a), std::fs::metadata(b)) {
            return x.dev() == y.dev() && x.ino() == y.ino();
        }
    }
    #[cfg(not(unix))]
    {
        // (Windows: the same path in another spelling; hard links there are rare)
        if let (Ok(x), Ok(y)) = (a.canonicalize(), b.canonicalize()) {
            return x == y;
        }
    }
    false
}

impl HashIndex {
    /// The default file, in the state folder.
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("hashes.txt"))
    }

    fn insert(&mut self, path: PathBuf, e: Entry) {
        if let Some(old) = self.files.get(&path)
            && old.size != e.size
            && let Some(v) = self.by_size.get_mut(&old.size)
        {
            v.retain(|p| *p != path);
        }
        let v = self.by_size.entry(e.size).or_default();
        if !v.contains(&path) {
            v.push(path.clone());
        }
        self.files.insert(path, e);
        self.dirty = true;
    }

    /// Forget `path` (gone, or no longer a file).
    pub fn remove(&mut self, path: &Path) {
        if let Some(e) = self.files.remove(path) {
            if let Some(v) = self.by_size.get_mut(&e.size) {
                v.retain(|p| p != path);
            }
            self.dirty = true;
        }
    }

    /// `path` seen now: its entry made or brought up to date (size, date, quick hash; the
    /// full hash kept while the file is unchanged). False when it isn't indexed.
    pub fn record(&mut self, path: &Path) -> bool {
        let Some((size, mtime)) = stat(path) else {
            self.remove(path);
            return false;
        };
        self.seen += 1;
        let seen = self.seen;
        if let Some(e) = self.files.get_mut(path)
            && e.size == size
            && e.mtime == mtime
            && e.quick.is_some()
        {
            e.seen = seen;
            return true;
        }
        let quick = quick_hash(path, size);
        self.insert(path.to_path_buf(), Entry { size, mtime, quick, full: None, seen });
        self.cap();
        true
    }

    /// Which of `source` have their content nowhere in `target`: a size no target file has
    /// is missing without reading anything; the same size and date (two seconds apart at
    /// most: FAT keeps no finer) counts as there, not read either (renaming and copying
    /// keep the date); otherwise the hashes decide. Returns how many matched by size and
    /// date, and the missing ones in `source`'s order.
    pub fn missing(&mut self, source: &[PathBuf], target: &[PathBuf]) -> (usize, Vec<PathBuf>) {
        let mut by_size: HashMap<u64, Vec<(PathBuf, u128)>> = HashMap::new();
        for p in target {
            if let Some((size, mtime)) = stat(p) {
                by_size.entry(size).or_default().push((p.clone(), mtime));
            }
        }
        let (mut probable, mut missing) = (0, Vec::new());
        for p in source {
            let Some((size, mtime)) = stat(p) else { continue };
            let Some(candidates) = by_size.get(&size) else {
                missing.push(p.clone());
                continue;
            };
            if candidates.iter().any(|(_, t)| t.abs_diff(mtime) <= 2_000_000_000) {
                probable += 1;
                continue;
            }
            // the same size, another date: the content decides (quick hash, then all of it)
            let found = self.record(p)
                && candidates.iter().any(|(c, _)| {
                    self.record(c)
                        && self.files.get(p).map(|e| e.quick) == self.files.get(c).map(|e| e.quick)
                        && self.full(p).is_some()
                        && self.full(p) == self.full(c)
                });
            if !found {
                missing.push(p.clone());
            }
        }
        (probable, missing)
    }

    /// The full hash of an indexed file, computed once (None: unreadable or changed since).
    fn full(&mut self, path: &Path) -> Option<u128> {
        let e = self.files.get(path)?;
        if let Some(h) = e.full {
            return Some(h);
        }
        // changed since it was recorded: recorded again, then hashed
        if stat(path) != Some((e.size, e.mtime)) {
            self.record(path);
        }
        let h = full_hash(path)?;
        if let Some(e) = self.files.get_mut(path) {
            e.full = Some(h);
            self.dirty = true;
        }
        Some(h)
    }

    /// The other files with the same content as `path` (recorded first): same size, same
    /// quick hash, then the same full hash. Files gone or changed since are dropped or
    /// hashed again; hard links and the file itself never count.
    pub fn copies_of(&mut self, path: &Path) -> Vec<PathBuf> {
        if !self.record(path) {
            return Vec::new();
        }
        let Some(me) = self.files.get(path).cloned() else { return Vec::new() };
        let candidates: Vec<PathBuf> = self.by_size.get(&me.size).map(|v| v.iter().filter(|p| *p != path).cloned().collect()).unwrap_or_default();
        let mut out = Vec::new();
        for c in candidates {
            // still there and unchanged? (else recorded again, or dropped)
            if !self.record(&c) {
                continue;
            }
            let Some(e) = self.files.get(&c) else { continue };
            if e.size != me.size || e.quick != me.quick || me.quick.is_none() {
                continue;
            }
            if same_file(path, &c) {
                continue;
            }
            let (Some(a), Some(b)) = (self.full(path), self.full(&c)) else { continue };
            if a == b {
                out.push(c);
            }
        }
        out.sort();
        out
    }

    /// Groups of files with the same content among `paths` (recorded first), each group
    /// sorted, the groups by their first path; only groups of two or more.
    pub fn groups(&mut self, paths: &[PathBuf]) -> Vec<Vec<PathBuf>> {
        // sizes first (no reading): only files that share theirs are hashed
        let mut by_size: BTreeMap<u64, Vec<PathBuf>> = BTreeMap::new();
        for p in paths {
            if let Some((size, _)) = stat(p) {
                by_size.entry(size).or_default().push(p.clone());
            }
        }
        let mut out = Vec::new();
        for (_, same_size) in by_size.into_iter().filter(|(_, v)| v.len() > 1) {
            let same_size: Vec<PathBuf> = same_size.into_iter().filter(|p| self.record(p)).collect();
            let mut by_quick: HashMap<u64, Vec<PathBuf>> = HashMap::new();
            for p in same_size {
                if let Some(q) = self.files.get(&p).and_then(|e| e.quick) {
                    by_quick.entry(q).or_default().push(p);
                }
            }
            for (_, v) in by_quick.into_iter().filter(|(_, v)| v.len() > 1) {
                let mut by_full: HashMap<u128, Vec<PathBuf>> = HashMap::new();
                for p in v {
                    if let Some(h) = self.full(&p) {
                        by_full.entry(h).or_default().push(p);
                    }
                }
                for (_, mut g) in by_full.into_iter() {
                    // hard links to one file are one
                    g.sort();
                    let mut kept: Vec<PathBuf> = Vec::new();
                    for p in g {
                        if !kept.iter().any(|k| same_file(k, &p)) {
                            kept.push(p);
                        }
                    }
                    if kept.len() > 1 {
                        out.push(kept);
                    }
                }
            }
        }
        out.sort();
        out
    }

    /// At most [`CAP`] files: the ones seen longest ago go.
    fn cap(&mut self) {
        if self.files.len() <= CAP {
            return;
        }
        let mut v: Vec<(u64, PathBuf)> = self.files.iter().map(|(p, e)| (e.seen, p.clone())).collect();
        v.sort();
        for (_, p) in v.into_iter().take(self.files.len() - CAP * 9 / 10) {
            self.remove(&p);
        }
    }

    /// Read from `file`; a missing or broken file is an empty index.
    pub fn load(file: &Path) -> HashIndex {
        let mut ix = HashIndex::default();
        let Ok(f) = std::fs::File::open(file) else { return ix };
        let mut lines = BufReader::new(f).lines().map_while(Result::ok);
        if lines.next().as_deref() != Some(HEADER) {
            return ix;
        }
        for l in lines {
            let mut it = l.splitn(5, '\t');
            let (Some(size), Some(mtime), Some(quick), Some(full), Some(path)) = (it.next(), it.next(), it.next(), it.next(), it.next()) else { continue };
            let (Ok(size), Ok(mtime)) = (size.parse(), mtime.parse()) else { continue };
            ix.seen += 1;
            let e = Entry { size, mtime, quick: u64::from_str_radix(quick, 16).ok(), full: u128::from_str_radix(full, 16).ok(), seen: ix.seen };
            ix.insert(PathBuf::from(path), e);
        }
        ix.dirty = false;
        ix
    }

    /// Written whole (a temporary file, then renamed), oldest seen first.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension("tmp");
        {
            let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
            writeln!(w, "{HEADER}")?;
            let mut v: Vec<(&PathBuf, &Entry)> = self.files.iter().collect();
            v.sort_by_key(|(_, e)| e.seen);
            let hex = |o: Option<String>| o.unwrap_or_else(|| "-".into());
            for (p, e) in v {
                let s = p.to_string_lossy();
                if s.contains(['\n', '\r', '\t']) {
                    continue;
                }
                writeln!(w, "{}\t{}\t{}\t{}\t{s}", e.size, e.mtime, hex(e.quick.map(|q| format!("{q:x}"))), hex(e.full.map(|h| format!("{h:x}"))))?;
            }
            w.flush()?;
        }
        std::fs::rename(&tmp, file)
    }
}

/// The most files `:find_duplicates` looks at.
pub const FIND_MAX: usize = 200_000;

/// The files below `folder` (not into folders named in `skip`, never through a link),
/// `max` at most.
pub fn files_below(folder: &Path, skip: &[String], max: usize) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![folder.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                if !skip.iter().any(|s| s.eq_ignore_ascii_case(&e.file_name().to_string_lossy())) {
                    stack.push(e.path());
                }
            } else if t.is_file() {
                out.push(e.path());
                if out.len() >= max {
                    return out;
                }
            }
        }
    }
    out
}

/// What the hashing worker is asked to do.
pub enum Job {
    /// Files copied here (or otherwise new): recorded.
    Seen(Vec<PathBuf>),
    /// Moved or renamed: the entries (a folder's too) go along.
    Moved(PathBuf, PathBuf),
    /// Trashed or deleted (a folder: all below it).
    Gone(PathBuf),
    /// Previewed: recorded, and its copies said back.
    Look(PathBuf),
    /// Quitting: saved (when changed), then said done.
    Save(std::sync::mpsc::Sender<()>),
    /// `:find_duplicates`: every file below `folder` (not into `skip`, nor through links),
    /// grouped by content; `reply` gets how many were checked and the groups.
    Find { folder: PathBuf, skip: Vec<String>, reply: Box<dyn FnOnce(usize, Vec<Vec<PathBuf>>) + Send> },
    /// `:collect_missing`: the files below `from` whose content is nowhere below `to`;
    /// `reply` gets how many were checked, how many matched by size and date alone (not
    /// read), and the missing ones.
    Missing { from: PathBuf, to: PathBuf, skip: Vec<String>, reply: Box<dyn FnOnce(usize, usize, Vec<PathBuf>) + Send> },
}

impl HashIndex {
    /// `from` became `to` (a folder: every entry below it).
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let below: Vec<PathBuf> = self.files.keys().filter(|p| p.starts_with(from)).cloned().collect();
        for p in below {
            if let (Some(e), Ok(rest)) = (self.files.get(&p).cloned(), p.strip_prefix(from)) {
                self.remove(&p);
                let n = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
                self.insert(n, e);
            }
        }
    }

    /// `path` is gone (a folder: every entry below it).
    pub fn gone(&mut self, path: &Path) {
        let below: Vec<PathBuf> = self.files.keys().filter(|p| p.starts_with(path)).cloned().collect();
        for p in below {
            self.remove(&p);
        }
    }
}

/// The hashing worker: reads the index from `file` (None: kept in memory only, as in the
/// tests), does the jobs in order (of several previews waiting only the last), and says
/// each previewed file's copies through `out`. Saved now and then, and when asked.
pub fn spawn(file: Option<PathBuf>, out: impl Fn(PathBuf, Vec<PathBuf>) + Send + 'static) -> std::sync::mpsc::Sender<Job> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("dupes".into())
        .spawn(move || {
            let mut ix = file.as_deref().map(HashIndex::load).unwrap_or_default();
            let mut saved = std::time::Instant::now();
            while let Ok(first) = rx.recv() {
                // what waits too; a preview only the last (the cursor moved on)
                let mut jobs = vec![first];
                jobs.extend(rx.try_iter());
                let last_look = jobs.iter().rposition(|j| matches!(j, Job::Look(_)));
                for (i, job) in jobs.into_iter().enumerate() {
                    match job {
                        Job::Seen(paths) => {
                            for p in paths {
                                ix.record(&p);
                            }
                        }
                        Job::Moved(from, to) => ix.moved(&from, &to),
                        Job::Gone(p) => ix.gone(&p),
                        Job::Look(p) if Some(i) == last_look => {
                            let copies = ix.copies_of(&p);
                            out(p, copies);
                        }
                        Job::Look(_) => {}
                        Job::Find { folder, skip, reply } => {
                            let files = files_below(&folder, &skip, FIND_MAX);
                            let groups = ix.groups(&files);
                            reply(files.len(), groups);
                        }
                        Job::Missing { from, to, skip, reply } => {
                            let source = files_below(&from, &skip, FIND_MAX);
                            let target = files_below(&to, &skip, FIND_MAX);
                            let (probable, missing) = ix.missing(&source, &target);
                            reply(source.len(), probable, missing);
                        }
                        Job::Save(done) => {
                            if let Some(f) = &file
                                && ix.dirty
                                && ix.save(f).is_ok()
                            {
                                ix.dirty = false;
                            }
                            let _ = done.send(());
                        }
                    }
                }
                if ix.dirty
                    && saved.elapsed() > std::time::Duration::from_secs(120)
                    && let Some(f) = &file
                    && ix.save(f).is_ok()
                {
                    ix.dirty = false;
                    saved = std::time::Instant::now();
                }
            }
        })
        .expect("the dupes thread starts");
    tx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_by_size_then_date_then_content() {
        let d = tempfile::tempdir().unwrap();
        let src = |n: &str| d.path().join("phone").join(n);
        let dst = |n: &str| d.path().join("target").join(n);
        let at = |p: &Path, secs: u64| std::fs::File::options().write(true).open(p).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        // new: a size the target doesn't have
        write(&src("IMG_0001.jpg"), b"a size of its own");
        // renamed and sorted on the target: same size and date
        write(&src("IMG_0002.jpg"), b"photo two bytes");
        write(&dst("2024/beach.jpg"), b"photo two bytes");
        at(&src("IMG_0002.jpg"), 1_700_000_000);
        at(&dst("2024/beach.jpg"), 1_700_000_001);
        // same content, another date: found by reading
        write(&src("IMG_0003.jpg"), b"photo three byt");
        write(&dst("2024/dog.jpg"), b"photo three byt");
        at(&src("IMG_0003.jpg"), 1_700_000_100);
        at(&dst("2024/dog.jpg"), 1_700_009_999);
        // same size, other content, other date: missing
        write(&src("IMG_0004.jpg"), b"photo four byte");
        at(&src("IMG_0004.jpg"), 1_700_000_200);
        let source = files_below(&d.path().join("phone"), &[], 100);
        let target = files_below(&d.path().join("target"), &[], 100);
        let mut ix = HashIndex::default();
        let (probable, mut missing) = ix.missing(&source, &target);
        missing.sort();
        assert_eq!(probable, 1, "matched by size and date");
        assert_eq!(missing, [src("IMG_0001.jpg"), src("IMG_0004.jpg")]);
    }

    fn write(p: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }

    #[test]
    fn copies_are_found_and_same_size_other_content_is_not() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c, e) = (d.path().join("in/photo-001.jpg"), d.path().join("2024/photo-001.jpg"), d.path().join("other/photo-002.jpg"), d.path().join("empty.txt"));
        write(&a, b"the same bytes");
        write(&b, b"the same bytes");
        write(&c, b"other bytes!!!"); // same size, other content
        write(&e, b"");
        let mut ix = HashIndex::default();
        for p in [&b, &c, &e] {
            ix.record(p);
        }
        assert!(!ix.files.contains_key(&e), "empty files aren't indexed");
        assert_eq!(ix.copies_of(&a), std::slice::from_ref(&b));
        assert_eq!(ix.copies_of(&b), std::slice::from_ref(&a));
        assert!(ix.copies_of(&c).is_empty());
    }

    #[test]
    fn the_same_start_and_end_with_another_middle_is_no_copy() {
        let d = tempfile::tempdir().unwrap();
        let mut x = vec![7u8; 300 * 1024];
        let y = x.clone();
        x[150 * 1024] = 8; // only the middle differs: the quick hash matches, the full doesn't
        let (a, b) = (d.path().join("a.bin"), d.path().join("b.bin"));
        write(&a, &x);
        write(&b, &y);
        let mut ix = HashIndex::default();
        ix.record(&b);
        assert_eq!(quick_hash(&a, x.len() as u64), quick_hash(&b, y.len() as u64));
        assert!(ix.copies_of(&a).is_empty());
    }

    #[test]
    fn a_changed_file_is_hashed_again_and_a_gone_one_dropped() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a.txt"), d.path().join("b.txt"));
        write(&a, b"one");
        write(&b, b"one");
        let mut ix = HashIndex::default();
        ix.record(&b);
        assert_eq!(ix.copies_of(&a), std::slice::from_ref(&b));
        // b changes (another size): no copy any more
        write(&b, b"other");
        assert!(ix.copies_of(&a).is_empty());
        assert_eq!(ix.files[&b].size, 5);
        // b changes back but a is gone
        write(&b, b"one");
        std::fs::remove_file(&a).unwrap();
        assert!(ix.copies_of(&b).is_empty());
        assert!(!ix.files.contains_key(&a));
    }

    #[cfg(unix)]
    #[test]
    fn links_are_never_copies() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        write(&a, b"bytes");
        std::fs::hard_link(&a, d.path().join("hard.txt")).unwrap();
        std::os::unix::fs::symlink(&a, d.path().join("soft.txt")).unwrap();
        let mut ix = HashIndex::default();
        ix.record(&d.path().join("hard.txt"));
        assert!(!ix.record(&d.path().join("soft.txt")), "symlinks aren't indexed");
        assert!(ix.copies_of(&a).is_empty());
    }

    #[test]
    fn the_worker_says_copies_follows_moves_and_forgets_the_trashed() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("in/a.txt"), d.path().join("x/b.txt"));
        write(&a, b"same");
        write(&b, b"same");
        let (otx, orx) = std::sync::mpsc::channel();
        let file = d.path().join("state/hashes.txt");
        let tx = spawn(Some(file.clone()), move |p, c| otx.send((p, c)).unwrap());
        let wait = || orx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        tx.send(Job::Seen(vec![b.clone()])).unwrap();
        tx.send(Job::Look(a.clone())).unwrap();
        assert_eq!(wait(), (a.clone(), vec![b.clone()]));
        // b moved (its folder renamed): found where it is now
        let y = d.path().join("y");
        std::fs::rename(d.path().join("x"), &y).unwrap();
        tx.send(Job::Moved(d.path().join("x"), y.clone())).unwrap();
        tx.send(Job::Look(a.clone())).unwrap();
        assert_eq!(wait().1, vec![y.join("b.txt")]);
        // trashed: no copy
        tx.send(Job::Gone(y.clone())).unwrap();
        tx.send(Job::Look(a.clone())).unwrap();
        assert!(wait().1.is_empty());
        // saved when asked
        let (dtx, drx) = std::sync::mpsc::channel();
        tx.send(Job::Save(dtx)).unwrap();
        drx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(HashIndex::load(&file).files.contains_key(&a));
    }

    #[test]
    fn groups_among_paths_and_saved_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        for (n, b) in [("x/1.txt", "aa"), ("y/1.txt", "aa"), ("z/1.txt", "aa"), ("x/2.txt", "bb"), ("y/2.txt", "bb"), ("x/3.txt", "cc")] {
            write(&p(n), b.as_bytes());
        }
        let all: Vec<PathBuf> = ["x/1.txt", "y/1.txt", "z/1.txt", "x/2.txt", "y/2.txt", "x/3.txt"].iter().map(|n| p(n)).collect();
        let mut ix = HashIndex::default();
        let g = ix.groups(&all);
        assert_eq!(g, vec![vec![p("x/1.txt"), p("y/1.txt"), p("z/1.txt")], vec![p("x/2.txt"), p("y/2.txt")]]);
        let file = d.path().join("state/hashes.txt");
        ix.save(&file).unwrap();
        let back = HashIndex::load(&file);
        assert_eq!(back.files, ix.files);
        assert!(!back.dirty);
        assert_eq!(back.by_size.get(&2).map(Vec::len), Some(6));
    }
}
