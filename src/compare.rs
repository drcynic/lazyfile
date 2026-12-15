//! Comparing two folder trees (`:compare`, see `agentic/plans/compare-sync.md`): every
//! relative path with its state on each side. Reading only: nothing is changed here.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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

impl State {
    pub fn symbol(self) -> &'static str {
        match self {
            State::Same => "=",
            State::Left => "→",
            State::Right => "←",
            State::Differs => "≠",
        }
    }
}

/// A relative path and its two sides (None: not there).
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// With `/` between parts; no trailing slash.
    pub rel: String,
    pub left: Option<Meta>,
    pub right: Option<Meta>,
    pub state: State,
}

impl Row {
    pub fn is_dir(&self) -> bool {
        self.left.as_ref().or(self.right.as_ref()).is_some_and(|m| m.is_dir)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Options {
    /// Compare by size only.
    pub ignore_dates: bool,
}

/// What a comparison found.
#[derive(Debug, Default)]
pub struct Outcome {
    pub rows: Vec<Row>,
    /// Folders left out by name (`search_skip`): relative paths.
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
pub fn state_of(l: &Meta, r: &Meta, opts: Options) -> State {
    if l.is_dir != r.is_dir {
        return State::Differs;
    }
    let same_size = l.size == r.size;
    if opts.ignore_dates {
        return if same_size { State::Same } else { State::Differs };
    }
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

/// The items of a folder by name (links are left out: never followed).
fn read(dir: &Path) -> Option<BTreeMap<String, Meta>> {
    let rd = std::fs::read_dir(dir).ok()?;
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

/// Files and bytes below a folder (only on one side), counting into `seen`.
fn total(dir: &Path, skip: &[String], seen: &AtomicU64) -> (u64, u64) {
    let (mut files, mut bytes) = (0, 0);
    if let Some(items) = read(dir) {
        for (name, m) in items {
            if m.is_dir {
                if !skip.contains(&name) {
                    let (f, b) = total(&dir.join(&name), skip, seen);
                    files += f;
                    bytes += b;
                }
            } else {
                files += 1;
                bytes += m.size;
                seen.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
    (files, bytes)
}

/// Compare the trees below `left` and `right`. `seen` counts the items looked at (for a
/// progress line); `stop` set ends it early (None then).
pub fn compare(left: &Path, right: &Path, opts: Options, skip: &[String], seen: &AtomicU64, stop: &dyn Fn() -> bool) -> Option<Outcome> {
    let mut out = Outcome::default();
    walk(left, right, "", opts, skip, seen, stop, &mut out)?;
    Some(out)
}

#[allow(clippy::too_many_arguments)]
fn walk(left: &Path, right: &Path, rel: &str, opts: Options, skip: &[String], seen: &AtomicU64, stop: &dyn Fn() -> bool, out: &mut Outcome) -> Option<()> {
    if stop() {
        return None;
    }
    let (Some(l), Some(r)) = (read(left), read(right)) else {
        out.unreadable.push(if rel.is_empty() { ".".into() } else { rel.to_string() });
        return Some(());
    };
    let mut names: Vec<&String> = l.keys().chain(r.keys()).collect();
    names.sort_by(|a, b| crate::listing::natural_cmp(a, b));
    names.dedup();
    let join = |n: &str| if rel.is_empty() { n.to_string() } else { format!("{rel}/{n}") };
    // files first, then folders (as the list shows them: a folder's rows after it)
    let mut folders = Vec::new();
    for n in names {
        let (lm, rm) = (l.get(n), r.get(n));
        let is_dir = lm.or(rm).is_some_and(|m| m.is_dir);
        if is_dir && skip.contains(n) {
            out.skipped.push(join(n));
            continue;
        }
        seen.fetch_add(1, Ordering::Relaxed);
        match (lm, rm) {
            (Some(a), Some(b)) if a.is_dir && b.is_dir => folders.push(n.clone()),
            (Some(a), Some(b)) => out.rows.push(Row { rel: join(n), left: Some(a.clone()), right: Some(b.clone()), state: state_of(a, b, opts) }),
            (Some(a), None) => {
                let mut a = a.clone();
                if a.is_dir {
                    (a.files, a.size) = total(&left.join(n), skip, seen);
                }
                out.rows.push(Row { rel: join(n), left: Some(a), right: None, state: State::Left });
            }
            (None, Some(b)) => {
                let mut b = b.clone();
                if b.is_dir {
                    (b.files, b.size) = total(&right.join(n), skip, seen);
                }
                out.rows.push(Row { rel: join(n), left: None, right: Some(b), state: State::Right });
            }
            (None, None) => {}
        }
    }
    for n in folders {
        walk(&left.join(&n), &right.join(&n), &join(&n), opts, skip, seen, stop, out)?;
    }
    Some(())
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
        // only on the right; a folder only on the left, counted as one row
        std::fs::write(r.join("extra.txt"), "x").unwrap();
        std::fs::create_dir_all(l.join("photos/2026")).unwrap();
        std::fs::write(l.join("photos/a.jpg"), "12345").unwrap();
        std::fs::write(l.join("photos/2026/b.jpg"), "123").unwrap();
        // skipped by name, on both sides
        std::fs::write(l.join(".git/HEAD"), "ref").unwrap();

        let seen = AtomicU64::new(0);
        let skip = vec![".git".to_string()];
        let o = compare(&l, &r, Options::default(), &skip, &seen, &|| false).unwrap();
        let st = |rel: &str| o.rows.iter().find(|x| x.rel == rel).map(|x| x.state);
        assert_eq!(st("same.txt"), Some(State::Same));
        assert_eq!(st("docs/notes.txt"), Some(State::Left));
        assert_eq!(st("photo-001.jpg"), Some(State::Same), "whole hours apart, same size");
        assert_eq!(st("odd.bin"), Some(State::Differs));
        assert_eq!(st("extra.txt"), Some(State::Right));
        let photos = o.rows.iter().find(|x| x.rel == "photos").unwrap();
        assert_eq!((photos.state, photos.left.as_ref().map(|m| (m.files, m.size))), (State::Left, Some((2, 8))));
        assert!(o.rows.iter().all(|x| !x.rel.starts_with("photos/")), "one row for the folder");
        assert_eq!(o.skipped, vec![".git".to_string()]);
        assert!(seen.load(Ordering::Relaxed) > 0);
        // dates ignored: the newer file differs by size, the odd one too
        let o = compare(&l, &r, Options { ignore_dates: true }, &skip, &seen, &|| false).unwrap();
        let st = |rel: &str| o.rows.iter().find(|x| x.rel == rel).map(|x| x.state);
        assert_eq!(st("docs/notes.txt"), Some(State::Differs));
        assert_eq!(st("same.txt"), Some(State::Same));
        // stopped: nothing
        assert!(compare(&l, &r, Options::default(), &skip, &seen, &|| true).is_none());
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
