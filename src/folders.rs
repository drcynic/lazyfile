//! The folder index: every folder below home and the bookmarks (to a depth, skipping
//! hidden folders and the config's `folder_index_skip`), so the jump list can find a
//! folder by name that was never visited (`agentic/plans/navigation.md`).
//!
//! - Walked in a worker at start when it is older than [`STALE`], and again while
//!   lazyfile runs; corrected by every folder lazyfile lists.
//! - Kept in the state folder as text: a header, then one folder per line with its date.
//! - Only folder names and dates, on this computer. Never blocks: a missing or stale
//!   index only means fewer matches.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const HEADER: &str = "#lazyfile-folders 1";
/// Folder names the walk never goes into: build output, caches, the system's (the config's
/// `folder_index_skip` says otherwise; this is its default).
pub const SKIP: &[&str] = &["node_modules", "target", "obj", "build", "dist", "__pycache__", "venv", "AppData", "Library"];
/// How deep below a root the walk goes.
pub const DEPTH: usize = 8;
/// The most folders kept (the walk stops there).
pub const CAP: usize = 300_000;
/// An index older than this is walked again (seconds).
pub const STALE: u64 = 6 * 3600;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderIndex {
    /// Each folder and when it changed (seconds since 1970).
    pub folders: BTreeMap<PathBuf, u64>,
    /// When the last walk ended (seconds since 1970; 0: never).
    pub walked: u64,
    /// Changed since it was read or saved.
    pub dirty: bool,
}

/// A folder name the walk never goes into: hidden, or in `skip` (any case).
pub fn skipped(name: &str, skip: &[String]) -> bool {
    name.starts_with('.') || skip.iter().any(|s| s.eq_ignore_ascii_case(name))
}

fn secs(t: std::time::SystemTime) -> u64 {
    t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Every folder below `roots` (the roots too), at most `depth` down and `cap` in all;
/// symlinks are never followed. Stops early (with what it has) when `stop` is set.
pub fn walk(roots: &[PathBuf], skip: &[String], depth: usize, cap: usize, stop: &AtomicBool) -> BTreeMap<PathBuf, u64> {
    let mut out = BTreeMap::new();
    let mut stack: Vec<(PathBuf, usize)> = roots.iter().filter(|r| r.is_dir()).map(|r| (r.clone(), 0)).collect();
    while let Some((dir, d)) = stack.pop() {
        if out.len() >= cap || stop.load(Ordering::Relaxed) {
            break;
        }
        let mtime = std::fs::symlink_metadata(&dir).and_then(|m| m.modified()).map_or(0, secs);
        out.insert(dir.clone(), mtime);
        if d >= depth {
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            // (the entry's own type: a link to a folder is not walked into)
            if !e.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            if skipped(&e.file_name().to_string_lossy(), skip) {
                continue;
            }
            stack.push((e.path(), d + 1));
        }
    }
    out
}

impl FolderIndex {
    /// The default file, in the state folder.
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("folders.txt"))
    }

    /// Read from `file`; a missing or broken file is an empty index.
    pub fn load(file: &Path) -> FolderIndex {
        let Ok(f) = std::fs::File::open(file) else { return FolderIndex::default() };
        let mut lines = BufReader::new(f).lines().map_while(Result::ok);
        if lines.next().as_deref() != Some(HEADER) {
            return FolderIndex::default();
        }
        let walked = lines.next().and_then(|l| l.strip_prefix("walked ").and_then(|n| n.parse().ok())).unwrap_or(0);
        let folders = lines.filter_map(|l| l.split_once('\t').and_then(|(t, p)| Some((PathBuf::from(p), t.parse().ok()?)))).collect();
        FolderIndex { folders, walked, dirty: false }
    }

    /// Written whole (a temporary file, then renamed): never half an index.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension("tmp");
        {
            let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
            writeln!(w, "{HEADER}")?;
            writeln!(w, "walked {}", self.walked)?;
            for (p, t) in &self.folders {
                // (a path with a line break can't be kept: left out)
                let s = p.to_string_lossy();
                if !s.contains(['\n', '\r']) {
                    writeln!(w, "{t}\t{s}")?;
                }
            }
            w.flush()?;
        }
        std::fs::rename(&tmp, file)
    }

    /// `dir` was just listed with these subfolders (and dates): under a root, its entry
    /// is corrected (subfolders gone are dropped with everything below them; new ones
    /// added, unless hidden or skipped). Elsewhere nothing changes.
    pub fn correct(&mut self, dir: &Path, subfolders: &[(PathBuf, u64)], roots: &[PathBuf], skip: &[String]) {
        let Some(root) = roots.iter().filter(|r| dir.starts_with(r)).max_by_key(|r| r.as_os_str().len()) else { return };
        // too deep for the walk: left as the walk would
        let depth = dir.strip_prefix(root).map_or(0, |r| r.components().count());
        if depth >= DEPTH {
            return;
        }
        let gone: Vec<PathBuf> = self.folders.range(dir.to_path_buf()..).skip(1).map(|(p, _)| p).take_while(|p| p.starts_with(dir)).filter(|p| p.parent() == Some(dir) && !subfolders.iter().any(|(s, _)| s == *p)).cloned().collect();
        for g in gone {
            let below: Vec<PathBuf> = self.folders.range(g.clone()..).map(|(p, _)| p).take_while(|p| p.starts_with(&g)).cloned().collect();
            for p in below {
                self.folders.remove(&p);
            }
            self.dirty = true;
        }
        for (p, t) in subfolders {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if skipped(&name, skip) || self.folders.get(p) == Some(t) {
                continue;
            }
            self.folders.insert(p.clone(), *t);
            self.dirty = true;
        }
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "for the jump list (navigation stage 3)"))]
    /// The folders whose name matches `typed`, best first, `n` at most, ranked by
    /// [`crate::rank`]: the name, how far below a root, visited lately (`recent`, newest
    /// first), changed within a month.
    pub fn matching(&self, typed: &str, roots: &[PathBuf], recent: &[PathBuf], now: u64, n: usize) -> Vec<(PathBuf, f64)> {
        if typed.is_empty() {
            return Vec::new();
        }
        let mut v: Vec<(PathBuf, f64)> = self
            .folders
            .iter()
            .filter_map(|(p, t)| {
                let name = p.file_name()?.to_string_lossy();
                let text = crate::rank::text(&name, typed)?;
                // letters strewn through a name are too weak among thousands of folders
                if text <= crate::rank::LETTERS {
                    return None;
                }
                let depth = roots.iter().filter_map(|r| p.strip_prefix(r).ok()).map(|r| r.components().count()).min();
                let visited = recent.iter().position(|r| r == p).map(|i| (i, recent.len()));
                let lately = now.saturating_sub(*t) < 30 * 86_400;
                Some((p.clone(), text * crate::rank::folder(depth, visited, lately, crate::rank::is_hidden(&name))))
            })
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        v.truncate(n);
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(root: &Path, dirs: &[&str]) {
        for d in dirs {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
    }

    #[test]
    fn the_walk_skips_hidden_skipped_and_too_deep() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("home");
        tree(&r, &["docs/new-stuff", ".cache/x", "node_modules/y", "a/b/c/d/e"]);
        let stop = AtomicBool::new(false);
        let skip = vec!["node_modules".to_string()];
        let f = walk(std::slice::from_ref(&r), &skip, 3, CAP, &stop);
        assert!(f.contains_key(&r) && f.contains_key(&r.join("docs/new-stuff")));
        assert!(!f.keys().any(|p| p.starts_with(r.join(".cache")) || p.starts_with(r.join("node_modules"))));
        assert!(f.contains_key(&r.join("a/b/c")) && !f.contains_key(&r.join("a/b/c/d")), "three down at most");
        // the cap
        assert_eq!(walk(std::slice::from_ref(&r), &skip, 8, 3, &stop).len(), 3);
        // stopped: what it has
        stop.store(true, Ordering::Relaxed);
        assert!(walk(std::slice::from_ref(&r), &skip, 8, CAP, &stop).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_walk_never_follows_a_link() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("home");
        tree(&r, &["real/inside"]);
        std::os::unix::fs::symlink(r.join("real"), r.join("link")).unwrap();
        let f = walk(std::slice::from_ref(&r), &[], 8, CAP, &AtomicBool::new(false));
        assert!(!f.keys().any(|p| p.starts_with(r.join("link"))));
    }

    #[test]
    fn saved_and_read_back_and_a_broken_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("state/folders.txt");
        let mut ix = FolderIndex { walked: 42, ..Default::default() };
        ix.folders.insert(d.path().join("a b"), 7);
        ix.folders.insert(d.path().join("c"), 8);
        ix.save(&file).unwrap();
        assert_eq!(FolderIndex::load(&file), ix);
        std::fs::write(&file, "nonsense").unwrap();
        assert_eq!(FolderIndex::load(&file), FolderIndex::default());
        assert_eq!(FolderIndex::load(&d.path().join("missing")), FolderIndex::default());
    }

    #[test]
    fn a_listing_corrects_it() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("home");
        let mut ix = FolderIndex::default();
        for p in ["", "old", "old/deep", "keep", "older-sibling"] {
            ix.folders.insert(if p.is_empty() { r.clone() } else { r.join(p) }, 1);
        }
        let roots = vec![r.clone()];
        // listed: "old" is gone (with what was below it), "new" came, ".hidden" isn't kept
        ix.correct(&r, &[(r.join("keep"), 1), (r.join("older-sibling"), 1), (r.join("new"), 5), (r.join(".hidden"), 5)], &roots, &[]);
        assert!(ix.dirty);
        let keys: Vec<_> = ix.folders.keys().cloned().collect();
        assert_eq!(keys, [r.clone(), r.join("keep"), r.join("new"), r.join("older-sibling")]);
        // outside the roots: nothing
        let before = ix.clone();
        ix.correct(d.path(), &[(d.path().join("x"), 1)], &roots, &[]);
        assert_eq!(ix.folders, before.folders);
    }

    #[test]
    fn matching_ranks_by_name_place_and_visits() {
        let r = PathBuf::from("/home/u");
        let mut ix = FolderIndex::default();
        for p in ["new", "work/2024/new", "renewal", "a/b/c/d/e/new-stuff", ".newcache", "photos"] {
            ix.folders.insert(r.join(p), 0);
        }
        let roots = vec![r.clone()];
        let names = |v: Vec<(PathBuf, f64)>| v.into_iter().map(|(p, _)| p.strip_prefix(&r).unwrap().to_string_lossy().replace('\\', "/")).collect::<Vec<_>>();
        let got = names(ix.matching("new", &roots, &[], 100 * 86_400, 10));
        assert_eq!(got[0], "new", "{got:?}");
        assert!(!got.contains(&"photos".to_string()));
        assert_eq!(got.last().map(String::as_str), Some(".newcache"), "hidden last: {got:?}");
        // visited lately: first
        let got = names(ix.matching("new", &roots, &[r.join("work/2024/new")], 100 * 86_400, 10));
        assert_eq!(got[0], "work/2024/new");
        assert_eq!(ix.matching("new", &roots, &[], 0, 2).len(), 2);
        assert!(ix.matching("", &roots, &[], 0, 10).is_empty());
    }
}
