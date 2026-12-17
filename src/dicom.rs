//! DICOM previews (medical images), built in only with `--features dicom` (dicom-rs).
//! The first frame as a picture, windowed as the file says (else min-max), and what the
//! header says about the image: modality, study, series, … Nothing about the patient:
//! a preview is easily seen by others (a shared screen). Plan: agentic/plans/dicom.md.
use dicom_dictionary_std::tags;
use dicom_core::Tag;
use dicom_object::DefaultDicomObject;
use dicom_pixeldata::{ConvertOptions, PixelDecoder};
use std::path::Path;

/// Bigger files aren't read (the whole file is read into memory).
const SIZE_MAX: u64 = 512 * 1024 * 1024;

/// Whether `path` is a DICOM file: `DICM` after the 128-byte preamble (DICOM part 10),
/// whatever its name (series are often `IM0001`, without an extension).
pub fn is_dicom(path: &Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 132];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head)).is_ok() && &head[128..] == b"DICM"
}

/// The preview of a DICOM file: facts from its header, the first frame as a picture.
pub fn preview(path: &Path, p: &mut crate::preview::Preview) {
    if std::fs::metadata(path).is_ok_and(|m| m.len() > SIZE_MAX) {
        p.facts.push(("DICOM".into(), "too big to read for a preview".into()));
        return;
    }
    let obj = match dicom_object::open_file(path) {
        Ok(o) => o,
        Err(e) => match lenient(path) {
            Some(o) => o,
            None => {
                p.facts.push(("DICOM".into(), format!("can't read it: {e}")));
                return;
            }
        },
    };
    p.facts.extend(facts(&obj));
    match picture(&obj) {
        Ok(img) => {
            p.facts.push(("Size".into(), format!("{} × {} px", img.width(), img.height())));
            p.body = crate::preview::Body::Image(img);
        }
        Err(e) => p.facts.push(("Picture".into(), e)),
    }
}

/// A file whose meta group dicom-rs refuses (it checks the UIDs there strictly; some
/// tools write a UUID as the instance UID, which DCMTK reads anyway): the meta group
/// skipped, only its transfer syntax and SOP class taken, the data set read as usual
/// and given a meta group of its own.
fn lenient(path: &Path) -> Option<DefaultDicomObject> {
    use dicom_encoding::TransferSyntaxIndex;
    let bytes = std::fs::read(path).ok()?;
    let (mut at, mut ts, mut class) = (132, None, None);
    // group 2 is always explicit VR, little endian
    while bytes.get(at..at + 2)? == [2, 0] {
        let element = u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]);
        let long = matches!(bytes.get(at + 4..at + 6)?, b"OB" | b"OW" | b"OF" | b"SQ" | b"UT" | b"UN");
        let (len, head) = if long {
            (u32::from_le_bytes(bytes.get(at + 8..at + 12)?.try_into().ok()?) as usize, 12)
        } else {
            (u16::from_le_bytes(bytes.get(at + 6..at + 8)?.try_into().ok()?) as usize, 8)
        };
        let value = String::from_utf8_lossy(bytes.get(at + head..at + head + len)?).trim_end_matches(['\0', ' ']).to_string();
        match element {
            0x0002 => class = Some(value),
            0x0010 => ts = Some(value),
            _ => {}
        }
        at += head + len;
    }
    let ts = ts?;
    let syntax = dicom_transfer_syntax_registry::TransferSyntaxRegistry.get(&ts)?;
    let obj = dicom_object::InMemDicomObject::read_dataset_with_ts(&bytes[at..], syntax).ok()?;
    let meta = dicom_object::FileMetaTableBuilder::new().transfer_syntax(ts).media_storage_sop_class_uid(class.unwrap_or_default()).media_storage_sop_instance_uid("2.25.0");
    obj.with_meta(meta).ok()
}

/// The first frame, 8 bits a channel (enough for the terminal), windowed by the file's
/// own VOI LUT or window, else stretched from its lowest to its highest value.
fn picture(obj: &DefaultDicomObject) -> Result<image::DynamicImage, String> {
    let frame = obj.decode_pixel_data_frame(0).map_err(|e| e.to_string())?;
    frame.to_dynamic_image_with_options(0, &ConvertOptions::new().force_8bit()).map_err(|e| e.to_string())
}

/// What the header says about the image (not about the patient).
fn facts(obj: &DefaultDicomObject) -> Vec<(String, String)> {
    let text = |tag: Tag| obj.get(tag).and_then(|e| e.to_str().ok()).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut out = Vec::new();
    let mut add = |name: &str, value: Option<String>| {
        if let Some(v) = value {
            out.push((name.to_string(), v));
        }
    };
    add("Modality", text(tags::MODALITY));
    add("Study", text(tags::STUDY_DESCRIPTION));
    add("Series", text(tags::SERIES_DESCRIPTION));
    add("Body part", text(tags::BODY_PART_EXAMINED));
    add("Date", text(tags::STUDY_DATE).map(|d| date(&d)));
    let device = [text(tags::MANUFACTURER), text(tags::MANUFACTURER_MODEL_NAME)].into_iter().flatten().collect::<Vec<_>>().join(" ");
    add("Device", Some(device).filter(|d| !d.is_empty()));
    add("Slice", text(tags::SLICE_THICKNESS).map(|t| format!("{t} mm")));
    add("Pixel", text(tags::PIXEL_SPACING).map(|s| format!("{} mm", s.replace('\\', " × "))));
    let frames = text(tags::NUMBER_OF_FRAMES).and_then(|n| n.parse::<u32>().ok()).unwrap_or(1);
    if frames > 1 {
        add("Frames", Some(format!("{frames} (the first shown)")));
    }
    out
}

/// `20240528` → `2024-05-28` (DICOM dates have no separators).
fn date(d: &str) -> String {
    if d.len() == 8 && d.bytes().all(|b| b.is_ascii_digit()) { format!("{}-{}-{}", &d[..4], &d[4..6], &d[6..]) } else { d.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dicom_core::{DataElement, PrimitiveValue, VR};
    use dicom_object::{FileMetaTableBuilder, InMemDicomObject};

    /// A small CT image, 16 bits, values 0…1000 left to right, written as DICOM part 10.
    fn write_ct(path: &Path, frames: u32) {
        write_ct_as(path, frames, "1.2.3.4");
    }

    fn write_ct_as(path: &Path, frames: u32, instance_uid: &str) {
        let (w, h) = (8u16, 4u16);
        let mut obj = InMemDicomObject::new_empty();
        let mut put = |tag, vr, v: PrimitiveValue| obj.put(DataElement::new(tag, vr, v));
        put(tags::SOP_CLASS_UID, VR::UI, "1.2.840.10008.5.1.4.1.1.2".into());
        put(tags::SOP_INSTANCE_UID, VR::UI, instance_uid.into());
        put(tags::MODALITY, VR::CS, "CT".into());
        put(tags::STUDY_DATE, VR::DA, "20240528".into());
        put(tags::SERIES_DESCRIPTION, VR::LO, "phantom".into());
        put(tags::PATIENT_NAME, VR::PN, "Doe^John".into());
        put(tags::SAMPLES_PER_PIXEL, VR::US, PrimitiveValue::from(1u16));
        put(tags::PHOTOMETRIC_INTERPRETATION, VR::CS, "MONOCHROME2".into());
        put(tags::ROWS, VR::US, PrimitiveValue::from(h));
        put(tags::COLUMNS, VR::US, PrimitiveValue::from(w));
        put(tags::BITS_ALLOCATED, VR::US, PrimitiveValue::from(16u16));
        put(tags::BITS_STORED, VR::US, PrimitiveValue::from(16u16));
        put(tags::HIGH_BIT, VR::US, PrimitiveValue::from(15u16));
        put(tags::PIXEL_REPRESENTATION, VR::US, PrimitiveValue::from(0u16));
        if frames > 1 {
            put(tags::NUMBER_OF_FRAMES, VR::IS, frames.to_string().into());
        }
        let pixels: Vec<u16> = (0..frames).flat_map(|_| (0..h).flat_map(|_| (0..w).map(|x| x * 1000 / (w - 1)))).collect();
        put(tags::PIXEL_DATA, VR::OW, PrimitiveValue::U16(pixels.into()));
        let meta = FileMetaTableBuilder::new().transfer_syntax("1.2.840.10008.1.2.1").media_storage_sop_class_uid("1.2.840.10008.5.1.4.1.1.2").media_storage_sop_instance_uid(instance_uid);
        obj.with_meta(meta).unwrap().write_to_file(path).unwrap();
    }

    fn preview_of(path: &Path) -> crate::preview::Preview {
        let mut p = crate::preview::Preview { path: path.to_path_buf(), png: None, modified: None, facts: Vec::new(), body: crate::preview::Body::None, stats: None, page: 0, pages: None, line_map: None };
        preview(path, &mut p);
        p
    }

    #[test]
    fn a_ct_image_and_its_facts() {
        let d = tempfile::tempdir().unwrap();
        // series files often have no extension: known by their content
        let f = d.path().join("IM0001");
        write_ct(&f, 1);
        assert!(is_dicom(&f));
        let p = preview_of(&f);
        let crate::preview::Body::Image(img) = &p.body else { panic!("a picture: {:?}", p.facts) };
        assert_eq!((img.width(), img.height()), (8, 4));
        // stretched from the lowest to the highest value: black on the left, white on the right
        let g = img.to_luma8();
        assert!(g.get_pixel(0, 0)[0] < 10 && g.get_pixel(7, 0)[0] > 245, "{:?}", g.as_raw());
        let fact = |k: &str| p.facts.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(fact("Modality"), Some("CT"));
        assert_eq!(fact("Date"), Some("2024-05-28"));
        assert_eq!(fact("Series"), Some("phantom"));
        assert!(!p.facts.iter().any(|(_, v)| v.contains("Doe")), "nothing about the patient");
    }

    #[test]
    fn a_uuid_for_a_uid_is_read_anyway() {
        // as some tools write it: dicom-rs refuses the meta group, DCMTK reads it
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("slice.dcm");
        // a valid UID of the same length, then swapped for a UUID in the meta group only
        let uid = "1.2.3.4.5.6.7.8.9.10.11.12.13.14.15";
        let uuid = "12345678-90ab-cdef-1234-567890abcde";
        assert_eq!(uid.len(), uuid.len());
        write_ct_as(&f, 1, uid);
        let mut bytes = std::fs::read(&f).unwrap();
        let at = bytes.windows(uid.len()).position(|w| w == uid.as_bytes()).unwrap();
        assert!(at < 300, "in the meta group");
        bytes[at..at + uid.len()].copy_from_slice(uuid.as_bytes());
        std::fs::write(&f, bytes).unwrap();
        assert!(dicom_object::open_file(&f).is_err(), "dicom-rs alone refuses it");
        let p = preview_of(&f);
        assert!(matches!(p.body, crate::preview::Body::Image(_)), "{:?}", p.facts);
        assert!(p.facts.iter().any(|(k, v)| k == "Modality" && v == "CT"));
    }

    #[test]
    fn several_frames_and_what_isnt_dicom() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("cine.dcm");
        write_ct(&f, 3);
        let p = preview_of(&f);
        assert!(matches!(p.body, crate::preview::Body::Image(_)));
        assert!(p.facts.iter().any(|(k, v)| k == "Frames" && v.starts_with("3 ")));
        // a .dcm that isn't one: not taken for DICOM; a broken one: said so
        let text = d.path().join("notes.dcm");
        std::fs::write(&text, "hello").unwrap();
        assert!(!is_dicom(&text));
        let mut broken = vec![0u8; 128];
        broken.extend(b"DICMxxxx");
        let b = d.path().join("broken.dcm");
        std::fs::write(&b, broken).unwrap();
        assert!(is_dicom(&b));
        assert!(preview_of(&b).facts.iter().any(|(k, _)| k == "DICOM"));
    }
}
