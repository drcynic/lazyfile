//! Snapshots: what a folder held (names, sizes, dates and a checksum of each file),
//! written to one file, to be opened later like an archive: a read-only folder to
//! browse, and a side to compare a live folder against. Nothing of the files' contents
//! goes in.
//!
//! The format is ncdu's JSON export (dev.yorhel.nl/ncdu/jsonfmt), extended (`mtime`),
//! so ncdu and gdu read it too. Each file adds `"xxh3"`: a 64-bit XXH3 checksum of its
//! bytes as 16 hex digits (a fast checksum: it shows that a file changed, it isn't
//! made to resist forgery). Readers that don't know it pass over it.
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What writing a snapshot found.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Stats {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    /// Files that couldn't be read (listed, without a checksum).
    pub unreadable: u64,
}

/// The checksum of a file's bytes (None: unreadable).
pub fn checksum(path: &Path) -> Option<u64> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = xxhash_rust::xxh3::Xxh3::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match f.read(&mut buf) {
            Ok(0) => return Some(h.digest()),
            Ok(n) => h.update(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// The file name a snapshot of `folder` gets: `<folder>-<date>-<time>.ncdu.json`.
pub fn file_name(folder: &Path) -> String {
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "drive".into());
    let name: String = name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect();
    format!("{name}-{}.ncdu.json", chrono::Local::now().format("%Y-%m-%d-%H%M"))
}

fn secs(t: Option<SystemTime>) -> Option<u64> {
    t?.duration_since(SystemTime::UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Write a snapshot of `root` to `out` (through a `.part` file, renamed when done).
/// `progress` hears the files read so far and their bytes. Links are listed, never
/// followed; `out` itself is left out when it lies inside `root`.
pub fn write(root: &Path, out: &Path, progress: &mut dyn FnMut(&Stats)) -> std::io::Result<Stats> {
    write_items(root, &[], out, progress)
}

/// The folder a snapshot of `items` (a selection, maybe across folders) stands in: one
/// folder alone is its own snapshot; several share the deepest folder holding them all.
pub fn root_of(items: &[PathBuf]) -> Option<PathBuf> {
    if let [one] = items
        && std::fs::symlink_metadata(one).is_ok_and(|m| m.is_dir())
    {
        return Some(one.clone());
    }
    let mut root = items.first()?.parent()?.to_path_buf();
    for p in &items[1..] {
        while !p.starts_with(&root) {
            root = root.parent()?.to_path_buf();
        }
    }
    Some(root)
}

/// As [`write`], with only `items` inside `root` (and the folders leading to them); none:
/// all of it. Each item goes in whole, a folder with everything below it.
pub fn write_items(root: &Path, items: &[PathBuf], out: &Path, progress: &mut dyn FnMut(&Stats)) -> std::io::Result<Stats> {
    let part = PathBuf::from(format!("{}.part", out.display()));
    let mut w = BufWriter::new(std::fs::File::create(&part)?);
    let mut stats = Stats::default();
    let now = secs(Some(SystemTime::now())).unwrap_or(0);
    let only: Vec<&Path> = items.iter().map(PathBuf::as_path).filter(|p| *p != root).collect();
    let result = (|| -> std::io::Result<()> {
        writeln!(w, "[1,2,{{\"progname\":\"lazyfile\",\"progver\":{},\"timestamp\":{now}}},", json(env!("CARGO_PKG_VERSION")))?;
        let root_name = crate::ops::real_path(root).unwrap_or_else(|_| root.to_path_buf());
        let m = std::fs::metadata(root)?;
        let mut walk = Walk { leave_out: &[out, &part], stats: &mut stats, progress };
        walk.folder(&mut w, root, &root_name.to_string_lossy(), &m, &only)?;
        writeln!(w, "]")?;
        w.flush()
    })();
    drop(w);
    match result {
        Ok(()) => {
            std::fs::rename(&part, out)?;
            Ok(stats)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

/// Walking the folders: what stays out, what was found so far.
struct Walk<'a> {
    leave_out: &'a [&'a Path],
    stats: &'a mut Stats,
    progress: &'a mut dyn FnMut(&Stats),
}

impl Walk<'_> {
    /// A folder: `[{its info}, items…]`. `only`: the paths below it to put in (with the
    /// folders leading to them); empty: everything.
    fn folder(&mut self, w: &mut impl Write, dir: &Path, name: &str, m: &std::fs::Metadata, only: &[&Path]) -> std::io::Result<()> {
        let stats = &mut *self.stats;
        stats.folders += 1;
        write!(w, "[{{\"name\":{}", json(name))?;
        if let Some(t) = secs(m.modified().ok()) {
            write!(w, ",\"mtime\":{t}")?;
        }
        let items = match std::fs::read_dir(dir) {
            Ok(rd) => {
                let mut v: Vec<_> = rd.flatten().collect();
                v.sort_by_key(|e| e.file_name());
                v
            }
            Err(_) => {
                write!(w, ",\"read_error\":true}}]")?;
                return Ok(());
            }
        };
        write!(w, "}}")?;
        for e in items {
            let path = e.path();
            if self.leave_out.iter().any(|p| *p == path) {
                continue;
            }
            // a selection: its items whole, the folders on the way to them with only those
            let below: Vec<&Path> = if only.is_empty() || only.contains(&path.as_path()) {
                Vec::new()
            } else {
                let v: Vec<&Path> = only.iter().copied().filter(|p| p.starts_with(&path)).collect();
                if v.is_empty() {
                    continue;
                }
                v
            };
            let name = e.file_name().to_string_lossy().into_owned();
            // the entry itself, links not followed
            let Ok(m) = std::fs::symlink_metadata(&path) else { continue };
            writeln!(w, ",")?;
            if m.is_dir() {
                self.folder(w, &path, &name, &m, &below)?;
                continue;
            }
            let stats = &mut *self.stats;
            write!(w, "{{\"name\":{},\"asize\":{}", json(&name), if m.is_file() { m.len() } else { 0 })?;
            if let Some(t) = secs(m.modified().ok()) {
                write!(w, ",\"mtime\":{t}")?;
            }
            if !m.is_file() {
                // a link, a device, …: listed, not read
                write!(w, ",\"notreg\":true}}")?;
                continue;
            }
            stats.files += 1;
            stats.bytes += m.len();
            match checksum(&path) {
                Some(h) => write!(w, ",\"xxh3\":\"{h:016x}\"}}")?,
                None => {
                    stats.unreadable += 1;
                    write!(w, ",\"read_error\":true}}")?;
                }
            }
            if stats.files.is_multiple_of(64) {
                (self.progress)(stats);
            }
        }
        write!(w, "]")?;
        Ok(())
    }
}

/// Whether a file's first bytes look like an ncdu JSON export.
pub fn looks_like(head: &[u8]) -> bool {
    let s = String::from_utf8_lossy(head);
    let t: String = s.chars().filter(|c| !c.is_whitespace()).take(4).collect();
    t.starts_with("[1,") && s.contains("\"progname\"")
}

/// What a snapshot file says about itself: the folder it was made of, when, by what.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct About {
    pub root: String,
    pub taken: Option<SystemTime>,
    pub made_by: String,
}

/// A snapshot's entries (paths inside it with `/`, as an archive's), with their
/// checksums where known, and what it says about itself.
/// Snapshots read at most this big (a million files make about 150 MB; read whole, a
/// JSON file takes several times its size in memory).
pub const READ_MAX: u64 = 256 << 20;

pub fn read(path: &Path) -> Result<(Vec<crate::archive::Entry>, About), String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = f.metadata().map_err(|e| e.to_string())?.len();
    if size > READ_MAX {
        return Err(format!("too big to read as a snapshot ({}, at most {})", crate::listing::human_size(size), crate::listing::human_size(READ_MAX)));
    }
    let v: serde_json::Value = serde_json::from_reader(std::io::BufReader::new(f)).map_err(|e| format!("not a readable snapshot: {e}"))?;
    let a = v.as_array().ok_or("not a snapshot")?;
    let meta = a.get(2).and_then(|m| m.as_object());
    let when = |t: Option<u64>| t.map(|s| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
    let tree = a.get(3).and_then(|t| t.as_array()).ok_or("a snapshot without a tree")?;
    let root = tree.first().and_then(|r| r.get("name")).and_then(|n| n.as_str()).unwrap_or_default();
    let about = About {
        root: root.to_string(),
        taken: when(meta.and_then(|m| m.get("timestamp")).and_then(|t| t.as_u64())),
        made_by: meta.and_then(|m| m.get("progname")).and_then(|p| p.as_str()).unwrap_or("?").to_string(),
    };
    let mut out = Vec::new();
    for item in &tree[1..] {
        entries(item, "", &mut out);
    }
    Ok((out, about))
}

fn entries(item: &serde_json::Value, prefix: &str, out: &mut Vec<crate::archive::Entry>) {
    let (info, children) = match item {
        serde_json::Value::Array(a) => (a.first(), Some(&a[1.min(a.len())..])),
        serde_json::Value::Object(_) => (Some(item), None),
        _ => return,
    };
    let Some(info) = info else { return };
    let Some(name) = info.get("name").and_then(|n| n.as_str()) else { return };
    // unsafe names never become paths
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return;
    }
    let path = if prefix.is_empty() { name.to_string() } else { format!("{prefix}/{name}") };
    let modified = info.get("mtime").and_then(|t| t.as_f64()).filter(|t| *t >= 0.0).map(|t| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs_f64(t));
    let hash = info.get("xxh3").and_then(|h| h.as_str()).and_then(|h| u64::from_str_radix(h, 16).ok());
    let size = info.get("asize").and_then(|s| s.as_u64()).unwrap_or(0);
    out.push(crate::archive::Entry { path: path.clone(), is_dir: children.is_some(), size: if children.is_some() { 0 } else { size }, modified, hash });
    for c in children.unwrap_or_default() {
        entries(c, &path, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_selection_in_one_snapshot() {
        let d = tempfile::tempdir().unwrap();
        let drive = d.path().join("archive");
        for f in ["music/jazz/a.mp3", "music/rock/b.mp3", "music/pop/c.mp3", "photos/2012/d.jpg", "photos/2013/e.jpg", "notes.txt"] {
            std::fs::create_dir_all(drive.join(f).parent().unwrap()).unwrap();
            std::fs::write(drive.join(f), f).unwrap();
        }
        let paths = |v: &[&str]| v.iter().map(|p| drive.join(p)).collect::<Vec<_>>();
        // one folder: its own snapshot; several: the folder holding them
        assert_eq!(root_of(&paths(&["music/jazz"])), Some(drive.join("music/jazz")));
        assert_eq!(root_of(&paths(&["music/jazz", "music/rock"])), Some(drive.join("music")));
        assert_eq!(root_of(&paths(&["notes.txt"])), Some(drive.clone()));
        let picked = paths(&["music/jazz", "music/rock", "photos/2012", "notes.txt"]);
        let root = root_of(&picked).unwrap();
        assert_eq!(root, drive, "across folders: the deepest one holding them all");
        let out = d.path().join(file_name(&root));
        assert!(out.to_string_lossy().contains("archive-"), "named after that folder");
        let stats = write_items(&root, &picked, &out, &mut |_| {}).unwrap();
        assert_eq!(stats.files, 4);
        let (entries, about) = read(&out).unwrap();
        assert!(about.root.ends_with("archive"));
        let mut names: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        names.sort();
        assert_eq!(names, ["music", "music/jazz", "music/jazz/a.mp3", "music/rock", "music/rock/b.mp3", "notes.txt", "photos", "photos/2012", "photos/2012/d.jpg"], "only what was selected, and the folders on the way");
    }

    #[test]
    fn written_and_read_back() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("project");
        std::fs::create_dir_all(root.join("docs/deep")).unwrap();
        std::fs::write(root.join("photo-001.jpg"), "jpeg bytes").unwrap();
        // a name JSON has to escape (Windows allows no " in names)
        let quoted = if cfg!(windows) { "docs/a 'quoted' name.txt" } else { "docs/a \"quoted\" name.txt" };
        std::fs::write(root.join(quoted), "text").unwrap();
        std::fs::write(root.join("docs/deep/x.bin"), vec![7u8; 3000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("photo-001.jpg"), root.join("link")).unwrap();
        let out = d.path().join(file_name(&root));
        assert!(out.to_string_lossy().contains("project-") && out.to_string_lossy().ends_with(".ncdu.json"));
        let stats = write(&root, &out, &mut |_| {}).unwrap();
        assert_eq!((stats.files, stats.folders, stats.bytes, stats.unreadable), (3, 3, 3014, 0));
        let head = std::fs::read(&out).unwrap();
        assert!(looks_like(&head[..head.len().min(512)]));
        assert!(!out.with_extension("json.part").exists());
        // valid JSON, in ncdu's shape
        let v: serde_json::Value = serde_json::from_slice(&head).unwrap();
        assert_eq!(v[0], 1);
        assert_eq!(v[2]["progname"], "lazyfile");
        let (entries, about) = read(&out).unwrap();
        assert!(about.root.ends_with("project") && about.taken.is_some() && about.made_by == "lazyfile");
        let get = |p: &str| entries.iter().find(|e| e.path == p).unwrap_or_else(|| panic!("{p} in {entries:?}"));
        assert!(get("docs").is_dir && get("docs/deep").is_dir);
        assert_eq!(get("docs/deep/x.bin").size, 3000);
        assert_eq!(get("photo-001.jpg").hash, checksum(&root.join("photo-001.jpg")));
        assert_eq!(get(quoted).size, 4);
        assert!(get("photo-001.jpg").modified.is_some());
        #[cfg(unix)]
        assert!(get("link").hash.is_none() && !get("link").is_dir, "a link: listed, not followed");
    }

    #[test]
    fn a_snapshot_inside_its_folder_leaves_itself_out() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "a").unwrap();
        let out = d.path().join("self.ncdu.json");
        write(d.path(), &out, &mut |_| {}).unwrap();
        let (entries, _) = read(&out).unwrap();
        assert_eq!(entries.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["a.txt"]);
    }

    #[test]
    fn reads_ncdu_exports() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("export.json");
        std::fs::write(&f, r#"[1,2,{"progname":"ncdu","progver":"2.4","timestamp":1700000000},
            [{"name":"/data","asize":4096},{"name":"a.txt","asize":12,"mtime":1690000000.5},[{"name":"sub"},{"name":"b","asize":3,"notreg":true}],{"name":"../evil","asize":1}]]"#).unwrap();
        let (entries, about) = read(&f).unwrap();
        assert_eq!(about.made_by, "ncdu");
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["a.txt", "sub", "sub/b"], "unsafe names left out");
        assert_eq!(entries[0].size, 12);
    }
}
