//! A drive's index (opt-in, config `index`): every folder with its files (name, size,
//! date), so folder sizes and stats show at once on a drive that is slow to read
//! (exFAT needs minutes to list a few hundred thousand files).
//!
//! - Kept on this computer, one file per file system (named after its UUID), never on
//!   the drive: gzip-compressed text, one line per folder and per file.
//! - Filled and corrected by the size scanner: every folder it reads replaces its entry;
//!   subfolders that are gone are dropped with everything below them.
//! - Read when the drive appears, saved when it goes and on quit.
//! - What comes from the index is an estimate until the scanner confirms it.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::sizes::Stats;

const HEADER: &str = "#lazyfile-index 1";

#[derive(Clone, Debug, PartialEq)]
pub struct FileRec {
    pub name: String,
    pub size: u64,
    /// Modified, in milliseconds since 1970.
    pub mtime: i64,
}

/// One folder: its date (milliseconds since 1970), its files, its subfolders' names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Dir {
    pub mtime: i64,
    pub files: Vec<FileRec>,
    pub subdirs: Vec<String>,
}

pub struct Index {
    /// Where the drive is mounted now.
    pub root: PathBuf,
    /// Where the index is kept.
    pub file: PathBuf,
    /// Folders by their path inside the drive ("" is the drive's top folder).
    pub dirs: HashMap<PathBuf, Dir>,
    /// When the index file was last written (None: no file yet).
    pub saved: Option<SystemTime>,
    /// Changed since read or saved.
    pub dirty: bool,
    /// When this session started using it.
    pub attached: std::time::Instant,
}

impl Index {
    /// Read the index kept in `file` for the drive mounted at `root` (empty if there is
    /// none or it can't be read).
    pub fn load(root: &Path, file: &Path) -> Index {
        let mut ix = Index { root: root.to_path_buf(), file: file.to_path_buf(), dirs: HashMap::new(), saved: None, dirty: false, attached: std::time::Instant::now() };
        let Ok(f) = std::fs::File::open(file) else { return ix };
        ix.saved = f.metadata().and_then(|m| m.modified()).ok();
        let mut lines = BufReader::new(flate2::read::GzDecoder::new(f)).lines();
        if lines.next().and_then(Result::ok).as_deref() != Some(HEADER) {
            return Index { saved: None, ..ix };
        }
        let mut cur: Option<PathBuf> = None;
        for line in lines {
            let Ok(line) = line else { break };
            let mut it = line.splitn(4, '\t');
            match (it.next(), it.next(), it.next(), it.next()) {
                (Some("D"), Some(mtime), Some(rel), None) => {
                    let rel = PathBuf::from(unescape(rel));
                    ix.dirs.insert(rel.clone(), Dir { mtime: mtime.parse().unwrap_or(0), ..Dir::default() });
                    cur = Some(rel);
                }
                (Some("F"), Some(size), Some(mtime), Some(name)) => {
                    if let Some(d) = cur.as_ref().and_then(|c| ix.dirs.get_mut(c)) {
                        d.files.push(FileRec { name: unescape(name), size: size.parse().unwrap_or(0), mtime: mtime.parse().unwrap_or(0) });
                    }
                }
                _ => {}
            }
        }
        // the subfolders, from the folders' paths
        let rels: Vec<PathBuf> = ix.dirs.keys().filter(|r| !r.as_os_str().is_empty()).cloned().collect();
        for rel in rels {
            if let (Some(parent), Some(name)) = (rel.parent(), rel.file_name())
                && let Some(p) = ix.dirs.get_mut(parent)
            {
                p.subdirs.push(name.to_string_lossy().into_owned());
            }
        }
        ix
    }

    /// Write the index if it changed (to a temporary file first, then renamed).
    pub fn save(&mut self) -> std::io::Result<()> {
        if !self.dirty {
            return Ok(());
        }
        if let Some(d) = self.file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self.file.with_extension("tmp");
        {
            let mut w = BufWriter::new(flate2::write::GzEncoder::new(std::fs::File::create(&tmp)?, flate2::Compression::fast()));
            writeln!(w, "{HEADER}")?;
            let mut rels: Vec<&PathBuf> = self.dirs.keys().collect();
            rels.sort();
            for rel in rels {
                let d = &self.dirs[rel];
                writeln!(w, "D\t{}\t{}", d.mtime, escape(&rel.to_string_lossy()))?;
                for f in &d.files {
                    writeln!(w, "F\t{}\t{}\t{}", f.size, f.mtime, escape(&f.name))?;
                }
            }
            w.into_inner().map_err(|e| e.into_error())?.finish()?;
        }
        std::fs::rename(&tmp, &self.file)?;
        self.saved = Some(SystemTime::now());
        self.dirty = false;
        Ok(())
    }

    /// A folder as just read: replaces its entry; subfolders no longer there are dropped
    /// with everything below them.
    pub fn update(&mut self, rel: &Path, dir: Dir) {
        if let Some(old) = self.dirs.get(rel) {
            if *old == dir {
                return;
            }
            let gone: Vec<PathBuf> = old.subdirs.iter().filter(|s| !dir.subdirs.contains(s)).map(|s| rel.join(s)).collect();
            for g in gone {
                self.remove_tree(&g);
            }
        }
        // a new folder: its parent (if known) gets it as a subfolder
        if !self.dirs.contains_key(rel)
            && let (Some(parent), Some(name)) = (rel.parent().filter(|_| !rel.as_os_str().is_empty()), rel.file_name())
            && let Some(p) = self.dirs.get_mut(parent)
        {
            let name = name.to_string_lossy().into_owned();
            if !p.subdirs.contains(&name) {
                p.subdirs.push(name);
            }
        }
        self.dirs.insert(rel.to_path_buf(), dir);
        self.dirty = true;
    }

    fn remove_tree(&mut self, rel: &Path) {
        let mut stack = vec![rel.to_path_buf()];
        while let Some(r) = stack.pop() {
            if let Some(d) = self.dirs.remove(&r) {
                stack.extend(d.subdirs.iter().map(|s| r.join(s)));
            }
        }
    }

    /// The path inside the drive of an absolute path on it.
    /// The whole drive is in it: its top folder is (a folder goes in once all below
    /// it has been counted).
    pub fn complete(&self) -> bool {
        self.dirs.contains_key(Path::new(""))
    }

    /// The folder at `rel` is in it, as it was at `mtime`.
    pub fn has(&self, rel: &Path, mtime: i64) -> bool {
        self.dirs.get(rel).is_some_and(|d| d.mtime == mtime)
    }

    pub fn rel<'a>(&self, p: &'a Path) -> Option<&'a Path> {
        p.strip_prefix(&self.root).ok()
    }

    /// Every folder's total (bytes, files), counting what's below it.
    pub fn totals(&self) -> HashMap<PathBuf, (u64, u64)> {
        let mut out: HashMap<PathBuf, (u64, u64)> = HashMap::with_capacity(self.dirs.len());
        // children before parents: deepest paths first
        let mut rels: Vec<&PathBuf> = self.dirs.keys().collect();
        rels.sort_by_key(|r| std::cmp::Reverse(r.components().count()));
        for rel in rels {
            let d = &self.dirs[rel];
            let mut t = (d.files.iter().map(|f| f.size).sum::<u64>(), d.files.len() as u64);
            for s in &d.subdirs {
                if let Some(c) = out.get(&rel.join(s)) {
                    t.0 += c.0;
                    t.1 += c.1;
                }
            }
            out.insert(rel.clone(), t);
        }
        out
    }

    /// Everything below `rel` as search items (path relative to `rel`, folder?, size),
    /// folder by folder from the top as the search lists them; at most `max`. Hidden
    /// names (`.`) left out unless `hidden`, and the folders search never enters.
    pub fn items(&self, rel: &Path, hidden: bool, max: usize) -> Vec<crate::search::Item> {
        let mut out = Vec::new();
        let mut queue = std::collections::VecDeque::from([PathBuf::new()]);
        let skip = |n: &str| (!hidden && n.starts_with('.')) || crate::search::SKIP.contains(&n);
        while let Some(sub) = queue.pop_front() {
            let Some(d) = self.dirs.get(&rel.join(&sub)) else { continue };
            for s in d.subdirs.iter().filter(|s| !skip(s)) {
                let child = sub.join(s);
                out.push((child.to_string_lossy().into_owned(), true, 0));
                queue.push_back(child);
            }
            for f in d.files.iter().filter(|f| !skip(&f.name)) {
                out.push((sub.join(&f.name).to_string_lossy().into_owned(), false, f.size));
            }
            if out.len() >= max {
                out.truncate(max);
                break;
            }
        }
        out
    }

    /// What the folder holds (by extension, by size), from the index; None if the folder
    /// isn't in it.
    pub fn stats(&self, rel: &Path) -> Option<Stats> {
        if !self.dirs.contains_key(rel) {
            // not finished (a count stopped inside it): what's there below it
            let mut st = Stats::default();
            for (r, d) in &self.dirs {
                if r.starts_with(rel) {
                    for f in &d.files {
                        st.add(&f.name, f.size);
                    }
                }
            }
            return (!st.exts.is_empty()).then_some(st);
        }
        let mut st = Stats::default();
        let mut stack = vec![rel.to_path_buf()];
        while let Some(r) = stack.pop() {
            let Some(d) = self.dirs.get(&r) else { continue };
            for f in &d.files {
                st.add(&f.name, f.size);
            }
            stack.extend(d.subdirs.iter().map(|s| r.join(s)));
        }
        Some(st)
    }
}

/// Whether a drive gets an index: a pattern with a `/` is matched against where it's
/// mounted, one without against its name; `*` stands for anything, `?` for one character.
pub fn wanted(patterns: &[String], root: &Path, label: &str) -> bool {
    patterns.iter().any(|p| if p.contains('/') { glob(p.trim_end_matches('/'), &root.to_string_lossy()) } else { glob(p, label) })
}

pub fn glob(pat: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (pat.chars().collect(), s.chars().collect());
    // classic two-pointer wildcard match
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < s.len() {
        if i < p.len() && (p[i] == '?' || p[i] == s[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(st) = star {
            i = st + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

fn escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => o.push_str("\\\\"),
            '\t' => o.push_str("\\t"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            c => o.push(c),
        }
    }
    o
}

fn unescape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            o.push(c);
            continue;
        }
        match it.next() {
            Some('t') => o.push('\t'),
            Some('n') => o.push('\n'),
            Some('r') => o.push('\r'),
            Some(c) => o.push(c),
            None => o.push('\\'),
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, size: u64) -> FileRec {
        FileRec { name: name.into(), size, mtime: 5 }
    }

    #[test]
    fn saved_and_read_back_with_odd_names() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("index/abcd.gz");
        let mut ix = Index::load(Path::new("/media/drive"), &file);
        assert!(ix.dirs.is_empty() && ix.saved.is_none());
        ix.update(Path::new(""), Dir { mtime: 1, files: vec![f("top.txt", 10)], subdirs: vec!["a b".into()] });
        ix.update(Path::new("a b"), Dir { mtime: 2, files: vec![f("tab\there.jpg", 100), f("back\\slash\nnew", 7)], subdirs: vec![] });
        ix.save().unwrap();
        let back = Index::load(Path::new("/elsewhere"), &file);
        assert!(back.saved.is_some());
        assert_eq!(back.dirs, ix.dirs);
        assert_eq!(back.root, Path::new("/elsewhere"), "matched by file system, not mount point");
    }

    #[test]
    fn totals_stats_and_vanished_folders() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = Index::load(Path::new("/m"), &d.path().join("x.gz"));
        ix.update(Path::new(""), Dir { mtime: 1, files: vec![f("a.jpg", 10)], subdirs: vec!["p".into(), "q".into()] });
        ix.update(Path::new("p"), Dir { mtime: 1, files: vec![f("b.jpg", 100), f("c.txt", 1)], subdirs: vec!["deep".into()] });
        ix.update(Path::new("p/deep"), Dir { mtime: 1, files: vec![f("d.txt", 1000)], subdirs: vec![] });
        ix.update(Path::new("q"), Dir { mtime: 1, files: vec![], subdirs: vec![] });
        let t = ix.totals();
        assert_eq!(t[Path::new("")], (1111, 4));
        assert_eq!(t[Path::new("p")], (1101, 3));
        let st = ix.stats(Path::new("")).unwrap();
        assert_eq!(st.exts.get("jpg").or(st.exts.get(".jpg")).copied(), Some((2, 110)));
        // p/deep is gone: read again, p no longer has it
        ix.update(Path::new("p"), Dir { mtime: 2, files: vec![f("b.jpg", 100)], subdirs: vec![] });
        assert!(!ix.dirs.contains_key(Path::new("p/deep")));
        assert_eq!(ix.totals()[Path::new("")], (110, 2));
        // a new folder joins its parent
        ix.update(Path::new("q/new"), Dir { mtime: 3, files: vec![f("e", 5)], subdirs: vec![] });
        assert_eq!(ix.totals()[Path::new("")], (115, 3));
    }

    #[test]
    fn search_items_folder_by_folder() {
        let d = tempfile::tempdir().unwrap();
        let mut ix = Index::load(Path::new("/m"), &d.path().join("x.gz"));
        ix.update(Path::new(""), Dir { mtime: 1, files: vec![f("top", 1)], subdirs: vec!["p".into(), ".hid".into()] });
        ix.update(Path::new("p"), Dir { mtime: 1, files: vec![f("x.jpg", 7)], subdirs: vec!["node_modules".into()] });
        ix.update(Path::new(".hid"), Dir { mtime: 1, files: vec![f("secret", 1)], subdirs: vec![] });
        ix.update(Path::new("p/node_modules"), Dir { mtime: 1, files: vec![f("junk", 1)], subdirs: vec![] });
        let names = |v: Vec<crate::search::Item>| v.into_iter().map(|i| (i.0, i.1, i.2)).collect::<Vec<_>>();
        assert_eq!(names(ix.items(Path::new(""), false, 100)), vec![("p".into(), true, 0), ("top".into(), false, 1), ("p/x.jpg".into(), false, 7)]);
        assert_eq!(names(ix.items(Path::new("p"), false, 100)), vec![("x.jpg".into(), false, 7)], "relative to where the search starts");
        assert_eq!(ix.items(Path::new(""), true, 100).len(), 5, "hidden ones too");
        assert_eq!(ix.items(Path::new(""), false, 1).len(), 1, "at most max");
    }

    #[test]
    fn which_drives_get_an_index() {
        let pats = vec!["/run/media/*/Backup*".to_string(), "Archive".to_string()];
        assert!(wanted(&pats, Path::new("/run/media/me/Backup-2"), "Backup-2"));
        assert!(wanted(&pats, Path::new("/mnt/x"), "Archive"));
        assert!(!wanted(&pats, Path::new("/run/media/me/Stick"), "Stick"));
        assert!(!wanted(&[], Path::new("/run/media/me/Backup"), "Backup"));
        assert!(glob("a*c", "abbbc") && glob("a?c", "abc") && !glob("a?c", "ac") && glob("*", ""));
    }
}
