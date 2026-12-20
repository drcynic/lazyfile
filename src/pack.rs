//! Packing a folder into a zip (`:zip_each`), checked before the folder may go.
//!
//! - The zip holds the folder itself (`photos/…`), so unpacking it brings the folder back.
//! - Files already compressed (photos, videos, archives) are stored, the rest deflated.
//! - Symlinks are stored as links, never followed; empty folders are kept; dates and
//!   unix permissions are kept.
//! - [`check`] reads the written zip back in full: every file there, with the size and
//!   CRC-32 its original had while being packed.
use anyhow::{Context, Result, bail};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// What went into the zip, to check it against: entry name → (size, CRC-32); folders
/// and links with size 0 and CRC 0.
pub type Packed = std::collections::HashMap<String, (u64, u32)>;

/// Extensions whose files are stored, not deflated (it wouldn't make them smaller).
const STORED: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "heic", "heif", "avif", "mp4", "mov", "m4v", "mkv", "avi", "webm", "mp3", "m4a", "aac", "ogg", "opus", "flac", "zip", "gz", "tgz", "bz2", "xz",
    "zst", "7z", "rar", "jar", "apk", "docx", "xlsx", "pptx", "odt", "epub",
];

/// Pack `folder` into the zip file `out` (created; must not exist). `progress` gets the
/// bytes read as they go; `cancel` stops it (the half-written file is removed).
#[cfg(test)]
pub fn zip_folder(folder: &Path, out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<Packed> {
    zip_items(&[folder.to_path_buf()], out, cancel, progress, &mut |_| {})
}

/// Pack files and folders into the zip file `out`, each at its top by its name (`:zip`).
/// Two with the same name: refused before anything is written. `at` gets each file as
/// it starts: the items in the order given, inside each folder by name, depth first.
pub fn zip_items(items: &[std::path::PathBuf], out: &Path, cancel: &AtomicBool, progress: &mut dyn FnMut(u64), at: &mut dyn FnMut(&Path)) -> Result<Packed> {
    let mut names = std::collections::HashSet::new();
    for i in items {
        let n = i.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !names.insert(n) {
            bail!("two items are named {}: a zip holds one", i.file_name().unwrap_or_default().to_string_lossy());
        }
    }
    // only a file made here is removed when it fails
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(out).with_context(|| out.display().to_string())?;
    let res = write(file, items, cancel, progress, at);
    if res.is_err() {
        let _ = std::fs::remove_file(out);
    }
    res
}

fn write(file: std::fs::File, items: &[std::path::PathBuf], cancel: &AtomicBool, progress: &mut dyn FnMut(u64), at: &mut dyn FnMut(&Path)) -> Result<Packed> {
    let mut zip = ZipWriter::new(std::io::BufWriter::new(Synced { f: file, unsynced: 0 }));
    let mut packed = Packed::new();
    let mut buf = vec![0u8; 1 << 20];
    // the items in the order given; a folder's items by name, depth first (the order the
    // lists tell done from waiting by)
    for item in items {
        let top = item.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "folder".into());
        walk(&mut zip, &mut packed, item, top, &mut buf, cancel, progress, at)?;
    }
    let w = zip.finish()?;
    let s = w.into_inner().map_err(|e| e.into_error())?;
    s.f.sync_all()?;
    Ok(packed)
}

/// Written to the disk as it goes, a part at a time: else the system keeps it all in
/// memory, the bar (bytes read) runs ahead, and the end waits for gigabytes to reach a
/// slow drive with nothing moving.
struct Synced {
    f: std::fs::File,
    unsynced: u64,
}

const SYNC_EVERY: u64 = 64 << 20;

impl Write for Synced {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let n = self.f.write(buf)?;
        self.unsynced += n as u64;
        if self.unsynced >= SYNC_EVERY {
            self.f.sync_data()?;
            self.unsynced = 0;
        }
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.f.flush()
    }
}

impl std::io::Seek for Synced {
    fn seek(&mut self, pos: std::io::SeekFrom) -> std::io::Result<u64> {
        self.f.seek(pos)
    }
}

/// `path` as `entry`: a folder with everything below it, by name.
#[allow(clippy::too_many_arguments)]
fn walk<W: Write + std::io::Seek>(zip: &mut ZipWriter<W>, packed: &mut Packed, path: &Path, entry: String, buf: &mut [u8], cancel: &AtomicBool, progress: &mut dyn FnMut(u64), at: &mut dyn FnMut(&Path)) -> Result<()> {
    if cancel.load(Ordering::Relaxed) {
        bail!("cancelled");
    }
    let m = std::fs::symlink_metadata(path).with_context(|| path.display().to_string())?;
    if !m.is_dir() {
        at(path);
        return add(zip, packed, path, &m, entry, buf, cancel, progress);
    }
    zip.add_directory(format!("{entry}/"), options(&m, CompressionMethod::Stored))?;
    packed.insert(format!("{entry}/"), (0, 0));
    let mut entries: Vec<_> = std::fs::read_dir(path).with_context(|| path.display().to_string())?.collect::<std::io::Result<_>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        walk(zip, packed, &e.path(), format!("{entry}/{}", e.file_name().to_string_lossy()), buf, cancel, progress, at)?;
    }
    Ok(())
}

/// A file (read, its CRC-32 noted) or a link (stored as a link) as `entry`; sockets and
/// devices are not files to keep.
#[allow(clippy::too_many_arguments)]
fn add<W: Write + std::io::Seek>(zip: &mut ZipWriter<W>, packed: &mut Packed, path: &Path, m: &std::fs::Metadata, entry: String, buf: &mut [u8], cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<()> {
    if m.file_type().is_symlink() {
        let target = std::fs::read_link(path)?;
        zip.add_symlink(&entry, target.to_string_lossy(), options(m, CompressionMethod::Stored))?;
        packed.insert(entry, (0, 0));
    } else if m.is_file() {
        let ext = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
        let method = if STORED.contains(&ext.as_str()) { CompressionMethod::Stored } else { CompressionMethod::Deflated };
        zip.start_file(&entry, options(m, method).large_file(m.len() >= u32::MAX as u64))?;
        let mut src = std::fs::File::open(path).with_context(|| path.display().to_string())?;
        let mut crc = flate2::Crc::new();
        let mut size = 0u64;
        loop {
            let n = src.read(buf)?;
            if n == 0 {
                break;
            }
            crc.update(&buf[..n]);
            zip.write_all(&buf[..n])?;
            size += n as u64;
            progress(n as u64);
            if cancel.load(Ordering::Relaxed) {
                bail!("cancelled");
            }
        }
        packed.insert(entry, (size, crc.sum()));
    }
    Ok(())
}

fn options(m: &std::fs::Metadata, method: CompressionMethod) -> SimpleFileOptions {
    let mut o = SimpleFileOptions::default().compression_method(method);
    if let Some(t) = m.modified().ok().and_then(zip_time) {
        o = o.last_modified_time(t);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        o = o.unix_permissions(m.permissions().mode() & 0o7777);
    }
    o
}

fn zip_time(t: std::time::SystemTime) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let l: chrono::DateTime<chrono::Local> = t.into();
    zip::DateTime::from_date_and_time(l.year().try_into().ok()?, l.month() as u8, l.day() as u8, l.hour() as u8, l.minute() as u8, l.second() as u8).ok()
}

/// Read the zip back in full: every entry packed is there, files with their size and
/// CRC-32 (decompressing each, so a damaged zip fails here, not when unpacking it later).
pub fn check(zip_path: &Path, packed: &Packed, cancel: &AtomicBool, progress: &mut dyn FnMut(u64)) -> Result<()> {
    // (buffered: the entries are read in small pieces)
    let mut z = zip::ZipArchive::new(std::io::BufReader::with_capacity(1 << 20, std::fs::File::open(zip_path)?)).context("reading the zip back")?;
    if z.len() != packed.len() {
        bail!("the zip holds {} entries, {} were packed", z.len(), packed.len());
    }
    let mut buf = vec![0u8; 1 << 20];
    for i in 0..z.len() {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        let mut f = z.by_index(i)?;
        let name = f.name()?.to_string();
        let Some(&(size, crc)) = packed.get(&name) else { bail!("{name} is in the zip but wasn't packed") };
        if f.is_dir() || f.is_symlink() {
            continue;
        }
        if f.crc32() != crc {
            bail!("{name}: checksum differs in the zip");
        }
        let mut c = flate2::Crc::new();
        let mut n = 0u64;
        loop {
            let k = f.read(&mut buf).with_context(|| format!("{name} in the zip"))?;
            if k == 0 {
                break;
            }
            c.update(&buf[..k]);
            n += k as u64;
            progress(k as u64);
        }
        if n != size || c.sum() != crc {
            bail!("{name}: what the zip gives back differs from the original");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packs_checks_and_keeps_the_folder_inside() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("project");
        std::fs::create_dir_all(f.join("src/empty")).unwrap();
        std::fs::write(f.join("src/main.c"), "int main() { return 0; }\n".repeat(100)).unwrap();
        std::fs::write(f.join("photo.jpg"), vec![7u8; 5000]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("src/main.c", f.join("link")).unwrap();
        let out = d.path().join("project.zip.part");
        let stop = AtomicBool::new(false);
        let mut read = 0;
        let packed = zip_folder(&f, &out, &stop, &mut |n| read += n).unwrap();
        assert_eq!(read, 2500 + 5000);
        check(&out, &packed, &stop, &mut |_| {}).unwrap();
        let mut z = zip::ZipArchive::new(std::fs::File::open(&out).unwrap()).unwrap();
        let names: Vec<String> = (0..z.len()).map(|i| z.by_index(i).unwrap().name().unwrap().to_string()).collect();
        for n in ["project/", "project/src/", "project/src/empty/", "project/src/main.c", "project/photo.jpg"] {
            assert!(names.contains(&n.to_string()), "{n} in {names:?}");
        }
        assert_eq!(z.by_name("project/photo.jpg").unwrap().compression(), CompressionMethod::Stored);
        assert_eq!(z.by_name("project/src/main.c").unwrap().compression(), CompressionMethod::Deflated);
        #[cfg(unix)]
        assert!(z.by_name("project/link").unwrap().is_symlink());
    }

    #[test]
    fn a_damaged_zip_fails_the_check_and_cancel_leaves_nothing() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("p");
        std::fs::create_dir(&f).unwrap();
        std::fs::write(f.join("a.txt"), "hello hello hello").unwrap();
        let out = d.path().join("p.zip.part");
        let stop = AtomicBool::new(false);
        let mut packed = zip_folder(&f, &out, &stop, &mut |_| {}).unwrap();
        // as if the file had been different while packing
        packed.get_mut("p/a.txt").unwrap().1 ^= 1;
        assert!(check(&out, &packed, &stop, &mut |_| {}).is_err());
        std::fs::remove_file(&out).unwrap();
        stop.store(true, Ordering::Relaxed);
        assert!(zip_folder(&f, &out, &stop, &mut |_| {}).is_err());
        assert!(!out.exists(), "a cancelled zip is removed");
        // the target taken: refused, nothing overwritten
        std::fs::write(&out, "mine").unwrap();
        stop.store(false, Ordering::Relaxed);
        assert!(zip_folder(&f, &out, &stop, &mut |_| {}).is_err());
        assert_eq!(std::fs::read_to_string(&out).unwrap(), "mine");
    }
}
