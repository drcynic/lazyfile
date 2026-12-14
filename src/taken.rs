//! When and where a photo or video was taken, for renaming by date and place (`$T`,
//! `$P`).
//!
//! Photos: EXIF `DateTimeOriginal` (else `DateTimeDigitized`, else `DateTime`), the
//! camera's local time as written; the position from the EXIF GPS fields. Videos (MP4,
//! MOV, M4V, 3GP): the creation time in the `mvhd` box, UTC, shown in local time; the
//! position from `udta/©xyz` (ISO 6709). Anything else, or files without a date: the
//! modification date, marked as such.
use chrono::{Local, NaiveDateTime, TimeZone};
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Taken {
    pub time: NaiveDateTime,
    /// From the file's own metadata (not the modification date).
    pub exact: bool,
    /// Where (latitude, longitude in degrees; north and east positive).
    pub pos: Option<(f64, f64)>,
}

/// The default `$T` format.
pub const DEFAULT_FORMAT: &str = "YYYY-MM-DD hhmmss";

const PHOTOS: &[&str] = &["jpg", "jpeg", "heic", "heif", "tif", "tiff", "png", "webp", "dng", "avif"];
const VIDEOS: &[&str] = &["mp4", "mov", "m4v", "3gp", "3g2"];

pub fn read(path: &Path) -> Option<Taken> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (time, pos) = if PHOTOS.contains(&ext.as_str()) {
        exif_info(path)
    } else if VIDEOS.contains(&ext.as_str()) {
        video_info(path)
    } else {
        (None, None)
    };
    if let Some(time) = time {
        return Some(Taken { time, exact: true, pos });
    }
    let modified = std::fs::symlink_metadata(path).ok()?.modified().ok()?;
    Some(Taken { time: chrono::DateTime::<Local>::from(modified).naive_local(), exact: false, pos })
}

fn exif_info(path: &Path) -> (Option<NaiveDateTime>, Option<(f64, f64)>) {
    let Ok(f) = std::fs::File::open(path) else { return (None, None) };
    let Ok(ex) = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(f)) else { return (None, None) };
    use exif::{In, Tag, Value};
    let time = [Tag::DateTimeOriginal, Tag::DateTimeDigitized, Tag::DateTime].into_iter().find_map(|t| {
        let field = ex.get_field(t, In::PRIMARY)?;
        let Value::Ascii(v) = &field.value else { return None };
        let s = String::from_utf8_lossy(v.first()?);
        NaiveDateTime::parse_from_str(s.trim(), "%Y:%m:%d %H:%M:%S").ok()
    });
    // degrees, minutes, seconds; S and W negative
    let coord = |t: Tag, r: Tag, neg: u8| -> Option<f64> {
        let Value::Rational(v) = &ex.get_field(t, In::PRIMARY)?.value else { return None };
        let [d, m, s] = v.as_slice() else { return None };
        let deg = d.to_f64() + m.to_f64() / 60.0 + s.to_f64() / 3600.0;
        let sign = match &ex.get_field(r, In::PRIMARY).map(|f| &f.value) {
            Some(Value::Ascii(a)) if a.first().and_then(|x| x.first()) == Some(&neg) => -1.0,
            _ => 1.0,
        };
        deg.is_finite().then_some(sign * deg)
    };
    let pos = coord(Tag::GPSLatitude, Tag::GPSLatitudeRef, b'S').zip(coord(Tag::GPSLongitude, Tag::GPSLongitudeRef, b'W')).filter(|&(la, lo)| (la, lo) != (0.0, 0.0));
    (time, pos)
}

/// The `moov/mvhd` creation time and `moov/udta/©xyz` position of an MP4/QuickTime file.
fn video_info(path: &Path) -> (Option<NaiveDateTime>, Option<(f64, f64)>) {
    let Ok(mut f) = std::fs::File::open(path) else { return (None, None) };
    let Some(len) = f.metadata().ok().map(|m| m.len()) else { return (None, None) };
    let Some((moov, moov_end)) = find_box(&mut f, 0, len, b"moov") else { return (None, None) };
    (video_time(&mut f, moov, moov_end), video_pos(&mut f, moov, moov_end))
}

fn video_pos(f: &mut std::fs::File, moov: u64, moov_end: u64) -> Option<(f64, f64)> {
    let (udta, udta_end) = find_box(f, moov, moov_end, b"udta")?;
    let (xyz, xyz_end) = find_box(f, udta, udta_end, b"\xa9xyz")?;
    // 2 bytes length, 2 bytes language, then text like "+52.5200+013.4050+034.000/"
    let n = (xyz_end - xyz).min(64) as usize;
    f.seek(SeekFrom::Start(xyz)).ok()?;
    let mut b = vec![0u8; n];
    f.read_exact(&mut b).ok()?;
    iso6709(&String::from_utf8_lossy(b.get(4..)?))
}

/// The first two numbers of an ISO 6709 position (`+52.5200+013.4050/`).
fn iso6709(s: &str) -> Option<(f64, f64)> {
    let mut nums = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if (c == '+' || c == '-' || c == '/') && !cur.is_empty() {
            nums.push(cur.parse::<f64>().ok()?);
            cur.clear();
        }
        if c == '/' {
            break;
        }
        if c == '+' || c == '-' || c == '.' || c.is_ascii_digit() {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        nums.push(cur.parse::<f64>().ok()?);
    }
    match nums.as_slice() {
        [la, lo, ..] if la.abs() <= 90.0 && lo.abs() <= 180.0 => Some((*la, *lo)),
        _ => None,
    }
}

fn video_time(f: &mut std::fs::File, moov: u64, moov_end: u64) -> Option<NaiveDateTime> {
    let (mvhd, _) = find_box(f, moov, moov_end, b"mvhd")?;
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
fn find_box(f: &mut std::fs::File, start: u64, end: u64, kind: &[u8]) -> Option<(u64, u64)> {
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

    /// A JPEG holding only an APP1 EXIF segment: DateTimeOriginal and, with `gps`, a
    /// position (52°31' N, 13°24' W or E).
    fn jpeg(gps: Option<u8>) -> Vec<u8> {
        let mut t: Vec<u8> = b"MM\0\x2a\0\0\0\x08".to_vec();
        let u16 = |t: &mut Vec<u8>, v: u16| t.extend(v.to_be_bytes());
        let u32 = |t: &mut Vec<u8>, v: u32| t.extend(v.to_be_bytes());
        let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32| {
            t.extend(tag.to_be_bytes());
            t.extend(kind.to_be_bytes());
            t.extend(count.to_be_bytes());
            t.extend(value.to_be_bytes());
        };
        // IFD0 at 8: the Exif and GPS pointers (38, 76)
        u16(&mut t, 2);
        entry(&mut t, 0x8769, 4, 1, 38);
        entry(&mut t, 0x8825, 4, 1, 76);
        u32(&mut t, 0);
        // Exif IFD at 38: DateTimeOriginal, 20 bytes at 56
        u16(&mut t, 1);
        entry(&mut t, 0x9003, 2, 20, 56);
        u32(&mut t, 0);
        t.extend(b"2019:05:06 07:08:09\0");
        // GPS IFD at 76: refs inline, rationals at 130 and 154
        let (lat_ref, lon_ref) = (b'N', gps.unwrap_or(b'E'));
        u16(&mut t, if gps.is_some() { 4 } else { 0 });
        if gps.is_some() {
            entry(&mut t, 1, 2, 2, u32::from_be_bytes([lat_ref, 0, 0, 0]));
            entry(&mut t, 2, 5, 3, 130);
            entry(&mut t, 3, 2, 2, u32::from_be_bytes([lon_ref, 0, 0, 0]));
            entry(&mut t, 4, 5, 3, 154);
        }
        u32(&mut t, 0);
        if gps.is_some() {
            for (n, d) in [(52, 1), (31, 1), (0, 1), (13, 1), (24, 1), (0, 1)] {
                u32(&mut t, n);
                u32(&mut t, d);
            }
        }
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(&t);
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend(((app1.len() + 2) as u16).to_be_bytes());
        out.extend(app1);
        out.extend([0xFF, 0xD9]);
        out
    }

    #[test]
    fn a_photo_with_exif() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("IMG_4711.JPG");
        std::fs::write(&p, jpeg(None)).unwrap();
        assert_eq!(read(&p), Some(Taken { time: time("2019-05-06 07:08:09"), exact: true, pos: None }));
        std::fs::write(&p, jpeg(Some(b'E'))).unwrap();
        let (la, lo) = read(&p).unwrap().pos.unwrap();
        assert!((la - 52.5167).abs() < 0.001 && (lo - 13.4).abs() < 0.001, "{la} {lo}");
        std::fs::write(&p, jpeg(Some(b'W'))).unwrap();
        assert!(read(&p).unwrap().pos.unwrap().1 < 0.0, "west is negative");
    }

    #[test]
    fn a_video_with_a_position() {
        assert_eq!(iso6709("+52.5200+013.4050+034.000/"), Some((52.52, 13.405)));
        assert_eq!(iso6709("-33.8688+151.2093/"), Some((-33.8688, 151.2093)));
        assert_eq!(iso6709("nonsense"), None);
        let boxed = |kind: &[u8], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend(kind);
            b.extend(body);
            b
        };
        let text = b"+42.3314-083.0458/";
        let mut xyz = (text.len() as u16).to_be_bytes().to_vec();
        xyz.extend([0x15, 0xc7]);
        xyz.extend(text);
        let mut file = mp4(1);
        // mp4() ends with moov: grow it by a udta box
        let udta = boxed(b"udta", &boxed(b"\xa9xyz", &xyz));
        let mvhd_len = 8 + 4 + 4 + 4 + 88;
        let moov_start = file.len() - (8 + mvhd_len);
        file.extend(&udta);
        let new_len = (8 + mvhd_len + udta.len()) as u32;
        file[moov_start..moov_start + 4].copy_from_slice(&new_len.to_be_bytes());
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("MOV_0001.MOV");
        std::fs::write(&p, file).unwrap();
        let (la, lo) = read(&p).unwrap().pos.unwrap();
        assert!((la - 42.3314).abs() < 1e-6 && (lo + 83.0458).abs() < 1e-6);
    }
}
