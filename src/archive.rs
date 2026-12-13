//! Reading archives: zip (and everything built on it, like .jar, .nupkg, .docx),
//! tar and gzip-compressed tar. Only listing for now; nothing is ever written.
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    Tar,
    TarGz,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Zip => "zip",
            Format::Tar => "tar",
            Format::TarGz => "tar.gz",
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
    None
}

/// One entry: its path inside (with `/`), whether it is a folder, its unpacked size.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

#[derive(Debug, Default)]
pub struct Listing {
    pub entries: Vec<Entry>,
    /// Stopped at the entry limit.
    pub truncated: bool,
    /// Entries that need a password.
    pub encrypted: usize,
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
                out.entries.push(Entry { path, is_dir: e.is_dir(), size: e.size() });
            }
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
                out.entries.push(Entry { path, is_dir: kind.is_dir(), size: if kind.is_file() { e.size() } else { 0 } });
            }
        }
    }
    Ok(out)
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
        assert_eq!(l.entries, vec![Entry { path: "src/main.rs".into(), is_dir: false, size: 3 }]);
        // a limit stops early
        assert!(list(&zp, Format::Zip, 1).unwrap().truncated);
        // not an archive
        let txt = d.path().join("a.txt");
        std::fs::write(&txt, "plain").unwrap();
        assert_eq!(detect(&txt), None);
    }
}
