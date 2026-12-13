//! When a photo or video was taken, for renaming by date (`$T`).
//!
//! Photos: EXIF `DateTimeOriginal` (else `DateTimeDigitized`, else `DateTime`), the
//! camera's local time as written. Videos (MP4, MOV, M4V, 3GP): the creation time in the
//! `mvhd` box, UTC, shown in local time. Anything else, or files without these: the
//! modification date, marked as such.
use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Taken {
    pub time: NaiveDateTime,
    /// From the file's own metadata (not the modification date).
    pub exact: bool,
}

/// The default `$T` format.
pub const DEFAULT_FORMAT: &str = "YYYY-MM-DD hhmmss";

const PHOTOS: &[&str] = &["jpg", "jpeg", "heic", "heif", "tif", "tiff", "png", "webp", "dng", "avif"];
const VIDEOS: &[&str] = &["mp4", "mov", "m4v", "3gp", "3g2"];

pub fn read(path: &Path) -> Option<Taken> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let exact = if PHOTOS.contains(&ext.as_str()) {
        exif_time(path)
    } else if VIDEOS.contains(&ext.as_str()) {
        video_time(path)
    } else {
        None
    };
    if let Some(time) = exact {
        return Some(Taken { time, exact: true });
    }
    let modified = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    Some(Taken { time: chrono::DateTime::<Local>::from(modified).naive_local(), exact: false })
}

fn exif_time(path: &Path) -> Option<NaiveDateTime> {
    let f = std::fs::File::open(path).ok()?;
    let ex = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(f)).ok()?;
    use exif::{In, Tag, Value};
    [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime].into_iter().find_map(|t| {
        let field = ex.get_field(t, In::PRIMARY)?;
        let Value::Ascii(v) = &field.value else { return None };
        let s = String::from_utf8_lossy(v.first()?);
        NaiveDateTime::parse_from_str(s.trim(), "%Y:%m:%d %H:%M:%S").ok()
    })
}

/// The `moov/mvhd` creation time of an MP4/QuickTime file.
fn video_time(path: &Path) -> Option<NaiveDateTime> {
    let mut f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    let (moov, moov_end) = find_box(&mut f, 0, len, b"moov")?;
    let (mvhd, _) = find_box(&mut f, moov, moov_end, b"mvhd")?;
    f.seek(SeekFrom::Start(mvhd)).ok()?;
    let mut head = [0u8; 12];
    f.read_exact(&mut head).ok()?;
    let secs = if head[0] == 1 { u64::from_be_bytes(head[4..12].try_into().ok()?) } else { u32::from_be_bytes(head[4..8].try_into().ok()?) as u64 };
    // seconds since 1904-01-01 UTC; 0 means not set
    const FROM_1904: i64 = 2_082_844_800;
    let unix = (secs as i64).checked_sub(FROM_1904).filter(|_| secs > 0)?;
    let utc = chrono::DateTime::from_timestamp(unix, 0)?;
    Some(Local.from_utc_datetime(&utc.naive_utc()).naive_local())
}

/// The box `kind` between `start` and `end`: (where its content starts, where it ends).
fn find_box(f: &mut std::fs::File, start: u64, end: u64, kind: &[u8; 4]) -> Option<(u64, u64)> {
    let mut at = start;
    while at + 8 <= end {
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 8];
        f.read_exact(&mut h).ok()?;
        let mut size = u32::from_be_bytes(h[0..4].try_into().ok()?) as u64;
        let mut header = 8;
        if size == 1 {
            let mut big = [0u8; 8];
            f.read_exact(&mut big).ok()?;
            size = u64::from_be_bytes(big);
            header = 16;
        } else if size == 0 {
            size = end - at;
        }
        if size < header {
            return None;
        }
        if &h[4..8] == kind {
            return Some((at + header, (at + size).min(end)));
        }
        at += size;
    }
    None
}

/// A time written in `format`: `YYYY YY MM DD hh mm ss` are replaced, the rest kept.
pub fn format(time: &NaiveDateTime, format: &str) -> String {
    use chrono::{Datelike, Timelike};
    let mut out = String::new();
    let mut rest = format;
    while !rest.is_empty() {
        let (text, n) = if rest.starts_with("YYYY") {
            (format!("{:04}", time.year()), 4)
        } else {
            match rest.get(..2) {
                Some("YY") => (format!("{:02}", time.year().rem_euclid(100)), 2),
                Some("MM") => (format!("{:02}", time.month()), 2),
                Some("DD") => (format!("{:02}", time.day()), 2),
                Some("hh") => (format!("{:02}", time.hour()), 2),
                Some("mm") => (format!("{:02}", time.minute()), 2),
                Some("ss") => (format!("{:02}", time.second()), 2),
                _ => {
                    let c = rest.chars().next().expect("not empty");
                    (c.to_string(), c.len_utf8())
                }
            }
        };
        out.push_str(&text);
        rest = &rest[n..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn formats() {
        let t = time("2026-08-07 14:03:05");
        assert_eq!(format(&t, DEFAULT_FORMAT), "2026-08-07 140305");
        assert_eq!(format(&t, "YYYY-MM"), "2026-08");
        assert_eq!(format(&t, "YYMMDD_hh.mm.ss"), "260807_14.03.05");
        assert_eq!(format(&t, "Ürlaub YYYY"), "Ürlaub 2026");
    }

    /// A minimal MP4: `ftyp`, a `free` box, then `moov` with a version-0 `mvhd`.
    fn mp4(secs_1904: u32) -> Vec<u8> {
        let mut mvhd = vec![0u8; 4]; // version 0, flags
        mvhd.extend(secs_1904.to_be_bytes()); // creation
        mvhd.extend(secs_1904.to_be_bytes()); // modification
        mvhd.extend([0u8; 88]);
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend(kind);
            b.extend(body);
            b
        };
        let mut out = boxed(b"ftyp", b"isom\0\0\0\0isom");
        out.extend(boxed(b"free", &[0u8; 100]));
        out.extend(boxed(b"moov", &boxed(b"mvhd", &mvhd)));
        out
    }

    #[test]
    fn videos_photos_and_the_file_date() {
        let d = tempfile::tempdir().unwrap();
        // 2020-01-02 03:04:05 UTC
        let unix = chrono::NaiveDate::from_ymd_opt(2020, 1, 2).unwrap().and_hms_opt(3, 4, 5).unwrap().and_utc().timestamp();
        let v = d.path().join("MOV_0001.mov");
        std::fs::write(&v, mp4((unix + 2_082_844_800) as u32)).unwrap();
        let t = read(&v).unwrap();
        assert!(t.exact);
        assert_eq!(t.time, Local.timestamp_opt(unix, 0).unwrap().naive_local());
        // no creation time, a broken file, a photo without EXIF, a text file: the file date
        for (name, bytes) in [("empty.mp4", mp4(0)), ("broken.mov", b"\0\0\0\x02moov".to_vec()), ("IMG_0001.jpg", b"not a jpeg".to_vec()), ("notes.txt", b"x".to_vec())] {
            let p = d.path().join(name);
            std::fs::write(&p, bytes).unwrap();
            let t = read(&p).unwrap();
            assert!(!t.exact, "{name}");
        }
    }

    #[test]
    fn a_photo_with_exif() {
        // a JPEG holding only an APP1 EXIF segment with DateTimeOriginal
        let date = b"2019:05:06 07:08:09\0";
        let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
        // IFD0: one entry, ExifIFDPointer (0x8769) → offset 26
        tiff.extend([0, 1, 0x87, 0x69, 0, 4, 0, 0, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0]);
        // Exif IFD at 26: one entry, DateTimeOriginal (0x9003), ASCII, 20 bytes at 44
        tiff.extend([0, 1, 0x90, 0x03, 0, 2, 0, 0, 0, 20, 0, 0, 0, 44, 0, 0, 0, 0]);
        tiff.extend(date);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(&tiff);
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend(((app1.len() + 2) as u16).to_be_bytes());
        jpeg.extend(app1);
        jpeg.extend([0xFF, 0xD9]);
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("IMG_4711.JPG");
        std::fs::write(&p, jpeg).unwrap();
        assert_eq!(read(&p), Some(Taken { time: time("2019-05-06 07:08:09"), exact: true }));
    }
}
