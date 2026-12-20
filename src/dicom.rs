//! DICOM (medical images): the picture of one frame, built in (dicom-rs, pure Rust), so
//! going through a series is as quick as through photos: no program started per file.
//! The file's own window (VOI LUT) is applied, MONOCHROME1 shown inverted, 12- and
//! 16-bit pictures narrowed to 8 bits. A multi-frame file turns its frames as pages.
//! Patient names and IDs are never shown: the facts are about the picture.
use dicom_object::{DefaultDicomObject, OpenFileOptions};
use dicom_pixeldata::{ConvertOptions, PixelDecoder};
use image::DynamicImage;
use std::path::Path;

/// Bigger pictures than this many pixels aren't decoded (as for JPEG 2000).
const PIXELS_MAX: u64 = 100_000_000;

/// Whether `path` is a DICOM file: `DICM` at byte 128 (the standard file format, whatever
/// the name: scanners often write names without an extension), or named `*.dcm` /
/// `*.dicom`.
pub fn is_dicom(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    if matches!(ext.as_deref(), Some("dcm" | "dicom")) {
        return true;
    }
    use std::io::Read;
    let mut head = [0u8; 132];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[128..] == b"DICM"
}

/// One frame of a DICOM file, and what to say about it.
pub struct Shown {
    pub image: DynamicImage,
    /// How many frames the file has (1 for most).
    pub frames: u32,
    /// Size first, then what the file says about the picture.
    pub facts: Vec<(String, String)>,
}

/// Read `path` and decode frame `frame` (from 0; past the last: the last).
pub fn read(path: &Path, frame: u32) -> Result<Shown, String> {
    let obj = OpenFileOptions::new().open_file(path).map_err(|e| e.to_string())?;
    let int = |name: &str| obj.element_by_name(name).ok().and_then(|e| e.to_int::<u32>().ok());
    let (w, h) = (int("Columns").unwrap_or(0), int("Rows").unwrap_or(0));
    if w == 0 || h == 0 {
        return Err("no picture in it".into());
    }
    if u64::from(w) * u64::from(h) > PIXELS_MAX {
        return Err(format!("too big to show ({w} × {h} px)"));
    }
    let frames = int("NumberOfFrames").unwrap_or(1).max(1);
    let frame = frame.min(frames - 1);
    let pixels = obj.decode_pixel_data_frame(frame).map_err(|e| e.to_string())?;
    // (one frame decoded: it is frame 0 of what came back)
    let image = pixels.to_dynamic_image_with_options(0, &ConvertOptions::new().force_8bit()).map_err(|e| e.to_string())?;
    Ok(Shown { image, frames, facts: facts(&obj, w, h, frames, frame) })
}

fn facts(obj: &DefaultDicomObject, w: u32, h: u32, frames: u32, frame: u32) -> Vec<(String, String)> {
    let text = |name: &str| {
        let s = obj.element_by_name(name).ok()?.to_str().ok()?.trim().replace('^', " ");
        (!s.is_empty()).then_some(s)
    };
    let mut f = vec![("Size".to_string(), format!("{w} × {h} px"))];
    if frames > 1 {
        f.push(("Frame".into(), format!("{} / {frames}", frame + 1)));
    }
    let what = [text("Modality"), text("BodyPartExamined")].into_iter().flatten().collect::<Vec<_>>().join(", ");
    if !what.is_empty() {
        f.push(("Modality".into(), what));
    }
    for (name, label) in [("StudyDescription", "Study"), ("SeriesDescription", "Series")] {
        if let Some(s) = text(name) {
            f.push((label.into(), s));
        }
    }
    if let Some(d) = text("StudyDate").or_else(|| text("ContentDate")) {
        f.push(("Taken".into(), date(&d)));
    }
    if let (Some(stored), Some(color)) = (text("BitsStored"), text("PhotometricInterpretation")) {
        f.push(("Pixels".into(), format!("{stored} bit, {}", color.to_lowercase())));
    }
    if let Some(c) = compression(obj.meta().transfer_syntax()) {
        f.push(("Compression".into(), c.into()));
    }
    f
}

/// A DICOM date (`20260115`) as `2026-01-15`; anything else as it is.
fn date(d: &str) -> String {
    if d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()) { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { d.to_string() }
}

/// The compression a transfer syntax names; None for the uncompressed ones.
fn compression(uid: &str) -> Option<&'static str> {
    Some(match uid.trim_end_matches(['\0', ' ']) {
        "1.2.840.10008.1.2" | "1.2.840.10008.1.2.1" | "1.2.840.10008.1.2.2" => return None,
        "1.2.840.10008.1.2.1.99" => "deflate",
        "1.2.840.10008.1.2.4.50" | "1.2.840.10008.1.2.4.51" => "JPEG",
        "1.2.840.10008.1.2.4.57" | "1.2.840.10008.1.2.4.70" => "JPEG lossless",
        "1.2.840.10008.1.2.4.80" | "1.2.840.10008.1.2.4.81" => "JPEG-LS",
        "1.2.840.10008.1.2.4.90" => "JPEG 2000 lossless",
        "1.2.840.10008.1.2.4.91" => "JPEG 2000",
        "1.2.840.10008.1.2.4.201" | "1.2.840.10008.1.2.4.202" | "1.2.840.10008.1.2.4.203" => "HTJ2K",
        "1.2.840.10008.1.2.5" => "RLE",
        _ => "other",
    })
}

/// A small DICOM file for tests: `frames` frames of `w` × `h` 8- or 16-bit grey pixels,
/// explicit VR little endian, with the standard preamble.
#[cfg(test)]
pub fn sample(w: u16, h: u16, frames: &[Vec<u16>], bits: u16, photometric: &str) -> Vec<u8> {
    fn el(out: &mut Vec<u8>, group: u16, elem: u16, vr: &[u8; 2], value: &[u8]) {
        let mut v = value.to_vec();
        if v.len() % 2 == 1 {
            v.push(if vr == b"UI" || vr == b"OB" { 0 } else { b' ' });
        }
        out.extend(group.to_le_bytes());
        out.extend(elem.to_le_bytes());
        out.extend(vr);
        if [b"OB", b"OW", b"UN", b"SQ", b"UT"].contains(&vr) {
            out.extend([0, 0]);
            out.extend((v.len() as u32).to_le_bytes());
        } else {
            out.extend((v.len() as u16).to_le_bytes());
        }
        out.extend(v);
    }
    let us = |n: u16| n.to_le_bytes().to_vec();
    let mut meta = Vec::new();
    el(&mut meta, 2, 1, b"OB", &[0, 1]);
    el(&mut meta, 2, 2, b"UI", b"1.2.840.10008.5.1.4.1.1.7");
    el(&mut meta, 2, 3, b"UI", b"1.2.3.4.5");
    el(&mut meta, 2, 0x10, b"UI", b"1.2.840.10008.1.2.1");
    let mut out = vec![0u8; 128];
    out.extend(b"DICM");
    el(&mut out, 2, 0, b"UL", &(meta.len() as u32).to_le_bytes());
    out.extend(meta);
    el(&mut out, 8, 0x16, b"UI", b"1.2.840.10008.5.1.4.1.1.7");
    el(&mut out, 8, 0x18, b"UI", b"1.2.3.4.5");
    el(&mut out, 8, 0x20, b"DA", b"20260115");
    el(&mut out, 8, 0x60, b"CS", b"OT");
    el(&mut out, 8, 0x1030, b"LO", b"Test study");
    el(&mut out, 0x10, 0x10, b"PN", b"Doe^Jane");
    el(&mut out, 0x18, 0x15, b"CS", b"HAND");
    el(&mut out, 0x28, 2, b"US", &us(1));
    el(&mut out, 0x28, 4, b"CS", photometric.as_bytes());
    el(&mut out, 0x28, 8, b"IS", frames.len().to_string().as_bytes());
    el(&mut out, 0x28, 0x10, b"US", &us(h));
    el(&mut out, 0x28, 0x11, b"US", &us(w));
    el(&mut out, 0x28, 0x100, b"US", &us(bits));
    el(&mut out, 0x28, 0x101, b"US", &us(bits));
    el(&mut out, 0x28, 0x102, b"US", &us(bits - 1));
    el(&mut out, 0x28, 0x103, b"US", &us(0));
    let data: Vec<u8> = frames.iter().flatten().flat_map(|&v| if bits == 8 { vec![v as u8] } else { v.to_le_bytes().to_vec() }).collect();
    el(&mut out, 0x7fe0, 0x10, if bits == 8 { b"OB" } else { b"OW" }, &data);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(n: usize, max: u16) -> Vec<u16> {
        (0..n).map(|i| (i as u32 * u32::from(max) / (n as u32 - 1)) as u16).collect()
    }

    #[test]
    fn found_by_content_or_name() {
        let d = tempfile::tempdir().unwrap();
        let scan = d.path().join("IM0001");
        std::fs::write(&scan, sample(4, 3, &[ramp(12, 255)], 8, "MONOCHROME2")).unwrap();
        assert!(is_dicom(&scan), "DICM at 128, no extension");
        let named = d.path().join("scan.DCM");
        std::fs::write(&named, b"not really").unwrap();
        assert!(is_dicom(&named));
        let other = d.path().join("notes.txt");
        std::fs::write(&other, vec![b'x'; 200]).unwrap();
        assert!(!is_dicom(&other));
        assert!(!is_dicom(&d.path().join("missing")));
    }

    #[test]
    fn a_frame_decoded_with_its_facts() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("scan.dcm");
        std::fs::write(&f, sample(4, 3, &[ramp(12, 255)], 8, "MONOCHROME2")).unwrap();
        let s = read(&f, 0).unwrap();
        assert_eq!((s.image.width(), s.image.height(), s.frames), (4, 3, 1));
        let g = s.image.to_luma8();
        assert!(g.get_pixel(0, 0)[0] < g.get_pixel(3, 2)[0], "dark to light");
        assert_eq!(s.facts[0], ("Size".into(), "4 × 3 px".into()));
        assert!(s.facts.contains(&("Modality".into(), "OT, HAND".into())), "{:?}", s.facts);
        assert!(s.facts.contains(&("Study".into(), "Test study".into())));
        assert!(s.facts.contains(&("Taken".into(), "2026-01-15".into())));
        assert!(!s.facts.iter().any(|(_, v)| v.contains("Doe") || v.contains("Jane")), "no patient name");
        assert!(!s.facts.iter().any(|(k, _)| k == "Compression"), "uncompressed");
    }

    #[test]
    fn sixteen_bit_and_monochrome1() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("ct.dcm");
        std::fs::write(&f, sample(8, 2, &[ramp(16, 4095)], 16, "MONOCHROME1")).unwrap();
        let s = read(&f, 0).unwrap();
        let g = s.image.to_luma8();
        assert_eq!(g.width(), 8);
        // MONOCHROME1: low values are white
        assert!(g.get_pixel(0, 0)[0] > g.get_pixel(7, 1)[0]);
    }

    #[test]
    fn frames_turn_as_pages() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("cine.dcm");
        let up = ramp(12, 255);
        let down: Vec<u16> = up.iter().rev().copied().collect();
        std::fs::write(&f, sample(4, 3, &[up, down], 8, "MONOCHROME2")).unwrap();
        let first = read(&f, 0).unwrap().image.to_luma8();
        let s = read(&f, 1).unwrap();
        assert_eq!(s.frames, 2);
        assert!(s.facts.contains(&("Frame".into(), "2 / 2".into())));
        let second = s.image.to_luma8();
        assert!(first.get_pixel(0, 0)[0] < second.get_pixel(0, 0)[0], "the other frame");
        assert!(read(&f, 9).unwrap().facts.contains(&("Frame".into(), "2 / 2".into())), "past the end: the last");
    }

    #[test]
    fn not_a_dicom_file_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("broken.dcm");
        std::fs::write(&f, b"nothing here").unwrap();
        assert!(read(&f, 0).is_err());
    }

    #[test]
    fn compressions_named() {
        assert_eq!(compression("1.2.840.10008.1.2.1\0"), None);
        assert_eq!(compression("1.2.840.10008.1.2.4.90"), Some("JPEG 2000 lossless"));
        assert_eq!(compression("1.2.840.10008.1.2.5"), Some("RLE"));
    }
}
