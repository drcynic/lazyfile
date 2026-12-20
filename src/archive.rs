//! Reading archives: zip (and everything built on it, like .jar, .nupkg, .docx),
//! tar and gzip-compressed tar. Listing, browsing as virtual folders (a path that goes
//! through the archive file: `pack.zip/docs/a.txt`), and unpacking one entry to a
//! temporary file to preview or open it, or unpacking items into real folders (copy
//! out, `:extract`). Nothing is ever written into an archive here.
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
    /// A snapshot (ncdu's JSON export): names, sizes, dates and checksums, no contents.
    Snapshot,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
            Format::Snapshot => "snapshot",
        }
    }
}

/// What kind of archive `path` is, from its first bytes (the name only tells gzip'd tar
/// from other gzip files).
pub fn detect(path: &Path) -> Option<Format> {
    let mut head = [0u8; 512];
    let mut f = std::fs::File::open(path).ok()?;
    let mut n = 0;
    while n < head.len() {
        match f.read(&mut head[n..]) {
            Ok(0) | Err(_) => break,
            Ok(k) => n += k,
        }
    }
    let head = &head[..n];
    if head.starts_with(b"PK\x03\x04") || head.starts_with(b"PK\x05\x06") {
        return Some(Format::Zip);
    }
    if head.starts_with(&[0x1f, 0x8b]) {
        let name = path.file_name()?.to_string_lossy().to_lowercase();
        return (name.ends_with(".tar.gz") || name.ends_with(".tgz")).then_some(Format::TarGz);
    }
    if head.len() >= 262 && &head[257..262] == b"ustar" {
        return Some(Format::Tar);
    }
    if crate::snapshot::looks_like(head) {
        return Some(Format::Snapshot);
    }
    None
}

/// One entry: its path inside (with `/`), whether it is a folder, its unpacked size.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    /// A snapshot's checksum of the file (XXH3, 64 bits).
    pub hash: Option<u64>,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Stopped at the entry limit.
    pub truncated: bool,
    /// Entries that need a password.
    pub encrypted: usize,
    /// A snapshot: what it says about itself.
    pub about: Option<crate::snapshot::About>,
    /// Each folder's items, for browsing (filled by [`index`]).
    folders: HashMap<String, Vec<Child>>,
    /// The checksums by path (snapshots).
    hashes: HashMap<String, u64>,
}

impl Listing {
    /// Each folder's items in one pass (folders that only exist as part of a path too;
    /// a folder's bytes are everything below it).
    fn build(&mut self) {
        type Items = HashMap<String, (bool, u64, Option<SystemTime>)>;
        let mut folders: HashMap<String, Items> = HashMap::new();
        folders.entry(String::new()).or_default();
        for e in &self.entries {
            let parts: Vec<&str> = e.path.split('/').collect();
            if parts.iter().any(|p| p.is_empty() || *p == "." || *p == "..") {
                continue;
            }
            if let Some(h) = e.hash {
                self.hashes.insert(e.path.clone(), h);
            }
            for depth in 0..parts.len() {
                let dir = parts[..depth].join("/");
                let deeper = depth + 1 < parts.len();
                let slot = folders.entry(dir).or_default().entry(parts[depth].to_string()).or_insert((false, 0, None));
                slot.0 |= deeper || e.is_dir;
                if !e.is_dir {
                    slot.1 += e.size;
                }
                slot.2 = slot.2.max(e.modified);
            }
            if e.is_dir {
                folders.entry(e.path.clone()).or_default();
            }
        }
        self.folders = folders.into_iter().map(|(d, m)| (d, m.into_iter().map(|(n, (dir, b, t))| (n, dir, b, t)).collect())).collect();
    }

    /// The items of a folder inside (None: no such folder).
    pub fn items(&self, inner: &str) -> Option<&Vec<Child>> {
        self.folders.get(inner)
    }

    /// A file's checksum, when the listing has one (snapshots).
    pub fn hash(&self, inner: &str) -> Option<u64> {
        self.hashes.get(inner).copied()
    }
}

/// List an archive, at most `max` entries.
pub fn list(path: &Path, format: Format, max: usize) -> Result<Listing, String> {
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut out = Listing::default();
    match format {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            for i in 0..z.len() {
                if out.entries.len() >= max {
                    out.truncated = true;
                    break;
                }
                // the raw entry: its header, nothing unpacked
                let Ok(e) = z.by_index_raw(i) else { continue };
                let Ok(name) = e.name() else { continue };
                let path = name.trim_end_matches('/').to_string();
                out.encrypted += usize::from(e.encrypted());
                let modified = e.last_modified().and_then(zip_time);
                out.entries.push(Entry { path, is_dir: e.is_dir(), size: e.size(), modified, hash: None });
            }
        }
        Format::Snapshot => {
            drop(f);
            let (mut entries, about) = crate::snapshot::read(path)?;
            out.truncated = entries.len() > max;
            entries.truncate(max);
            out.entries = entries;
            out.about = Some(about);
        }
        Format::Tar | Format::TarGz => {
            let reader: Box<dyn Read> = if format == Format::TarGz { Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f))) } else { Box::new(std::io::BufReader::new(f)) };
            let mut t = tar::Archive::new(reader);
            for e in t.entries().map_err(|e| e.to_string())? {
                if out.entries.len() >= max {
                    out.truncated = true;
                    break;
                }
                let e = e.map_err(|e| e.to_string())?;
                let Ok(p) = e.path() else { continue };
                let path = p.to_string_lossy().trim_start_matches("./").trim_end_matches('/').to_string();
                if path.is_empty() {
                    continue;
                }
                let kind = e.header().entry_type();
                let modified = e.header().mtime().ok().map(|s| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
                out.entries.push(Entry { path, is_dir: kind.is_dir(), size: if kind.is_file() { e.size() } else { 0 }, modified, hash: None });
            }
        }
    }
    Ok(out)
}

/// A zip's date (local time, no zone: taken as UTC, close enough for a list).
fn zip_time(t: zip::DateTime) -> Option<SystemTime> {
    let (y, m, d) = (t.year() as i64, t.month() as i64, t.day() as i64);
    if !(1..=12).contains(&m) || d < 1 {
        return None;
    }
    // days since 1970-01-01 (civil calendar)
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + t.hour() as i64 * 3600 + t.minute() as i64 * 60 + t.second() as i64;
    (secs >= 0).then(|| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64))
}

/// Entries kept for browsing an archive (more than the preview lists).
const BROWSE_MAX_ENTRIES: usize = 2_000_000;

/// Where `path` goes through an archive: the archive file and the path inside it (with
/// `/`, empty for its top). None for real folders and files that aren't archives.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let mut cur = path;
    loop {
        if let Ok(m) = std::fs::metadata(cur) {
            // the first part that exists: an archive file, or not inside one
            if !m.is_file() || detect(cur).is_none() {
                return None;
            }
            let inner = path.strip_prefix(cur).ok()?.iter().map(|c| c.to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            return Some((cur.to_path_buf(), inner));
        }
        cur = cur.parent()?;
    }
}

/// Archives listed: size and date (to see a change), the listing, when it was last used.
type Cache = HashMap<PathBuf, (u64, Option<SystemTime>, Arc<Listing>, std::time::Instant)>;
static INDEX: Mutex<Option<Cache>> = Mutex::new(None);

/// Listings kept at most (one can hold millions of entries): the least recently used go.
const INDEX_KEPT: usize = 4;

/// An archive's entries, read once and kept while its size and date stay the same.
pub fn index(archive: &Path) -> Result<Arc<Listing>, String> {
    let m = std::fs::metadata(archive).map_err(|e| e.to_string())?;
    let (size, mtime) = (m.len(), m.modified().ok());
    if let Ok(mut c) = INDEX.lock()
        && let Some((s, t, l, used)) = c.as_mut().and_then(|c| c.get_mut(archive))
        && *s == size
        && *t == mtime
    {
        *used = std::time::Instant::now();
        return Ok(l.clone());
    }
    let format = detect(archive).ok_or("not an archive")?;
    let mut l = list(archive, format, BROWSE_MAX_ENTRIES)?;
    l.build();
    let l = Arc::new(l);
    if let Ok(mut c) = INDEX.lock() {
        let c = c.get_or_insert_with(HashMap::new);
        c.insert(archive.to_path_buf(), (size, mtime, l.clone(), std::time::Instant::now()));
        while c.len() > INDEX_KEPT {
            let Some(oldest) = c.iter().min_by_key(|(_, v)| v.3).map(|(k, _)| k.clone()) else { break };
            c.remove(&oldest);
        }
    }
    Ok(l)
}

/// Forget an archive's listing (tests that write the same path again quickly).
#[cfg(test)]
fn index_forget(archive: &Path) {
    if let Ok(mut c) = INDEX.lock()
        && let Some(c) = c.as_mut()
    {
        c.remove(archive);
    }
}

/// An item of a folder inside an archive: (name, is folder, bytes, newest date).
pub type Child = (String, bool, u64, Option<SystemTime>);

/// The items of the folder `inner` inside a listing. Folders that exist only as part
/// of a path count too; a folder's bytes are everything below it. None when there's no
/// such folder.
pub fn children(l: &Listing, inner: &str) -> Option<Vec<Child>> {
    let prefix = if inner.is_empty() { String::new() } else { format!("{inner}/") };
    let mut map: HashMap<String, (bool, u64, Option<SystemTime>)> = HashMap::new();
    let mut found = inner.is_empty();
    for e in &l.entries {
        if e.path == inner {
            if !e.is_dir {
                return None; // a file, not a folder
            }
            found = true;
            continue;
        }
        let Some(rest) = e.path.strip_prefix(&prefix) else { continue };
        found = true;
        let (first, deeper) = match rest.split_once('/') {
            Some((a, _)) => (a, true),
            None => (rest, false),
        };
        // unsafe names never show up as items (nor can they be entered)
        if first.is_empty() || first == ".." || first == "." {
            continue;
        }
        let slot = map.entry(first.to_string()).or_insert((false, 0, None));
        slot.0 |= deeper || e.is_dir;
        if !e.is_dir {
            slot.1 += e.size;
        }
        slot.2 = slot.2.max(e.modified);
    }
    found.then(|| map.into_iter().map(|(n, (d, b, t))| (n, d, b, t)).collect())
}

/// The listing of a folder inside an archive, as the list's entries (paths through the
/// archive file).
pub fn read_dir(archive: &Path, inner: &str, dir: &Path) -> std::io::Result<Vec<crate::listing::Entry>> {
    let l = index(archive).map_err(std::io::Error::other)?;
    let items = l.folders.get(inner).cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "not in the archive"))?;
    Ok(items
        .into_iter()
        .map(|(name, is_dir, size, modified)| crate::listing::Entry {
            hidden: name.starts_with('.'),
            kind: crate::theme::kind_of(&name, is_dir),
            path: dir.join(&name),
            name,
            is_dir,
            is_symlink: false,
            broken: false,
            size,
            modified,
            empty: false,
            perm: Default::default(),
            mode: None,
            uid: 0,
        })
        .collect())
}

/// Unpack one entry (`inner`, a file) into a temporary file, to preview or open it: at
/// most `max` bytes (bigger ones are refused). The same entry of the same archive is
/// unpacked once.
pub fn extract_temp(archive: &Path, inner: &str, max: u64) -> Result<PathBuf, String> {
    extract_into(&crate::private::dir("peek")?, archive, inner, max)
}


/// [`extract_temp`] below `base`.
pub fn extract_into(base: &Path, archive: &Path, inner: &str, max: u64) -> Result<PathBuf, String> {
    if !safe_name(inner) {
        return Err("not a safe name".into());
    }
    let m = std::fs::metadata(archive).map_err(|e| e.to_string())?;
    if detect(archive) == Some(Format::Snapshot) {
        return Err("a snapshot holds names, sizes and dates, not the files themselves".into());
    }
    let size = index(archive)?.entries.iter().find(|e| e.path == inner && !e.is_dir).map(|e| e.size).ok_or("not in the archive")?;
    if size > max {
        return Err(format!("too big to unpack for a look ({})", crate::listing::human_size(size)));
    }
    // one folder per archive version and entry, named by a hash
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (archive, m.len(), m.modified().ok(), inner).hash(&mut h);
    let dir = base.join(format!("{:016x}", h.finish()));
    let name = inner.rsplit('/').next().unwrap_or(inner);
    let out = dir.join(name);
    if std::fs::metadata(&out).is_ok_and(|m| m.len() == size) {
        return Ok(out);
    }
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let part = dir.join(format!("{name}.part"));
    let mut w = std::fs::File::create(&part).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    // never more than the entry says it holds (+1 to notice a lie)
    let written = match detect(archive).ok_or("not an archive")? {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            let e = z.by_name(inner).map_err(|e| e.to_string())?;
            std::io::copy(&mut e.take(size + 1), &mut w).map_err(|e| e.to_string())?
        }
        format => {
            let reader: Box<dyn Read> = if format == Format::TarGz { Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f))) } else { Box::new(std::io::BufReader::new(f)) };
            let mut t = tar::Archive::new(reader);
            let mut n = None;
            for e in t.entries().map_err(|e| e.to_string())? {
                let e = e.map_err(|e| e.to_string())?;
                let p = e.path().map(|p| p.to_string_lossy().trim_start_matches("./").trim_end_matches('/').to_string()).unwrap_or_default();
                if p == inner {
                    n = Some(std::io::copy(&mut e.take(size + 1), &mut w).map_err(|e| e.to_string())?);
                    break;
                }
            }
            n.ok_or("not in the archive")?
        }
    };
    if written != size {
        let _ = std::fs::remove_file(&part);
        return Err("the entry isn't what the archive says it is".into());
    }
    std::fs::rename(&part, &out).map_err(|e| e.to_string())?;
    Ok(out)
}

/// A name inside an archive that is safe to unpack: no `..`, `.` or empty parts (an
/// absolute path has one), no `\` or `:` (a separator or a drive on Windows).
fn safe_name(inner: &str) -> bool {
    !inner.split('/').any(|c| c == ".." || c == "." || c.is_empty()) && !inner.contains(['\\', ':'])
}

/// Where an entry of the archive lands, relative to the unpacked item: `""` for the item
/// itself, None when it isn't part of it. `inner` empty: the whole archive.
fn below<'a>(path: &'a str, inner: &str) -> Option<&'a str> {
    if inner.is_empty() {
        return Some(path);
    }
    if path == inner {
        return Some("");
    }
    path.strip_prefix(inner)?.strip_prefix('/')
}

/// What [`items_below`] and [`extract`] work on: the entries of `inner` (a file, a folder,
/// or the whole archive when empty) and whether it is a single file.
fn picked<'a>(l: &'a Listing, inner: &str) -> Result<(Vec<&'a Entry>, bool), String> {
    let entries: Vec<&Entry> = l.entries.iter().filter(|e| below(&e.path, inner).is_some()).collect();
    let file = !inner.is_empty() && entries.iter().any(|e| e.path == inner && !e.is_dir);
    if !inner.is_empty() && entries.is_empty() {
        return Err("not in the archive".into());
    }
    Ok((entries, file))
}

/// The items unpacking `inner` would make, as the copy's room check wants them: (name,
/// unpacked size, is folder). None when it isn't in an archive.
pub fn items_below(path: &Path) -> Option<Vec<(String, u64, bool)>> {
    let (archive, inner) = split(path)?;
    let l = index(&archive).ok()?;
    let (entries, _) = picked(&l, &inner).ok()?;
    Some(entries.iter().map(|e| (e.path.rsplit('/').next().unwrap_or_default().to_string(), e.size, e.is_dir)).collect())
}

/// What [`extract`] left out.
#[derive(Debug, Default, PartialEq)]
pub struct Unpacked {
    /// Links and special files (devices, pipes): never made from an archive.
    pub skipped: usize,
}

/// Unpack `inner` of `archive` (a file, or a folder with everything below; empty: the
/// whole archive) to `to`, which must not exist. Every name is checked before anything
/// is written; each file must come out at the size the archive declares (zip also checks
/// its CRC-32); dates and permission bits are kept. Links aren't made (counted in
/// [`Unpacked::skipped`]). On an error, what was written is removed again.
pub fn extract(archive: &Path, inner: &str, to: &Path, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Unpacked, String> {
    if !inner.is_empty() && !safe_name(inner) {
        return Err("not a safe name".into());
    }
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(format!("{} exists", to.display()));
    }
    let format = detect(archive).ok_or("not an archive")?;
    if format == Format::Snapshot {
        return Err("a snapshot holds names, sizes and dates, not the files themselves".into());
    }
    let l = index(archive)?;
    let (entries, file) = picked(&l, inner)?;
    // every name below it, before anything is written
    if let Some(bad) = entries.iter().find(|e| !safe_name(&e.path)) {
        return Err(format!("the archive holds an unsafe name ({}): nothing unpacked", bad.path));
    }
    let res = (|| {
        if !file {
            std::fs::create_dir(to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        unpack(archive, format, inner, file, to, cancel, progress)
    })();
    if res.is_err() {
        // ours alone: it didn't exist before
        let _ = if file { std::fs::remove_file(to) } else { std::fs::remove_dir_all(to) };
    }
    res
}

fn unpack(archive: &Path, format: Format, inner: &str, file: bool, to: &Path, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Unpacked, String> {
    use std::sync::atomic::Ordering;
    let mut out = Unpacked::default();
    let f = std::fs::File::open(archive).map_err(|e| e.to_string())?;
    let target = |rel: &str| if rel.is_empty() { to.to_path_buf() } else { to.join(rel) };
    match format {
        Format::Zip => {
            let mut z = zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| e.to_string())?;
            for i in 0..z.len() {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".into());
                }
                let raw = z.by_index_raw(i).map_err(|e| e.to_string())?;
                let name = raw.name().map_err(|e| e.to_string())?.trim_end_matches('/').to_string();
                let Some(rel) = below(&name, inner) else { continue };
                let at = target(rel);
                if raw.is_dir() {
                    std::fs::create_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))?;
                    continue;
                }
                if raw.is_symlink() {
                    out.skipped += 1;
                    continue;
                }
                if raw.encrypted() {
                    return Err(format!("{name} needs a password: encrypted entries aren't unpacked"));
                }
                drop(raw);
                let e = z.by_index(i).map_err(|e| e.to_string())?;
                let (size, modified, mode) = (e.size(), e.last_modified().and_then(zip_local_time), e.unix_mode());
                write_file(e, size, &at, modified, mode, cancel, progress).map_err(|err| format!("{name}: {err}"))?;
            }
        }
        _ => {
            let reader: Box<dyn Read> = if format == Format::TarGz { Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(f))) } else { Box::new(std::io::BufReader::new(f)) };
            let mut t = tar::Archive::new(reader);
            for e in t.entries().map_err(|e| e.to_string())? {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled".into());
                }
                let e = e.map_err(|e| e.to_string())?;
                let Ok(p) = e.path() else { continue };
                let name = p.to_string_lossy().trim_start_matches("./").trim_end_matches('/').to_string();
                let Some(rel) = below(&name, inner) else { continue };
                // (checked from the index already; the stream is read again)
                if !safe_name(&name) {
                    return Err(format!("the archive holds an unsafe name ({name})"));
                }
                let at = target(rel);
                let kind = e.header().entry_type();
                if kind.is_dir() {
                    std::fs::create_dir_all(&at).map_err(|e| format!("{}: {e}", at.display()))?;
                    continue;
                }
                if !(kind.is_file() || kind == tar::EntryType::Continuous) {
                    out.skipped += 1;
                    continue;
                }
                let size = e.size();
                let modified = e.header().mtime().ok().map(|s| SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s));
                let mode = e.header().mode().ok();
                write_file(e, size, &at, modified, mode, cancel, progress).map_err(|err| format!("{name}: {err}"))?;
                if file {
                    break; // the one file: done
                }
            }
        }
    }
    if std::fs::symlink_metadata(to).is_err() {
        return Err("not in the archive".into());
    }
    Ok(out)
}

/// One file out of an archive: never more than it declares (one byte more means it
/// lies), its date and permission bits (no setuid) kept.
fn write_file(mut r: impl Read, size: u64, at: &Path, modified: Option<SystemTime>, mode: Option<u32>, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<(), String> {
    use std::io::Write;
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let mut w = std::fs::OpenOptions::new().write(true).create_new(true).open(at).map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; 1 << 20];
    let mut written = 0u64;
    loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let want = buf.len().min((size + 1 - written) as usize);
        if want == 0 {
            break;
        }
        let n = r.read(&mut buf[..want]).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        written += n as u64;
        progress(n as u64);
    }
    if written != size {
        return Err(format!("isn't what the archive says it is ({} declared, {} or more inside)", size, written));
    }
    if let Some(t) = modified {
        let _ = w.set_modified(t);
    }
    #[cfg(unix)]
    if let Some(m) = mode {
        use std::os::unix::fs::PermissionsExt;
        let _ = w.set_permissions(std::fs::Permissions::from_mode(m & 0o777));
    }
    #[cfg(not(unix))]
    let _ = mode;
    Ok(())
}

/// A zip's date as a moment: zips store the local time without a zone (as `:zip_each`
/// writes them).
fn zip_local_time(t: zip::DateTime) -> Option<SystemTime> {
    let d = chrono::NaiveDate::from_ymd_opt(t.year() as i32, t.month() as u32, t.day() as u32)?.and_hms_opt(t.hour() as u32, t.minute() as u32, t.second() as u32)?;
    Some(SystemTime::from(d.and_local_timezone(chrono::Local).earliest()?))
}

/// The name an archive unpacks to when it holds several items: its name without the
/// archive extension (`pack.tar.gz` → `pack`).
pub fn unpacked_name(archive: &Path) -> String {
    let name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let lower = name.to_lowercase();
    let stem = [".tar.gz", ".tgz", ".tar"].iter().find(|x| lower.ends_with(*x)).map(|x| &name[..name.len() - x.len()]).or_else(|| name.rsplit_once('.').map(|(s, _)| s)).unwrap_or("");
    if stem.is_empty() || stem == name { format!("{name} (unpacked)") } else { stem.to_string() }
}

/// The first level of a listing: (name, is folder, files below, bytes below), folders
/// first. Folders that exist only as part of a path count too.
pub fn top_level(entries: &[Entry]) -> Vec<(String, bool, usize, u64)> {
    let mut map: std::collections::BTreeMap<String, (bool, usize, u64)> = std::collections::BTreeMap::new();
    for e in entries {
        let (first, rest) = match e.path.split_once('/') {
            Some((a, b)) => (a, Some(b)),
            None => (e.path.as_str(), None),
        };
        let is_dir = rest.is_some() || e.is_dir;
        let slot = map.entry(first.to_string()).or_insert((is_dir, 0, 0));
        slot.0 |= is_dir;
        if !e.is_dir {
            slot.1 += 1;
            slot.2 += e.size;
        }
    }
    let mut v: Vec<(String, bool, usize, u64)> = map.into_iter().map(|(n, (d, c, b))| (n, d, c, b)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::listing::natural_cmp(&a.0, &b.0)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn only_a_few_listings_kept() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..(INDEX_KEPT + 3) {
            let zp = d.path().join(format!("p{i}.zip"));
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            z.start_file("a.txt", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
            index(&zp).unwrap();
            let kept = INDEX.lock().unwrap().as_ref().map_or(0, |c| c.len());
            assert!(kept <= INDEX_KEPT, "{kept} listings kept");
        }
        // the one used last is among them
        let last = d.path().join(format!("p{}.zip", INDEX_KEPT + 2));
        assert!(INDEX.lock().unwrap().as_ref().unwrap().contains_key(&last));
    }

    fn zip_of(path: &Path, files: &[(&str, &[u8])]) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (n, body) in files {
            z.start_file(*n, opts).unwrap();
            z.write_all(body).unwrap();
        }
        z.finish().unwrap();
    }

    fn unpack_to(archive: &Path, inner: &str, to: &Path) -> Result<Unpacked, String> {
        extract(archive, inner, to, &std::sync::atomic::AtomicBool::new(false), &mut |_| {})
    }

    #[test]
    fn items_are_unpacked_with_their_dates() {
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("pack.zip");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        let when = zip::DateTime::from_date_and_time(2020, 5, 17, 10, 30, 0).unwrap();
        let opts = zip::write::SimpleFileOptions::default().last_modified_time(when);
        z.add_directory("docs/empty", opts).unwrap();
        for (n, body) in [("docs/a.txt", "hello"), ("docs/deep/b.txt", "bb"), ("top.txt", "t")] {
            z.start_file(n, opts).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.add_symlink("docs/link", "a.txt", opts).unwrap();
        z.finish().unwrap();
        // a folder with everything below, the empty folder too; the link left out
        let out = d.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let left = unpack_to(&zp, "docs", &out.join("docs")).unwrap();
        assert_eq!(left.skipped, 1, "the link");
        assert_eq!(std::fs::read_to_string(out.join("docs/a.txt")).unwrap(), "hello");
        assert_eq!(std::fs::read_to_string(out.join("docs/deep/b.txt")).unwrap(), "bb");
        assert!(out.join("docs/empty").is_dir());
        assert!(std::fs::symlink_metadata(out.join("docs/link")).is_err());
        let t = std::fs::metadata(out.join("docs/a.txt")).unwrap().modified().unwrap();
        assert_eq!(t, zip_local_time(when).unwrap(), "the date kept (local time)");
        // one file, under another name; a taken name refused
        unpack_to(&zp, "top.txt", &out.join("renamed.txt")).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("renamed.txt")).unwrap(), "t");
        assert!(unpack_to(&zp, "top.txt", &out.join("renamed.txt")).is_err());
        // all of it; nothing there
        unpack_to(&zp, "", &out.join("all")).unwrap();
        assert!(out.join("all/docs/deep/b.txt").exists() && out.join("all/top.txt").exists());
        assert!(unpack_to(&zp, "nope", &out.join("nope")).is_err() && !out.join("nope").exists());
        // the room a copy needs, from the index
        let mut items = items_below(&zp.join("docs")).unwrap();
        items.sort();
        // (the link counts as its target's name: 5 bytes; a little more room asked)
        assert_eq!(items.iter().filter(|i| !i.2).map(|i| i.1).sum::<u64>(), 5 + 2 + 5);
        // tar.gz
        let tp = d.path().join("src.tar.gz");
        let mut t = tar::Builder::new(flate2::write::GzEncoder::new(std::fs::File::create(&tp).unwrap(), flate2::Compression::fast()));
        for (n, body) in [("src/main.rs", &b"fn main() {}"[..]), ("src/lib/x.rs", b"x")] {
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mtime(1_600_000_000);
            h.set_mode(0o644);
            h.set_cksum();
            t.append_data(&mut h, n, body).unwrap();
        }
        t.into_inner().unwrap().finish().unwrap();
        unpack_to(&tp, "src", &out.join("src")).unwrap();
        assert_eq!(std::fs::read_to_string(out.join("src/main.rs")).unwrap(), "fn main() {}");
        assert_eq!(std::fs::read_to_string(out.join("src/lib/x.rs")).unwrap(), "x");
        let t = std::fs::metadata(out.join("src/main.rs")).unwrap().modified().unwrap();
        assert_eq!(t, SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000));
        // names
        assert_eq!(unpacked_name(&tp), "src");
        assert_eq!(unpacked_name(Path::new("a/pack.ZIP")), "pack");
        assert_eq!(unpacked_name(Path::new("a/x.tgz")), "x");
        assert_eq!(unpacked_name(Path::new("a/noext")), "noext (unpacked)");
    }

    #[test]
    fn unsafe_names_are_refused_before_anything_is_written() {
        let d = tempfile::tempdir().unwrap();
        for evil in ["docs/../../evil.txt", "/abs/evil.txt", "docs/..\\evil.txt", "C:/evil.txt"] {
            let zp = d.path().join("evil.zip");
            let _ = std::fs::remove_file(&zp);
            index_forget(&zp);
            zip_of(&zp, &[("docs/fine.txt", b"ok"), (evil, b"bad")]);
            let out = d.path().join("out");
            let e = unpack_to(&zp, "", &out).unwrap_err();
            assert!(e.contains("unsafe"), "{evil}: {e}");
            assert!(!out.exists(), "{evil}: nothing written");
            // the folder it hides in: refused too
            if evil.starts_with("docs/") {
                assert!(unpack_to(&zp, "docs", &out).is_err() && !out.exists(), "{evil}");
            }
            assert!(!d.path().join("evil.txt").exists());
        }
    }

    #[test]
    fn an_entry_bigger_than_it_says_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let zp = d.path().join("bomb.zip");
        zip_of(&zp, &[("a.txt", b"0123456789")]);
        // the sizes in both headers say 5, the data is 10 bytes
        let mut bytes = std::fs::read(&zp).unwrap();
        let mut patch = |sig: &[u8], at: usize| {
            let i = bytes.windows(4).position(|w| w == sig).unwrap();
            bytes[i + at..i + at + 4].copy_from_slice(&5u32.to_le_bytes());
        };
        patch(b"PK\x03\x04", 22);
        patch(b"PK\x01\x02", 24);
        std::fs::write(&zp, &bytes).unwrap();
        let out = d.path().join("a.txt");
        assert!(unpack_to(&zp, "a.txt", &out).is_err());
        assert!(!out.exists(), "nothing left behind");
    }

    #[test]
    fn zip_and_tar_gz() {
        let d = tempfile::tempdir().unwrap();
        // a zip with a folder only implied by its files, under another extension
        let zp = d.path().join("pack.nupkg");
        let mut z = zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        z.start_file("docs/a.txt", opts).unwrap();
        z.write_all(b"hello").unwrap();
        z.start_file("readme.md", opts).unwrap();
        z.write_all(b"hi").unwrap();
        z.finish().unwrap();
        assert_eq!(detect(&zp), Some(Format::Zip));
        let l = list(&zp, Format::Zip, 100).unwrap();
        assert_eq!(l.entries.len(), 2);
        assert_eq!(top_level(&l.entries), vec![("docs".to_string(), true, 1, 5), ("readme.md".to_string(), false, 1, 2)]);

        // tar.gz
        let tp = d.path().join("src.tar.gz");
        let gz = flate2::write::GzEncoder::new(std::fs::File::create(&tp).unwrap(), flate2::Compression::fast());
        let mut t = tar::Builder::new(gz);
        let mut h = tar::Header::new_gnu();
        h.set_size(3);
        h.set_cksum();
        t.append_data(&mut h, "src/main.rs", &b"abc"[..]).unwrap();
        t.into_inner().unwrap().finish().unwrap();
        assert_eq!(detect(&tp), Some(Format::TarGz));
        let l = list(&tp, Format::TarGz, 100).unwrap();
        assert_eq!(l.entries.len(), 1);
        assert_eq!((l.entries[0].path.as_str(), l.entries[0].is_dir, l.entries[0].size), ("src/main.rs", false, 3));
        // a limit stops early
        assert!(list(&zp, Format::Zip, 1).unwrap().truncated);
        // browsing: a path through the archive, folders implied by their files
        assert_eq!(split(&zp.join("docs/a.txt")), Some((zp.clone(), "docs/a.txt".to_string())));
        assert_eq!(split(&zp), Some((zp.clone(), String::new())));
        assert_eq!(split(d.path()), None, "a real folder");
        let l = index(&zp).unwrap();
        let mut top = children(&l, "").unwrap();
        top.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(top.iter().map(|c| (c.0.as_str(), c.1, c.2)).collect::<Vec<_>>(), [("docs", true, 5), ("readme.md", false, 2)]);
        assert!(children(&l, "readme.md").is_none() && children(&l, "nope").is_none());
        let e = read_dir(&zp, "docs", &zp.join("docs")).unwrap();
        assert_eq!((e[0].name.as_str(), e[0].path.clone()), ("a.txt", zp.join("docs/a.txt")));
        // one entry unpacked for a look, into the given folder; too big refused
        let tmp = d.path().join("peek");
        let f = extract_into(&tmp, &zp, "docs/a.txt", 100).unwrap();
        assert!(f.starts_with(&tmp));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "hello");
        assert!(extract_into(&tmp, &zp, "docs/a.txt", 2).is_err());
        assert!(extract_into(&tmp, &zp, "../x", 100).is_err());
        assert!(extract_into(&tmp, &zp, "..\\..\\x.exe", 100).is_err(), "Windows separators");
        assert!(extract_into(&tmp, &zp, "C:x", 100).is_err());
        assert_eq!(std::fs::read_to_string(extract_into(&tmp, &tp, "src/main.rs", 100).unwrap()).unwrap(), "abc");
        // not an archive
        let txt = d.path().join("a.txt");
        std::fs::write(&txt, "plain").unwrap();
        assert_eq!(detect(&txt), None);
    }
}
