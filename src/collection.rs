//! Collections: a list of real paths, from anywhere, browsed like a folder
//! (`agentic/plans/collections.md`).
//!
//! - A collection is a small text file, `name.collection`: a header line, then one path
//!   per line, in the order they came. lazyfile lists it like a folder; its rows are the
//!   real files, so moving, copying, renaming and trashing them act on the files.
//! - Removing a row from a collection (`uncollect`) never touches the file.
//! - A path that is gone shows dimmed ("gone") until removed: never an error.
//! - `collect` (the selection, a search's hits, a command's output, duplicate groups,
//!   piped paths) adds to the one collection, [`THE`] in the state folder; it lasts (Esc,
//!   leaving it, quitting keep it) until `drop_collection` trashes it. Any other collection
//!   file (one copied elsewhere, older ones) opens too.
use crate::listing::Entry;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

pub const EXT: &str = "collection";
const HEADER: &str = "#lazyfile-collection 1";
/// The one collection `collect` adds to (its name, without `.collection`).
pub const THE: &str = "collection";
/// Its earlier name (taken over once).
const EARLIER: &str = "collected";

/// A collection file: named `*.collection` and starting with the header.
pub fn is_collection(p: &Path) -> bool {
    if p.extension().and_then(|x| x.to_str()) != Some(EXT) {
        return false;
    }
    let Ok(f) = std::fs::File::open(p) else { return false };
    let mut first = String::new();
    BufReader::new(f).read_line(&mut first).is_ok() && first.trim_end() == HEADER
}

/// Its name: the file name without `.collection`.
pub fn name(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The paths it holds, in order (each once).
pub fn read(p: &Path) -> std::io::Result<Vec<PathBuf>> {
    // (split by hand: `lines()` would take a name's last \r for a line end)
    let bytes = std::fs::read(p)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.split('\n').map(str::to_string);
    let head = lines.next().unwrap_or_default();
    if head.trim_end() != HEADER {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not a collection"));
    }
    // edited where lines end in \r\n (the header says): that \r isn't the path's; else a
    // name may end in one (a Mac folder's custom icon file: `Icon\r`)
    let crlf = head.ends_with('\r');
    let mut out: Vec<PathBuf> = Vec::new();
    for l in lines {
        let l = if crlf { l.strip_suffix('\r').unwrap_or(&l) } else { &l };
        if !l.is_empty() && !out.iter().any(|o| o.as_os_str() == l) {
            out.push(PathBuf::from(l));
        }
    }
    Ok(out)
}

/// Written whole (a temporary file, then renamed).
/// The text of a collection of `paths` (what [`write`] writes).
pub fn text(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = format!("{HEADER}\n");
    for q in paths {
        let s = q.to_string_lossy();
        if !s.contains(['\n', '\r']) {
            out.push_str(&s);
            out.push('\n');
        }
    }
    out.into_bytes()
}

pub fn write(p: &Path, paths: &[PathBuf]) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = p.with_extension("tmp");
    {
        let mut w = std::io::BufWriter::new(std::fs::File::create(&tmp)?);
        writeln!(w, "{HEADER}")?;
        for q in paths {
            let s = q.to_string_lossy();
            // (a line each: a name with a line break can't be kept)
            if !s.contains('\n') {
                writeln!(w, "{s}")?;
            }
        }
        w.flush()?;
    }
    std::fs::rename(&tmp, p)
}

/// The collection `collect` adds to, in `dir` (one of the earlier name taken over).
pub fn the(dir: &Path) -> PathBuf {
    let p = dir.join(format!("{THE}.{EXT}"));
    let earlier = dir.join(format!("{EARLIER}.{EXT}"));
    if !p.exists() && earlier.exists() {
        let _ = std::fs::rename(&earlier, &p);
    }
    p
}

/// How many paths it holds (none when it isn't there).
pub fn count(p: &Path) -> usize {
    read(p).map_or(0, |v| v.len())
}

/// A new collection in `dir` named `stem` (with a number when the name is taken).
#[cfg(test)]
pub fn create(dir: &Path, stem: &str, paths: &[PathBuf]) -> std::io::Result<PathBuf> {
    let stem: String = stem.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { '_' }).collect();
    let mut p = dir.join(format!("{stem}.{EXT}"));
    let mut n = 2;
    while p.exists() {
        p = dir.join(format!("{stem}-{n}.{EXT}"));
        n += 1;
    }
    write(&p, paths)?;
    Ok(p)
}

/// The collections in `dir`, newest first.
pub fn list(dir: &Path) -> Vec<PathBuf> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some(EXT))
        .map(|p| (std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), p))
        .collect();
    v.sort_by(|a, b| b.cmp(a));
    v.into_iter().map(|(_, p)| p).collect()
}

/// Its rows: an entry per path, as in a folder (a gone one: dimmed, "gone").
pub fn entries(p: &Path) -> std::io::Result<Vec<Entry>> {
    Ok(read(p)?
        .into_iter()
        .map(|q| {
            Entry::from_path(&q).unwrap_or_else(|| {
                let name = q.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| q.display().to_string());
                let kind = crate::theme::kind_of(&name, false);
                Entry { name, path: q, is_dir: false, is_symlink: false, broken: true, size: 0, modified: None, hidden: false, kind, empty: false, perm: Default::default(), mode: None, uid: 0 }
            })
        })
        .collect())
}

/// `paths` added at the end (those it has already stay where they are).
pub fn add(p: &Path, paths: &[PathBuf]) -> std::io::Result<usize> {
    let mut v = match read(p) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let before = v.len();
    for q in paths {
        if !v.contains(q) {
            v.push(q.clone());
        }
    }
    write(p, &v)?;
    Ok(v.len() - before)
}

/// `paths` taken out (the files stay where they are).
pub fn remove(p: &Path, paths: &[PathBuf]) -> std::io::Result<usize> {
    let mut v = read(p)?;
    let before = v.len();
    v.retain(|q| !paths.contains(q));
    write(p, &v)?;
    Ok(before - v.len())
}

/// `from` was moved to `to`: the rows follow (a folder's, and paths below it).
pub fn moved(p: &Path, from: &Path, to: &Path) -> std::io::Result<bool> {
    let mut v = read(p)?;
    let mut changed = false;
    for q in &mut v {
        if let Ok(rest) = q.strip_prefix(from) {
            *q = if rest.as_os_str().is_empty() { to.to_path_buf() } else { to.join(rest) };
            changed = true;
        }
    }
    if changed {
        write(p, &v)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn made_read_listed_with_gone_paths_and_edited() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, gone) = (d.path().join("x/photo-001.jpg"), d.path().join("y/notes.txt"), d.path().join("z/old.txt"));
        for p in [&a, &b] {
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        }
        let dir = d.path().join("state/collections");
        let c = create(&dir, "selection 2026-12-19", &[a.clone(), b.clone(), gone.clone(), a.clone()]).unwrap();
        assert!(is_collection(&c));
        assert_eq!(name(&c), "selection 2026-12-19");
        assert_eq!(read(&c).unwrap(), [a.clone(), b.clone(), gone.clone()], "each once, in order");
        let rows = entries(&c).unwrap();
        assert_eq!(rows.iter().map(|e| (e.name.as_str(), e.broken)).collect::<Vec<_>>(), [("photo-001.jpg", false), ("notes.txt", false), ("old.txt", true)]);
        assert_eq!(rows[0].path, a, "the real path");
        // a second of the same name gets a number
        let c2 = create(&dir, "selection 2026-12-19", std::slice::from_ref(&a)).unwrap();
        assert_ne!(c, c2);
        assert_eq!(list(&dir).len(), 2);
        // add, remove, moved
        assert_eq!(add(&c, &[a.clone(), d.path().join("w.txt")]).unwrap(), 1);
        assert_eq!(remove(&c, std::slice::from_ref(&gone)).unwrap(), 1);
        assert!(moved(&c, &d.path().join("x"), &d.path().join("sorted")).unwrap());
        assert_eq!(read(&c).unwrap()[0], d.path().join("sorted/photo-001.jpg"));
        // a text file of that name without the header isn't one
        let fake = d.path().join("fake.collection");
        std::fs::write(&fake, "just text").unwrap();
        assert!(!is_collection(&fake));
    }


    #[cfg(unix)]
    #[test]
    fn a_name_ending_in_a_carriage_return_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let c = d.path().join("c.lfcollection");
        let icon = d.path().join("photos/Icon\r");
        write(&c, &[icon.clone(), d.path().join("a.txt")]).unwrap();
        assert_eq!(read(&c).unwrap(), [icon, d.path().join("a.txt")]);
        // a file edited with \r\n line ends: those aren't part of the paths
        std::fs::write(&c, format!("{HEADER}\r\n/x/a.txt\r\n")).unwrap();
        assert_eq!(read(&c).unwrap(), [PathBuf::from("/x/a.txt")]);
    }
}
