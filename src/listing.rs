//! Reading a folder: entries, sorting, sizes as text.
use crate::theme::{Kind, kind_of};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    /// Symlink whose target is missing.
    pub broken: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub kind: Kind,
    /// A folder known to have nothing in it (checked when listing).
    pub empty: bool,
}

impl Entry {
    pub fn from_path(path: &Path) -> Option<Entry> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let lmeta = std::fs::symlink_metadata(path).ok()?;
        let is_symlink = lmeta.file_type().is_symlink();
        let (meta, broken) = if is_symlink {
            match std::fs::metadata(path) {
                Ok(m) => (m, false),
                Err(_) => (lmeta, true),
            }
        } else {
            (lmeta, false)
        };
        let is_dir = meta.is_dir();
        Some(Entry {
            hidden: is_hidden(&name, &meta),
            kind: kind_of(&name, is_dir),
            name,
            path: path.to_path_buf(),
            is_dir,
            is_symlink,
            broken,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            empty: false,
        })
    }
}

#[cfg(windows)]
fn is_hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    name.starts_with('.') || meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
    Extension,
}

impl SortKey {
    pub fn next(self) -> SortKey {
        match self {
            SortKey::Name => SortKey::Modified,
            SortKey::Modified => SortKey::Size,
            SortKey::Size => SortKey::Extension,
            SortKey::Extension => SortKey::Name,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Modified => "date",
            SortKey::Size => "size",
            SortKey::Extension => "type",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize, serde::Serialize)]
pub struct Sort {
    pub key: SortKey,
    pub reverse: bool,
}

/// All entries of `dir` (hidden ones included; the view decides).
/// Folders beyond this many in one listing aren't checked for being empty.
const EMPTY_CHECKS: usize = 2000;

/// Which folders aren't checked for being empty: see [`empty_folders`].
pub fn read_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        // not a folder on disk: maybe one inside an archive
        Err(e) => {
            return match crate::archive::split(dir) {
                Some((archive, inner)) => crate::archive::read_dir(&archive, &inner, dir),
                None => Err(e),
            };
        }
    };
    for e in rd {
        let Ok(e) = e else { continue };
        if let Some(entry) = Entry::from_path(&e.path()) {
            out.push(entry);
        }
    }
    Ok(out)
}

/// The folders among `entries` that are empty (opening them yields nothing; symlinked
/// folders aren't entered), at most [`EMPTY_CHECKS`] looked at. Slow on some file
/// systems (exFAT reads a whole big folder for its first entry): run it in a worker.
/// Stops early (with what it found) once `wanted` says no: the list moved on.
pub fn empty_folders(entries: &[Entry], wanted: impl Fn() -> bool) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|e| e.is_dir && !e.is_symlink)
        .take(EMPTY_CHECKS)
        .take_while(|_| wanted())
        .filter(|e| std::fs::read_dir(&e.path).is_ok_and(|mut r| r.next().is_none()))
        .map(|e| e.path.clone())
        .collect()
}

/// Natural, case-insensitive comparison: "file2" before "file10".
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let (lx, ly) = (x.to_lowercase().next().unwrap_or(x), y.to_lowercase().next().unwrap_or(y));
                if lx != ly {
                    return lx.cmp(&ly);
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Folders first, then by the sort key. `size_of` gives folder sizes (if known).
pub fn sort_entries(entries: &mut [Entry], sort: Sort, size_of: &dyn Fn(&Entry) -> Option<u64>) {
    entries.sort_by(|a, b| {
        let dirs = b.is_dir.cmp(&a.is_dir);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        let o = match sort.key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            // newest first, biggest first: what one usually wants
            SortKey::Modified => b.modified.cmp(&a.modified).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Size => {
                let (sa, sb) = (size_of(a).unwrap_or(a.size), size_of(b).unwrap_or(b.size));
                sb.cmp(&sa).then_with(|| natural_cmp(&a.name, &b.name))
            }
            SortKey::Extension => {
                let ext = |e: &Entry| e.name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
                ext(a).cmp(&ext(b)).then_with(|| natural_cmp(&a.name, &b.name))
            }
        };
        if sort.reverse { o.reverse() } else { o }
    });
}

/// 1234 → "1.2K", in powers of 1024, at most 4 characters.
pub fn human_size(n: u64) -> String {
    // the same as the list's size column: powers of 1000, one decimal
    const UNITS: [&str; 6] = ["", "k", "M", "G", "T", "P"];
    if n < 1000 {
        return n.to_string();
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    // 999.97k rounds to "1000.0": that is 1.0M
    if v >= 999.95 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    format!("{v:.1}{}", UNITS[u])
}

/// A size to glance at (free space): whole units from 10 on ("463G"), one decimal below
/// ("1.4G").
pub fn rough_size(n: u64) -> String {
    let s = human_size(n);
    match s.split_once('.') {
        Some((whole, rest)) if whole.len() >= 2 => {
            // round, not cut: 463.6G is 464G
            let unit: String = rest.chars().filter(|c| !c.is_ascii_digit()).collect();
            let v: f64 = s.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0.0);
            let r = v.round() as u64;
            // 999.6M rounds up to the next unit: 1.0G
            const UNITS: [&str; 6] = ["", "k", "M", "G", "T", "P"];
            match UNITS.iter().position(|u| *u == unit) {
                Some(i) if r >= 1000 && i + 1 < UNITS.len() => format!("1.0{}", UNITS[i + 1]),
                _ => format!("{r}{unit}"),
            }
        }
        _ => s,
    }
}

/// "name (2).ext" style alternatives for a name that is taken.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    for i in 2.. {
        let p = dir.join(format!("{stem} ({i}){ext}"));
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rough_sizes_for_free_space() {
        assert_eq!(rough_size(463_200_000_000), "463G");
        assert_eq!(rough_size(463_600_000_000), "464G");
        assert_eq!(rough_size(16_100_000_000), "16G");
        assert_eq!(rough_size(1_400_000_000), "1.4G", "below 10: the decimal tells");
        assert_eq!(rough_size(999_700_000), "1.0G", "rounds up to the next unit");
        assert_eq!(rough_size(512), "512");
    }

    #[test]
    fn empty_folders_are_found() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("none")).unwrap();
        std::fs::create_dir_all(d.path().join("some/inner")).unwrap();
        std::fs::write(d.path().join("file"), "x").unwrap();
        let entries = read_dir(d.path()).unwrap();
        let found = empty_folders(&entries, || true);
        let empty = |n: &str| found.contains(&d.path().join(n));
        assert!(empty("none"));
        assert!(!empty("some"));
        assert!(!empty("file"));
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "file2", "File1", "a", "B"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a", "B", "File1", "file2", "file10"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0");
        assert_eq!(human_size(999), "999");
        assert_eq!(human_size(1000), "1.0k");
        assert_eq!(human_size(1536), "1.5k");
        assert_eq!(human_size(999_970), "1.0M");
        assert_eq!(human_size(105_000_000), "105.0M");
        assert_eq!(human_size(3_000_000_000), "3.0G");
    }

    #[test]
    fn free_names() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a.txt"));
        std::fs::write(d.path().join("a.txt"), "").unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a (2).txt"));
        std::fs::write(d.path().join("a (2).txt"), "").unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a (3).txt"));
        std::fs::create_dir(d.path().join("dir")).unwrap();
        assert_eq!(free_name(d.path(), "dir"), d.path().join("dir (2)"));
    }

    #[test]
    fn folders_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
        std::fs::create_dir(d.path().join("z")).unwrap();
        let mut e = read_dir(d.path()).unwrap();
        sort_entries(&mut e, Sort::default(), &|_| None);
        assert_eq!(e[0].name, "z");
        assert!(e[0].is_dir);
        assert_eq!(e[1].name, "a.txt");
    }
}
