//! Comparing two folder trees (`:compare`, see `agentic/plans/compare-sync.md`): every
//! relative path with its state on each side. Reading only: nothing is changed here.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

/// One side of a pair.
#[derive(Clone, Debug, PartialEq)]
pub struct Meta {
    pub is_dir: bool,
    /// A file's size; a folder only on this side: everything below it.
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// A folder only on this side: the files below it.
    pub files: u64,
}

/// How the two sides of a path compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum State {
    /// The same (by the options).
    Same,
    /// Only on the left, or the left is newer.
    Left,
    /// Only on the right, or the right is newer.
    Right,
    /// Differ, but neither is newer (same date, other size; or dates ignored).
    Differs,
}

/// A relative path and its two sides (None: not there).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// With `/` between parts; no trailing slash.
    pub rel: String,
    pub left: Option<Meta>,
    pub right: Option<Meta>,
    pub state: State,
    /// Dates differ, but the contents were read and are the same: counted as the same.
    pub same_content: bool,
    /// On one side only, but moved: where it (or most of a folder) is on the other side.
    pub moved: Option<Moved>,
}

/// A row on one side only whose file (or files, for a folder) is on the other side under
/// another path: the other half of the move.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// The row the counterpart is listed in (the other half, on the other side only too).
    pub row: String,
    /// Where it is on the other side: the file, or for a folder its new place ("" the
    /// top); when the files didn't keep their places inside, the folder of one of them.
    pub path: String,
    /// How many of this row's files went there (1 for a file).
    pub files: u64,
    /// This row's files (1 for a file).
    pub of: u64,
    /// Matched by content; else probably (name, size and date).
    pub sure: bool,
}

impl Moved {
    /// All of it moved (a file, or every file of a folder to one place).
    pub fn whole(&self) -> bool {
        self.files >= self.of
    }
}

impl Row {
    pub fn is_dir(&self) -> bool {
        self.left.as_ref().or(self.right.as_ref()).is_some_and(|m| m.is_dir)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Options {
    /// Quick: by size and date, nothing read (for slow drives). Else (the default) by
    /// content: two files of the same size are read, and the bytes decide.
    pub quick: bool,
}

/// The folders a comparison leaves out by default (the config's `compare_skip`): what
/// the system keeps on a drive.
pub const SKIP: [&str; 8] = [".Spotlight-V100", ".Trashes", ".Trash-*", ".fseventsd", ".TemporaryItems", ".DocumentRevisions-V100", "$RECYCLE.BIN", "System Volume Information"];

/// Whether a folder's name is among those left out (`*` for anything).
fn skipped(skip: &[String], name: &str) -> bool {
    skip.iter().any(|p| p == name || (p.contains('*') && crate::index::glob(p, name)))
}

/// How far a comparison got, read by the screen while it runs.
#[derive(Debug, Default)]
pub struct Progress {
    /// Items passed (files and folders, both sides).
    pub items: AtomicU64,
    /// Bytes of the files passed, both sides, read or not: against the two folders' sizes,
    /// how far along it is.
    pub bytes: AtomicU64,
    /// The walk is done; files on one side only are being matched to moved ones.
    pub matching: std::sync::atomic::AtomicBool,
    /// While matching: bytes of the one-side files that have a candidate of their size,
    /// done and in all (what gets read: a time left from it), and since when.
    pub match_done: AtomicU64,
    pub match_total: AtomicU64,
    pub match_started: std::sync::Mutex<Option<std::time::Instant>>,
}

/// What a comparison found.
#[derive(Debug, Default)]
pub struct Outcome {
    pub rows: Vec<Row>,
    /// Folders left out by name (`search_skip`, `compare_skip`): relative paths.
    pub skipped: Vec<String>,
    /// Folders that couldn't be read: relative paths.
    pub unreadable: Vec<String>,
}

/// Dates this close count as the same: FAT keeps 2 s steps.
const SLACK: Duration = Duration::from_secs(2);

/// Whether two dates are the same for a comparison: within 2 s, or apart by whole hours
/// (up to a day) when the sizes are equal: FAT/exFAT drives and time zones, written by
/// different computers.
pub fn same_date(a: Option<SystemTime>, b: Option<SystemTime>, same_size: bool) -> bool {
    let (Some(a), Some(b)) = (a, b) else { return a == b };
    let d = a.duration_since(b).unwrap_or_else(|e| e.duration());
    if d <= SLACK {
        return true;
    }
    let off = d.as_secs() % 3600;
    same_size && d <= Duration::from_secs(26 * 3600 + 2) && (off <= SLACK.as_secs() || off >= 3600 - SLACK.as_secs())
}

/// The state of a pair of files (or a file and a folder of the same name: Differs).
pub fn state_of(l: &Meta, r: &Meta) -> State {
    if l.is_dir != r.is_dir {
        return State::Differs;
    }
    let same_size = l.size == r.size;
    // (by content, the same size is settled afterwards by reading both: see `compare`)
    if same_date(l.modified, r.modified, same_size) {
        return if same_size { State::Same } else { State::Differs };
    }
    match (l.modified, r.modified) {
        (Some(a), Some(b)) if a > b => State::Left,
        (Some(_), Some(_)) => State::Right,
        _ => State::Differs,
    }
}

fn meta_of(m: &std::fs::Metadata) -> Meta {
    Meta { is_dir: m.is_dir(), size: if m.is_dir() { 0 } else { m.len() }, modified: m.modified().ok(), files: 0 }
}

/// The items of a folder by name (links are left out: never followed). A folder inside
/// a snapshot or an archive is read from its index.
fn read(dir: &Path) -> Option<BTreeMap<String, Meta>> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        let (archive, inner) = crate::archive::split(dir)?;
        let l = crate::archive::index(&archive).ok()?;
        return Some(l.items(&inner)?.iter().map(|(n, d, b, t)| (n.clone(), Meta { is_dir: *d, size: if *d { 0 } else { *b }, modified: *t, files: 0 })).collect());
    };
    let mut out = BTreeMap::new();
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        if m.file_type().is_symlink() {
            continue;
        }
        out.insert(e.file_name().to_string_lossy().into_owned(), meta_of(&m));
    }
    Some(out)
}

/// A file on one side only (itself a row, or below a folder that is): a candidate for
/// a move.
struct Piece {
    /// The row it is listed in.
    row: Arc<str>,
    /// Its relative path.
    rel: String,
    size: u64,
    modified: Option<SystemTime>,
}

/// Files and bytes below a folder (only on one side, listed as `row`), counting into
/// `seen`; each file kept in `loose`.
fn total(dir: &Path, rel: &str, row: &Arc<str>, skip: &[String], seen: &Progress, loose: &mut Vec<Piece>) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    if let Some(items) = read(dir) {
        for (name, m) in items {
            let rel = format!("{rel}/{name}");
            if m.is_dir {
                if !skipped(skip, &name) {
                    let (f, b) = total(&dir.join(&name), &rel, row, skip, seen, loose);
                    files += f;
                    bytes += b;
                }
            } else {
                files += 1;
                bytes += m.size;
                seen.items.fetch_add(1, Ordering::Relaxed);
                seen.bytes.fetch_add(m.size, Ordering::Relaxed);
                loose.push(Piece { row: row.clone(), rel, size: m.size, modified: m.modified });
            }
        }
    }
    (files, bytes)
}

/// Other names of the same size are tried only when this few have it.
const FEW: usize = 3;
/// Smaller files are matched only under their own name: tiny files are alike by chance.
const RENAME_MIN: u64 = 128;

/// Link the rows on one side only whose files moved: a file only on the left matched to
/// one only on the right, by size and then by content (by name, size and date when
/// `quick`, or when a side can't be read for it: an archive); each link both ways.
fn find_moves(left: &Path, right: &Path, quick: bool, loose: &[Vec<Piece>; 2], rows: &mut Vec<Row>, seen: &Progress, stop: &dyn Fn() -> bool) -> Option<()> {
    use std::collections::HashMap;
    let [lp, rp] = loose;
    if lp.is_empty() || rp.is_empty() {
        return Some(());
    }
    let mut by_size: HashMap<u64, Vec<usize>> = HashMap::new();
    for (j, p) in rp.iter().enumerate() {
        by_size.entry(p.size).or_default().push(j);
    }
    // checksums, each file read at most once (a snapshot's stored ones stand in)
    let mut sums: [HashMap<usize, Option<u64>>; 2] = [HashMap::new(), HashMap::new()];
    let roots = [left, right];
    let mut sum = |side: usize, i: usize, rel: &str| -> Option<u64> {
        *sums[side].entry(i).or_insert_with(|| {
            seen.items.fetch_add(1, Ordering::Relaxed);
            let p = path_of(roots[side], rel);
            if roots[side].is_dir() { crate::snapshot::checksum(&p) } else { stored_sum(&p) }
        })
    };
    let name = |rel: &str| rel.rsplit('/').next().unwrap_or(rel).to_string();
    let mut used = vec![false; rp.len()];
    // how far along: by the bytes of the files that have someone to be compared with
    let weight = |a: &Piece| if by_size.contains_key(&a.size) { a.size.max(1) } else { 0 };
    seen.match_total.store(lp.iter().map(weight).sum(), Ordering::Relaxed);
    if let Ok(mut s) = seen.match_started.lock() {
        *s = Some(std::time::Instant::now());
    }
    // (left piece, right piece, by content)
    let mut pairs: Vec<(usize, usize, bool)> = Vec::new();
    for (i, a) in lp.iter().enumerate() {
        if stop() {
            return None;
        }
        let Some(cands) = by_size.get(&a.size) else { continue };
        seen.match_done.fetch_add(weight(a), Ordering::Relaxed);
        let an = name(&a.rel);
        // the same name first; others only when few have the size (and never for empty
        // or small files: they are alike by chance)
        let others = a.size >= RENAME_MIN && cands.len() <= FEW;
        let mut order: Vec<(usize, bool)> = cands.iter().filter(|&&j| !used[j]).map(|&j| (j, name(&rp[j].rel) == an)).filter(|&(_, same)| same || others).collect();
        order.sort_by_key(|&(_, same)| !same);
        for (j, same_name) in order {
            let b = &rp[j];
            let by_content = if a.size == 0 || quick { None } else { sum(0, i, &a.rel).zip(sum(1, j, &b.rel)).map(|(x, y)| x == y) };
            let hit = match by_content {
                Some(h) => h,
                // can't read: probably, when name, size and date agree
                None => same_name && (a.size == 0 || same_date(a.modified, b.modified, true)),
            };
            if hit {
                used[j] = true;
                pairs.push((i, j, by_content.is_some()));
                break;
            }
        }
    }
    if pairs.is_empty() {
        return Some(());
    }
    // the place a piece went: a file row's is the other file; a folder's is the other
    // path with the path inside the folder taken off (else the other file's folder)
    let place = |own: &Piece, other: &Piece| -> String {
        let row: &str = &own.row;
        if own.rel == row {
            return other.rel.clone();
        }
        let inner = &own.rel[row.len() + 1..];
        if other.rel == inner {
            String::new()
        } else if let Some(base) = other.rel.strip_suffix(inner).and_then(|b| b.strip_suffix('/')) {
            base.to_string()
        } else {
            folder_of(&other.rel).to_string()
        }
    };
    // per row: (the other row, the place) → (files, all by content); the most wins
    type Links = HashMap<(Arc<str>, String), (u64, bool)>;
    let mut links: HashMap<Arc<str>, Links> = HashMap::new();
    for &(i, j, sure) in &pairs {
        for (own, other) in [(&lp[i], &rp[j]), (&rp[j], &lp[i])] {
            let e = links.entry(own.row.clone()).or_default().entry((other.row.clone(), place(own, other))).or_insert((0, true));
            e.0 += 1;
            e.1 &= sure;
        }
    }
    for r in rows.iter_mut().filter(|r| r.left.is_some() != r.right.is_some()) {
        let Some(to) = links.get(r.rel.as_str()) else { continue };
        let Some(((row, path), &(files, sure))) = to.iter().max_by(|a, b| a.1.0.cmp(&b.1.0).then_with(|| b.0.cmp(a.0))) else { continue };
        let of = r.left.as_ref().or(r.right.as_ref()).map_or(1, |m| if m.is_dir { m.files } else { 1 });
        r.moved = Some(Moved { row: row.to_string(), path: path.clone(), files, of, sure });
    }
    // renamed in place (the same folder, all of it, each the other's half): one row, the
    // left name in `rel`, the right one in `moved.path`
    let at: HashMap<String, usize> = rows.iter().enumerate().map(|(i, r)| (r.rel.clone(), i)).collect();
    let mut gone = vec![false; rows.len()];
    for i in 0..rows.len() {
        let r = &rows[i];
        let Some(m) = r.moved.as_ref().filter(|m| r.right.is_none() && m.whole() && m.path == m.row && folder_of(&m.path) == folder_of(&r.rel)) else { continue };
        let Some(&j) = at.get(&m.row) else { continue };
        let o = &rows[j];
        let mutual = o.moved.as_ref().is_some_and(|om| om.whole() && om.row == r.rel && om.path == r.rel);
        if !mutual || gone[j] || o.left.is_some() || o.is_dir() != r.is_dir() {
            continue;
        }
        let (right, sure) = (o.right.clone(), m.sure && o.moved.as_ref().is_some_and(|om| om.sure));
        let r = &mut rows[i];
        r.right = right;
        r.state = State::Differs;
        if let Some(m) = r.moved.as_mut() {
            m.row = r.rel.clone();
            m.sure = sure;
        }
        gone[j] = true;
    }
    let mut k = 0;
    rows.retain(|_| {
        k += 1;
        !gone[k - 1]
    });
    Some(())
}

/// Compare the trees below `left` and `right`. `seen` counts the items looked at (for a
/// progress line); `stop` set ends it early (None then). `found` gets the rows as the
/// walk finds them, in batches (their states final; moves are linked only in the
/// outcome, once both sides are known).
#[cfg(test)]
pub fn compare(left: &Path, right: &Path, opts: Options, skip: &[String], seen: &Progress, stop: &dyn Fn() -> bool, found: &mut dyn FnMut(Vec<Row>)) -> Option<Outcome> {
    compare_only(left, right, &[None, None], opts, skip, seen, stop, found)
}

/// As [`compare`], with a side narrowed to some of its items (a selection: their names in
/// its folder; None: all of it). The rest of that side is left out, as if not there.
#[allow(clippy::too_many_arguments)]
pub fn compare_only(left: &Path, right: &Path, only: &[Option<Vec<String>>; 2], opts: Options, skip: &[String], seen: &Progress, stop: &dyn Fn() -> bool, found: &mut dyn FnMut(Vec<Row>)) -> Option<Outcome> {
    let mut w = Walk {
        only,
        // a side in a snapshot: its checksums stand in for the bytes
        virt: [!left.is_dir(), !right.is_dir()],
        opts,
        skip,
        seen,
        stop,
        found,
        sent: 0,
        last: std::time::Instant::now(),
        out: Outcome::default(),
        loose: [Vec::new(), Vec::new()],
    };
    w.walk(left, right, "")?;
    let Walk { mut out, loose, .. } = w;
    seen.matching.store(true, Ordering::Relaxed);
    find_moves(left, right, opts.quick, &loose, &mut out.rows, seen, stop)?;
    Some(out)
}

/// Rows are passed on this often while walking.
const BATCH: Duration = Duration::from_millis(60);

/// One comparison's walk through both trees.
struct Walk<'a> {
    /// The sides narrowed to some of their items, at the top (see [`compare_only`]).
    only: &'a [Option<Vec<String>>; 2],
    virt: [bool; 2],
    opts: Options,
    skip: &'a [String],
    seen: &'a Progress,
    stop: &'a dyn Fn() -> bool,
    found: &'a mut dyn FnMut(Vec<Row>),
    /// Rows passed on so far, and when last.
    sent: usize,
    last: std::time::Instant,
    out: Outcome,
    loose: [Vec<Piece>; 2],
}

impl Walk<'_> {
    /// The rows found since the last batch, when it's time (or `now`).
    fn pass_on(&mut self, now: bool) {
        if self.out.rows.len() > self.sent && (now || self.last.elapsed() >= BATCH) {
            (self.found)(self.out.rows[self.sent..].to_vec());
            self.sent = self.out.rows.len();
            self.last = std::time::Instant::now();
        }
    }

    /// By content: a pair of the same size is read. The same bytes are the same file
    /// whatever the dates say (a copy made later, a rebuild that wrote the same); other
    /// bytes differ, and the dates only tell which way.
    fn settle(&self, r: &mut Row, lp: &Path, rp: &Path) -> Option<()> {
        let (Some(l), Some(rt)) = (&r.left, &r.right) else { return Some(()) };
        if self.opts.quick || l.is_dir || rt.is_dir || l.size != rt.size {
            return Some(());
        }
        let [lv, rv] = self.virt;
        let same = match (lv.then(|| stored_sum(lp)), rv.then(|| stored_sum(rp))) {
            (None, None) => {
                let s = same_bytes(lp, rp, self.stop);
                if s.is_none() && (self.stop)() {
                    return None;
                }
                s
            }
            (Some(Some(a)), None) => crate::snapshot::checksum(rp).map(|b| a == b),
            (None, Some(Some(b))) => crate::snapshot::checksum(lp).map(|a| a == b),
            (Some(Some(a)), Some(Some(b))) => Some(a == b),
            // an archive (no checksums): by size and date only
            _ => None,
        };
        match same {
            Some(true) => {
                r.same_content = r.state != State::Same;
                r.state = State::Same;
            }
            Some(false) if r.state == State::Same => r.state = State::Differs,
            _ => {}
        }
        self.seen.items.fetch_add(1, Ordering::Relaxed);
        Some(())
    }

    fn walk(&mut self, left: &Path, right: &Path, rel: &str) -> Option<()> {
        if (self.stop)() {
            return None;
        }
        let (Some(mut l), Some(mut r)) = (read(left), read(right)) else {
            self.out.unreadable.push(if rel.is_empty() { ".".into() } else { rel.to_string() });
            return Some(());
        };
        if rel.is_empty() {
            for (items, only) in [(&mut l, &self.only[0]), (&mut r, &self.only[1])] {
                if let Some(names) = only {
                    items.retain(|n, _| names.contains(n));
                }
            }
        }
        let mut names: Vec<&String> = l.keys().chain(r.keys()).collect();
        names.sort_by(|a, b| crate::listing::natural_cmp(a, b));
        names.dedup();
        let join = |n: &str| if rel.is_empty() { n.to_string() } else { format!("{rel}/{n}") };
        // folders first, as in the list: one on one side only as its row, one on both
        // sides as its rows (at once, in name order); then the files
        let mut files = Vec::new();
        for n in names {
            let (lm, rm) = (l.get(n), r.get(n));
            let is_dir = lm.or(rm).is_some_and(|m| m.is_dir);
            if is_dir && skipped(self.skip, n) {
                self.out.skipped.push(join(n));
                continue;
            }
            self.seen.items.fetch_add(1, Ordering::Relaxed);
            match (lm, rm) {
                (Some(a), Some(b)) if a.is_dir && b.is_dir => {
                    self.pass_on(false);
                    self.walk(&left.join(n), &right.join(n), &join(n))?;
                }
                (Some(a), Some(b)) => {
                    let mut row = Row { rel: join(n), left: Some(a.clone()), right: Some(b.clone()), state: state_of(a, b), same_content: false, moved: None };
                    self.settle(&mut row, &left.join(n), &right.join(n))?;
                    self.seen.bytes.fetch_add(a.size + b.size, Ordering::Relaxed);
                    files.push(row);
                }
                (Some(m), None) | (None, Some(m)) => {
                    // on one side only: the row, and its files kept as candidates for moves
                    let (side, root) = if lm.is_some() { (0, left) } else { (1, right) };
                    let rel_n = join(n);
                    let row_id: Arc<str> = Arc::from(rel_n.as_str());
                    let mut m = m.clone();
                    if m.is_dir {
                        (m.files, m.size) = total(&root.join(n), &rel_n, &row_id, self.skip, self.seen, &mut self.loose[side]);
                    } else {
                        self.seen.bytes.fetch_add(m.size, Ordering::Relaxed);
                        self.loose[side].push(Piece { row: row_id, rel: rel_n.clone(), size: m.size, modified: m.modified });
                    }
                    let (l, r, state) = if side == 0 { (Some(m), None, State::Left) } else { (None, Some(m), State::Right) };
                    let row = Row { rel: rel_n, left: l, right: r, state, same_content: false, moved: None };
                    if row.is_dir() {
                        self.out.rows.push(row);
                        self.pass_on(false);
                    } else {
                        files.push(row);
                    }
                }
                (None, None) => {}
            }
        }
        self.out.rows.extend(files);
        self.pass_on(rel.is_empty());
        Some(())
    }
}

/// The checksum a snapshot holds for a file in it (None: not in one, or none stored).
fn stored_sum(path: &Path) -> Option<u64> {
    let (archive, inner) = crate::archive::split(path)?;
    crate::archive::index(&archive).ok()?.hash(&inner)
}

/// Whether two files hold the same bytes (None: unreadable or stopped).
pub fn same_bytes(a: &Path, b: &Path, stop: &dyn Fn() -> bool) -> Option<bool> {
    use std::io::Read;
    let (mut fa, mut fb) = (std::fs::File::open(a).ok()?, std::fs::File::open(b).ok()?);
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    loop {
        if stop() {
            return None;
        }
        let n = fa.read(&mut ba).ok()?;
        if n == 0 {
            // the other one ends too
            return Some(fb.read(&mut bb[..1]).ok()? == 0);
        }
        fb.read_exact(&mut bb[..n]).ok()?;
        if ba[..n] != bb[..n] {
            return Some(false);
        }
    }
}


/// Which way a row would be synchronized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Copied from the left to the right.
    ToRight,
    /// Copied from the right to the left.
    ToLeft,
    /// Left as it is.
    Skip,
}

impl Dir {
    /// The other way round (the sides swapped).
    pub fn mirrored(self) -> Dir {
        match self {
            Dir::ToRight => Dir::ToLeft,
            Dir::ToLeft => Dir::ToRight,
            Dir::Skip => Dir::Skip,
        }
    }
}

impl Row {
    /// What a sync proposes: the newer one, or the one only there, goes across; the rest
    /// (the same, or different with neither newer) stays, and so does what moved (copied
    /// across, it would be there twice).
    pub fn proposed(&self) -> Dir {
        if self.moved.is_some() {
            return Dir::Skip;
        }
        match self.state {
            State::Left => Dir::ToRight,
            State::Right => Dir::ToLeft,
            _ => Dir::Skip,
        }
    }

    /// Whether `d` can be done: something to copy, and not a file over a folder or the
    /// other way (nothing is ever deleted to make room).
    pub fn allows(&self, d: Dir) -> bool {
        // moved: either side can take the other's place for it
        if self.can_move() {
            return true;
        }
        let kinds_match = match (&self.left, &self.right) {
            (Some(a), Some(b)) => a.is_dir == b.is_dir && !a.is_dir,
            _ => true,
        };
        match d {
            Dir::Skip => true,
            Dir::ToRight => self.left.is_some() && kinds_match,
            Dir::ToLeft => self.right.is_some() && kinds_match,
        }
    }
}

impl Row {
    /// Renamed in place: one row with the left name (`rel`) and this, the right one.
    pub fn renamed(&self) -> Option<&str> {
        self.moved.as_ref().filter(|_| self.left.is_some() && self.right.is_some()).map(|m| m.path.as_str())
    }

    /// The path on each side: (left, right); a rename's differ.
    pub fn rels(&self) -> (&str, &str) {
        (&self.rel, self.renamed().unwrap_or(&self.rel))
    }

    /// Synced by a move instead of a copy: moved as a whole (a file, or a folder whose
    /// files all went to one place), to a place with a name (not the top).
    pub fn can_move(&self) -> bool {
        self.moved.as_ref().is_some_and(|m| m.whole() && !m.path.is_empty())
    }

    /// The move a direction makes (as relative paths: on the right for `ToRight`, which
    /// puts the right's item where the left has it; on the left for `ToLeft`): (from, to).
    pub fn move_for(&self, d: Dir) -> Option<(&str, &str)> {
        let m = self.moved.as_ref().filter(|_| self.can_move())?;
        let here = self.left.is_some();
        match (d, here) {
            // the other side's item comes here; this side's item goes there
            (Dir::ToRight, true) | (Dir::ToLeft, false) => Some((&m.path, &self.rel)),
            (Dir::ToRight, false) | (Dir::ToLeft, true) => Some((&self.rel, &m.path)),
            (Dir::Skip, _) => None,
        }
    }
}

/// The folder part of a relative path ("" at the top).
pub fn folder_of(rel: &str) -> &str {
    rel.rsplit_once('/').map_or("", |(d, _)| d)
}

/// `rel` below a root.
pub fn path_of(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_time(p: &Path, secs: u64) {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn two_trees_compared() {
        let d = tempfile::tempdir().unwrap();
        let (l, r) = (d.path().join("left"), d.path().join("right"));
        for side in [&l, &r] {
            std::fs::create_dir_all(side.join("docs")).unwrap();
            std::fs::create_dir_all(side.join(".git")).unwrap();
        }
        let base = 1_800_000_000;
        // the same
        for side in [&l, &r] {
            std::fs::write(side.join("same.txt"), "abc").unwrap();
            set_time(&side.join("same.txt"), base);
        }
        // newer on the left
        std::fs::write(l.join("docs/notes.txt"), "new text").unwrap();
        std::fs::write(r.join("docs/notes.txt"), "old").unwrap();
        set_time(&l.join("docs/notes.txt"), base + 100);
        set_time(&r.join("docs/notes.txt"), base);
        // an hour apart, same size: the same (another time zone)
        std::fs::write(l.join("photo-001.jpg"), "jpeg").unwrap();
        std::fs::write(r.join("photo-001.jpg"), "jpeg").unwrap();
        set_time(&l.join("photo-001.jpg"), base + 3600);
        set_time(&r.join("photo-001.jpg"), base);
        // same date, other size: neither is newer
        std::fs::write(l.join("odd.bin"), "1").unwrap();
        std::fs::write(r.join("odd.bin"), "22").unwrap();
        set_time(&l.join("odd.bin"), base);
        set_time(&r.join("odd.bin"), base);
        // newer on the right, but the same bytes: the same
        std::fs::write(l.join("rebuilt.dll"), "bytes").unwrap();
        std::fs::write(r.join("rebuilt.dll"), "bytes").unwrap();
        set_time(&l.join("rebuilt.dll"), base);
        set_time(&r.join("rebuilt.dll"), base + 400_000);
        // same size and date, other bytes: only reading tells
        std::fs::write(l.join("patched.bin"), "abc").unwrap();
        std::fs::write(r.join("patched.bin"), "abd").unwrap();
        set_time(&l.join("patched.bin"), base);
        set_time(&r.join("patched.bin"), base);
        // only on the right; a folder only on the left, counted as one row
        std::fs::write(r.join("extra.txt"), "x").unwrap();
        std::fs::create_dir_all(l.join("photos/2026")).unwrap();
        std::fs::write(l.join("photos/a.jpg"), "12345").unwrap();
        std::fs::write(l.join("photos/2026/b.jpg"), "123").unwrap();
        // skipped by name, on both sides
        std::fs::write(l.join(".git/HEAD"), "ref").unwrap();

        let seen = Progress::default();
        let skip = vec![".git".to_string()];
        let mut batches: Vec<Vec<Row>> = Vec::new();
        let o = compare(&l, &r, Options::default(), &skip, &seen, &|| false, &mut |b| batches.push(b)).unwrap();
        // passed on while walking: the same rows, in the same order, their states final
        let streamed: Vec<(String, State)> = batches.concat().into_iter().map(|x| (x.rel, x.state)).collect();
        assert_eq!(streamed, o.rows.iter().map(|x| (x.rel.clone(), x.state)).collect::<Vec<_>>());
        let st = |rel: &str| o.rows.iter().find(|x| x.rel == rel).map(|x| x.state);
        assert_eq!(st("same.txt"), Some(State::Same));
        assert_eq!(st("docs/notes.txt"), Some(State::Left));
        assert_eq!(st("photo-001.jpg"), Some(State::Same), "whole hours apart, same size");
        assert_eq!(st("odd.bin"), Some(State::Differs));
        assert_eq!(st("extra.txt"), Some(State::Right));
        assert_eq!(st("rebuilt.dll"), Some(State::Same), "only the date differs");
        assert!(o.rows.iter().find(|x| x.rel == "rebuilt.dll").unwrap().same_content);
        let photos = o.rows.iter().find(|x| x.rel == "photos").unwrap();
        assert_eq!((photos.state, photos.left.as_ref().map(|m| (m.files, m.size))), (State::Left, Some((2, 8))));
        assert!(o.rows.iter().all(|x| !x.rel.starts_with("photos/")), "one row for the folder");
        assert_eq!(o.skipped, vec![".git".to_string()]);
        assert!(seen.items.load(Ordering::Relaxed) > 0 && seen.bytes.load(Ordering::Relaxed) > 0);
        assert_eq!(st("patched.bin"), Some(State::Differs), "read: other bytes");
        // quick: nothing read; size and date decide
        let o = compare(&l, &r, Options { quick: true }, &skip, &seen, &|| false, &mut |_| {}).unwrap();
        let st = |rel: &str| o.rows.iter().find(|x| x.rel == rel).map(|x| x.state);
        assert_eq!(st("docs/notes.txt"), Some(State::Left), "other size: still which way");
        assert_eq!(st("same.txt"), Some(State::Same));
        assert_eq!(st("patched.bin"), Some(State::Same), "not read");
        assert_eq!(st("rebuilt.dll"), Some(State::Right), "not read: the date says"); 
        // stopped: nothing
        assert!(compare(&l, &r, Options::default(), &skip, &seen, &|| true, &mut |_| {}).is_none());
    }

    #[test]
    fn narrowed_to_a_selection_and_system_folders_skipped() {
        let d = tempfile::tempdir().unwrap();
        let (l, r) = (d.path().join("left"), d.path().join("right"));
        for p in [l.join("music/a.mp3"), l.join("films/b.mkv"), l.join(".Spotlight-V100/store"), r.join("music/a.mp3"), r.join("other/c.txt"), r.join(".Trash-1000/files/x")] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "bytes").unwrap();
        }
        let seen = Progress::default();
        let skip: Vec<String> = SKIP.iter().map(|s| s.to_string()).collect();
        // (a folder on both sides has no row of its own: its files do)
        let tops = |o: &Outcome| o.rows.iter().map(|r| r.rel.split('/').next().unwrap_or_default().to_string()).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
        // the system's folders: left out, and said so
        let o = compare(&l, &r, Options::default(), &skip, &seen, &|| false, &mut |_| {}).unwrap();
        assert_eq!(tops(&o), ["films", "music", "other"]);
        assert_eq!(o.skipped, [".Spotlight-V100", ".Trash-1000"]);
        // the left narrowed to music/: films/ isn't there; the right whole
        let only = [Some(vec!["music".to_string()]), None];
        let o = compare_only(&l, &r, &only, Options::default(), &skip, &seen, &|| false, &mut |_| {}).unwrap();
        assert_eq!(tops(&o), ["music", "other"]);
        // both narrowed: only what's selected on either side
        let only = [Some(vec!["music".to_string()]), Some(vec!["music".to_string()])];
        let o = compare_only(&l, &r, &only, Options::default(), &skip, &seen, &|| false, &mut |_| {}).unwrap();
        assert_eq!(tops(&o), ["music"]);
    }

    #[test]
    fn moves_found() {
        let d = tempfile::tempdir().unwrap();
        let (l, r) = (d.path().join("left"), d.path().join("right"));
        let base = 1_800_000_000;
        let put = |p: PathBuf, text: &str| {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, text).unwrap();
            set_time(&p, base);
        };
        // a file moved into another folder, under its name
        put(l.join("notes.txt"), "some notes");
        put(r.join("docs/notes.txt"), "some notes");
        // a file renamed in place: few of its size, so another name is tried
        let picture = "a picture ".repeat(20);
        put(l.join("photo-001.jpg"), &picture);
        put(r.join("holiday.jpg"), &picture);
        // a folder renamed in place
        put(l.join("old-name/inside.txt"), &picture.repeat(2));
        put(r.join("new-name/inside.txt"), &picture.repeat(2));
        // small, another name: alike by chance
        put(l.join("tiny-a.txt"), "x");
        put(r.join("tiny-b.txt"), "x");
        // a folder moved below a new one, its inside kept
        put(l.join("photos/2026/b.jpg"), "bee bee");
        put(l.join("photos/a.jpg"), "aaaaa");
        put(r.join("archive/photos/2026/b.jpg"), "bee bee");
        put(r.join("archive/photos/a.jpg"), "aaaaa");
        put(r.join("archive/other.txt"), "only here");
        // the same size and name, other bytes: not a move
        put(l.join("draft.txt"), "version 1");
        put(r.join("old/draft.txt"), "version 2");
        // empty: only by name
        put(l.join("empty.log"), "");
        put(r.join("keep"), "");

        let seen = Progress::default();
        let o = compare(&l, &r, Options::default(), &[], &seen, &|| false, &mut |_| {}).unwrap();
        // how far the matching got, for the time left: all of it, at the end
        let total = seen.match_total.load(Ordering::Relaxed);
        assert!(total > 0 && seen.match_done.load(Ordering::Relaxed) == total);
        assert!(seen.match_started.lock().unwrap().is_some());
        let mv = |rel: &str| o.rows.iter().find(|x| x.rel == rel).unwrap_or_else(|| panic!("{rel}")).moved.clone();
        let m = mv("notes.txt").unwrap();
        assert_eq!((m.row.as_str(), m.path.as_str(), m.sure), ("docs", "docs/notes.txt", true));
        assert_eq!(mv("docs").unwrap().path, "", "its file was at the top");
        // renamed in place: one row, the left name and the right one
        let row = |rel: &str| o.rows.iter().find(|x| x.rel == rel).cloned();
        let photo = row("photo-001.jpg").unwrap();
        assert_eq!((photo.renamed(), photo.rels(), photo.right.is_some()), (Some("holiday.jpg"), ("photo-001.jpg", "holiday.jpg"), true));
        assert!(row("holiday.jpg").is_none(), "no row of its own");
        assert_eq!(photo.move_for(Dir::ToRight), Some(("holiday.jpg", "photo-001.jpg")), "> renames the right one");
        assert_eq!(row("old-name").and_then(|r| r.renamed().map(String::from)), Some("new-name".into()));
        assert!(row("new-name").is_none());
        let m = mv("photos").unwrap();
        assert_eq!((m.row.as_str(), m.path.as_str(), m.files, m.of), ("archive", "archive/photos", 2, 2));
        assert!(m.whole());
        // the other way: 2 of archive's 3 files came from the left, where archive/ is the top
        let m = mv("archive").unwrap();
        assert_eq!((m.row.as_str(), m.path.as_str(), m.files, m.of), ("photos", "", 2, 3));
        assert!(!m.whole());
        assert_eq!(mv("draft.txt"), None, "other bytes");
        assert_eq!(mv("empty.log"), None, "empty files only by name");
        assert_eq!(mv("tiny-a.txt"), None, "small files only by name");
        assert_eq!(o.rows.iter().find(|x| x.rel == "photos").unwrap().proposed(), Dir::Skip, "moved: nothing copied");
        // synced by moving: the whole folder; not the folder that only got part of it
        let row = |rel: &str| o.rows.iter().find(|x| x.rel == rel).unwrap().clone();
        assert_eq!(row("photos").move_for(Dir::ToLeft), Some(("photos", "archive/photos")));
        assert!(!row("archive").can_move() && row("archive").allows(Dir::ToLeft), "copied as before");
        // quick: name, size and date; a rename isn't found, probable only
        let o = compare(&l, &r, Options { quick: true }, &[], &seen, &|| false, &mut |_| {}).unwrap();
        let mv = |rel: &str| o.rows.iter().find(|x| x.rel == rel).unwrap().moved.clone();
        assert!(mv("notes.txt").is_some_and(|m| !m.sure));
        assert_eq!(mv("photo-001.jpg"), None);
        assert!(mv("draft.txt").is_some(), "quick can't tell the bytes");
    }

    #[test]
    fn dates_close_enough() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let s = Duration::from_secs;
        assert!(same_date(Some(t), Some(t + s(2)), false), "FAT's 2 s");
        assert!(!same_date(Some(t), Some(t + s(3)), true));
        assert!(same_date(Some(t), Some(t + s(7200)), true), "two hours, same size");
        assert!(!same_date(Some(t), Some(t + s(7200)), false), "two hours, other size");
        assert!(!same_date(Some(t), Some(t + s(30 * 3600)), true), "more than a day");
    }
}

// ----- the differences inside a pair of files -----

/// One line of a text diff.
#[derive(Clone, Debug, PartialEq)]
pub enum DLine {
    /// The same on both sides.
    Same(String),
    /// Only on the left side.
    Left(String),
    /// Only on the right side.
    Right(String),
    /// A run of same lines left out.
    Skipped(usize),
}

/// A row of a binary comparison: its offset and up to 16 bytes from each side.
#[derive(Clone, Debug, PartialEq)]
pub struct HexRow {
    pub offset: u64,
    pub left: Vec<u8>,
    pub right: Vec<u8>,
}

/// What differs inside two files.
#[derive(Clone, Debug, PartialEq)]
pub enum Diff {
    /// Line by line, with a few same lines around each change.
    Text { lines: Vec<DLine>, left_only: usize, right_only: usize, spots: Vec<bool> },
    /// Byte by byte: the first rows that differ, and how many bytes differ in all (in the
    /// part both have).
    Binary { rows: Vec<HexRow>, differing: u64, compared: u64, left_len: u64, right_len: u64, spots: Vec<bool> },
    /// Can't be shown (too big, unreadable): why.
    None(String),
}

/// Where in a file the changes are: this many equal parts, each changed or not.
pub const SPOTS: usize = 512;

/// The part of [`SPOTS`] that `at` (of `total`) falls in.
fn spot(at: u64, total: u64) -> usize {
    ((at as u128 * SPOTS as u128 / total.max(1) as u128) as usize).min(SPOTS - 1)
}

/// Mark the parts that `from..to` (of `total`) covers: at least one.
fn mark(spots: &mut [bool], from: u64, to: u64, total: u64) {
    let a = spot(from, total);
    let b = ((to as u128 * SPOTS as u128).div_ceil(total.max(1) as u128) as usize).clamp(a + 1, SPOTS);
    spots[a..b].iter_mut().for_each(|s| *s = true);
}

/// Text files up to this size are diffed line by line.
const TEXT_MAX: u64 = 2 * 1024 * 1024;
/// Binary files are compared up to this many bytes.
const BINARY_MAX: u64 = 512 * 1024 * 1024;
/// Rows of a binary comparison kept.
const HEX_ROWS: usize = 200;
/// Same lines kept around a change.
const CONTEXT: usize = 3;
/// Above this many cells (lines × lines), the middle part is shown as replaced whole.
const LCS_MAX: usize = 4_000_000;

/// The differences between two files.
pub fn diff(left: &Path, right: &Path) -> Diff {
    let (Ok(lm), Ok(rm)) = (std::fs::metadata(left), std::fs::metadata(right)) else { return Diff::None("can't read both files".into()) };
    if lm.len() <= TEXT_MAX && rm.len() <= TEXT_MAX {
        let (Ok(a), Ok(b)) = (std::fs::read(left), std::fs::read(right)) else { return Diff::None("can't read both files".into()) };
        if !a.contains(&0)
            && !b.contains(&0)
            && let (Ok(a), Ok(b)) = (std::str::from_utf8(&a), std::str::from_utf8(&b))
        {
            return text_diff(a, b);
        }
    }
    binary_diff(left, right, lm.len(), rm.len())
}

/// Lines of two texts compared: the common start and end trimmed, the rest by longest
/// common subsequence (or replaced whole, when that would be too big).
pub fn text_diff(a: &str, b: &str) -> Diff {
    let a: Vec<&str> = a.lines().collect();
    let b: Vec<&str> = b.lines().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (am, bm) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    let mut all: Vec<DLine> = a[..pre].iter().map(|l| DLine::Same(l.to_string())).collect();
    if am.len().saturating_mul(bm.len()) <= LCS_MAX {
        // lengths of common subsequences from (i, j) on
        let (n, m) = (am.len(), bm.len());
        let mut t = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[i * (m + 1) + j] = if am[i] == bm[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                all.push(DLine::Same(am[i].to_string()));
                i += 1;
                j += 1;
            } else if i < n && (j == m || t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1]) {
                // the left line first, then the right one replacing it
                all.push(DLine::Left(am[i].to_string()));
                i += 1;
            } else {
                all.push(DLine::Right(bm[j].to_string()));
                j += 1;
            }
        }
    } else {
        all.extend(am.iter().map(|l| DLine::Left(l.to_string())));
        all.extend(bm.iter().map(|l| DLine::Right(l.to_string())));
    }
    all.extend(a[a.len() - suf..].iter().map(|l| DLine::Same(l.to_string())));
    let mut spots = vec![false; SPOTS];
    for (i, l) in all.iter().enumerate() {
        if !matches!(l, DLine::Same(_)) {
            mark(&mut spots, i as u64, i as u64 + 1, all.len() as u64);
        }
    }
    let left_only = all.iter().filter(|l| matches!(l, DLine::Left(_))).count();
    let right_only = all.iter().filter(|l| matches!(l, DLine::Right(_))).count();
    // same lines far from any change are left out
    let changed: Vec<bool> = all.iter().map(|l| !matches!(l, DLine::Same(_))).collect();
    let last = all.len().saturating_sub(1);
    let near = |i: usize| (i.saturating_sub(CONTEXT)..=(i + CONTEXT).min(last)).any(|k| changed[k]);
    let mut lines = Vec::new();
    let mut skipped = 0;
    for (i, l) in all.into_iter().enumerate() {
        if matches!(l, DLine::Same(_)) && !near(i) {
            skipped += 1;
            continue;
        }
        if skipped > 0 {
            lines.push(DLine::Skipped(skipped));
            skipped = 0;
        }
        lines.push(l);
    }
    if skipped > 0 {
        lines.push(DLine::Skipped(skipped));
    }
    Diff::Text { lines, left_only, right_only, spots }
}

/// A line in pieces, each with whether it changed.
pub type Marked = Vec<(String, bool)>;

/// Two versions of a line compared by words: each as its pieces (words, runs of spaces,
/// single other characters) and whether the piece is changed (not in the other one).
pub fn word_marks(a: &str, b: &str) -> (Marked, Marked) {
    fn pieces(s: &str) -> Vec<&str> {
        let mut out = Vec::new();
        let mut start = 0;
        let kind = |c: char| if c.is_alphanumeric() || c == '_' { 0 } else if c.is_whitespace() { 1 } else { 2 };
        let mut prev: Option<u8> = None;
        for (i, c) in s.char_indices() {
            let k = kind(c);
            // words and spaces run on; anything else is a piece of its own
            if prev.is_some() && (Some(k) != prev || k == 2) {
                out.push(&s[start..i]);
                start = i;
            }
            prev = Some(k);
        }
        if start < s.len() {
            out.push(&s[start..]);
        }
        out
    }
    let (pa, pb) = (pieces(a), pieces(b));
    let (n, m) = (pa.len(), pb.len());
    // too long to compare: all changed
    if n.saturating_mul(m) > 250_000 {
        return (pa.iter().map(|p| (p.to_string(), true)).collect(), pb.iter().map(|p| (p.to_string(), true)).collect());
    }
    let mut t = vec![0u32; (n + 1) * (m + 1)];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            t[i * (m + 1) + j] = if pa[i] == pb[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
        }
    }
    let (mut ka, mut kb) = (vec![true; n], vec![true; m]);
    let (mut i, mut j) = (0, 0);
    while i < n && j < m {
        if pa[i] == pb[j] {
            (ka[i], kb[j]) = (false, false);
            i += 1;
            j += 1;
        } else if t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    let marked = |p: &[&str], k: Vec<bool>| p.iter().zip(k).map(|(p, k)| (p.to_string(), k)).collect();
    (marked(&pa, ka), marked(&pb, kb))
}

fn binary_diff(left: &Path, right: &Path, left_len: u64, right_len: u64) -> Diff {
    use std::io::Read;
    let (Ok(mut a), Ok(mut b)) = (std::fs::File::open(left), std::fs::File::open(right)) else { return Diff::None("can't read both files".into()) };
    let both = left_len.min(right_len).min(BINARY_MAX);
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let (mut rows, mut differing, mut at) = (Vec::new(), 0u64, 0u64);
    let total = left_len.max(right_len);
    let mut spots = vec![false; SPOTS];
    // what only the longer one has differs
    if both < total {
        spots[spot(both, total)..].iter_mut().for_each(|s| *s = true);
    }
    while at < both {
        let want = ((both - at) as usize).min(ba.len());
        if a.read_exact(&mut ba[..want]).is_err() || b.read_exact(&mut bb[..want]).is_err() {
            return Diff::None("can't read both files".into());
        }
        if ba[..want] != bb[..want] {
            for (k, (ca, cb)) in ba[..want].chunks(16).zip(bb[..want].chunks(16)).enumerate() {
                let d = ca.iter().zip(cb).filter(|(x, y)| x != y).count() as u64;
                if d > 0 {
                    differing += d;
                    let from = at + k as u64 * 16;
                    mark(&mut spots, from, from + 16, total);
                    if rows.len() < HEX_ROWS {
                        rows.push(HexRow { offset: at + k as u64 * 16, left: ca.to_vec(), right: cb.to_vec() });
                    }
                }
            }
        }
        at += want as u64;
    }
    Diff::Binary { rows, differing, compared: both, left_len, right_len, spots }
}

#[cfg(test)]
mod diff_tests {
    use super::*;

    #[test]
    fn text_lines_by_side() {
        let a = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight\nnine\nten\n";
        let b = "one\ntwo\nthree\nfour\nfive\nsix\nSEVEN\neight\nnine\nten\neleven\n";
        let Diff::Text { lines, left_only, right_only, spots } = text_diff(a, b) else { panic!() };
        assert_eq!((left_only, right_only), (1, 2));
        assert!(lines.contains(&DLine::Left("seven".into())) && lines.contains(&DLine::Right("SEVEN".into())) && lines.contains(&DLine::Right("eleven".into())));
        // far from the changes: left out, counted
        assert_eq!(lines[0], DLine::Skipped(3));
        assert!(lines.contains(&DLine::Same("four".into())), "context around the change");
        // where: the change near line 7 of 12, and the end; not the start
        assert!(spots[spot(6, 12)] && spots[SPOTS - 1] && !spots[0]);
    }

    #[test]
    fn changed_words_marked() {
        let (a, b) = word_marks(r#"<List Target="x" Version="10.0">"#, r#"<List Sneeky="Test" Target="x" Version="10.0">"#);
        let changed = |v: &[(String, bool)]| v.iter().filter(|(_, k)| *k).map(|(p, _)| p.as_str()).collect::<String>();
        assert_eq!(changed(&a), "");
        assert_eq!(changed(&b), r#"Sneeky="Test" "#);
        let (a, b) = word_marks("size = 10", "size = 12");
        assert_eq!((changed(&a), changed(&b)), ("10".into(), "12".into()));
        // the left line comes before the right one replacing it
        let Diff::Text { lines, .. } = text_diff("a\nold\nz\n", "a\nnew\nz\n") else { panic!() };
        assert_eq!(lines[1..3], [DLine::Left("old".into()), DLine::Right("new".into())]);
    }

    #[test]
    fn binary_bytes_by_row() {
        let d = tempfile::tempdir().unwrap();
        let (l, r) = (d.path().join("a.bin"), d.path().join("b.bin"));
        let mut a = vec![0u8; 100];
        a[0] = 0xff;
        let mut b = a.clone();
        b[40] = 1;
        b[41] = 2;
        a.push(9);
        std::fs::write(&l, &a).unwrap();
        std::fs::write(&r, &b).unwrap();
        let Diff::Binary { rows, differing, compared, left_len, right_len, spots } = diff(&l, &r) else { panic!() };
        assert_eq!((differing, compared, left_len, right_len), (2, 100, 101, 100));
        // where: around byte 40 of 101, and the last byte (only the left has it)
        assert!(spots[spot(32, 101)] && spots[SPOTS - 1] && !spots[spot(70, 101)]);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].offset, 32);
        // text with a NUL byte counts as binary; plain text is diffed by lines
        std::fs::write(&l, "a\nb\n").unwrap();
        std::fs::write(&r, "a\nc\n").unwrap();
        assert!(matches!(diff(&l, &r), Diff::Text { .. }));
    }
}
