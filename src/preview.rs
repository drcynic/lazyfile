//! The preview panel's content, made in a background thread.
//!
//! Text gets syntax highlighting; images are decoded (and EXIF read); PDFs and videos
//! become an image through `pdftoppm` and `ffmpeg` when those are installed; folders get
//! counts. Only the latest request is worked on; results are cached by path and mtime.
use crate::listing::human_size;
use crate::theme::{self, Kind};
use image::DynamicImage;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub enum Body {
    Text(Vec<Line<'static>>),
    Image(DynamicImage),
    /// Nothing to show beyond the facts.
    None,
}

pub struct Preview {
    pub path: PathBuf,
    /// The image as PNG, for terminals where lazyfile places images itself.
    pub png: Option<Vec<u8>>,
    pub modified: Option<SystemTime>,
    /// Key/value facts: dimensions, EXIF, duration, item counts, …
    pub facts: Vec<(String, String)>,
    pub body: Body,
}

#[derive(Clone)]
pub struct Request {
    pub path: PathBuf,
    pub modified: Option<SystemTime>,
    pub is_dir: bool,
    pub kind: Kind,
    pub max_bytes: u64,
    /// Images are scaled to fit this many pixels (the preview area).
    pub max_px: (u32, u32),
    /// Also encode images as PNG.
    pub png: bool,
}

/// The entry to show now, and neighbors to prepare in the cache.
pub struct Job {
    pub main: Request,
    pub prefetch: Vec<Request>,
}

pub fn spawn(out: impl Fn(Arc<Preview>) + Send + 'static) -> Sender<Job> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    std::thread::Builder::new()
        .name("preview".into())
        .spawn(move || worker(rx, out))
        .expect("spawn preview worker");
    tx
}

struct Cache {
    map: HashMap<PathBuf, (Arc<Preview>, (u32, u32))>,
    order: Vec<PathBuf>,
}

impl Cache {
    fn get(&self, r: &Request) -> Option<Arc<Preview>> {
        self.map.get(&r.path).filter(|(p, px)| p.modified == r.modified && *px == r.max_px && (p.png.is_some() || !r.png || !matches!(p.body, Body::Image(_)))).map(|(p, _)| p.clone())
    }
    fn put(&mut self, r: &Request, p: Arc<Preview>) {
        self.map.insert(r.path.clone(), (p, r.max_px));
        self.order.retain(|x| x != &r.path);
        self.order.push(r.path.clone());
        if self.order.len() > 40 {
            let old = self.order.remove(0);
            self.map.remove(&old);
        }
    }
}

fn worker(rx: Receiver<Job>, out: impl Fn(Arc<Preview>)) {
    let mut cache = Cache { map: HashMap::new(), order: Vec::new() };
    let mut next: Option<Job> = None;
    loop {
        let mut job = match next.take() {
            Some(j) => j,
            None => match rx.recv() {
                Ok(j) => j,
                Err(_) => return,
            },
        };
        // only the newest job matters
        while let Ok(j) = rx.try_recv() {
            job = j;
        }
        let p = match cache.get(&job.main) {
            Some(p) => p,
            None => {
                let p = Arc::new(make(&job.main));
                cache.put(&job.main, p.clone());
                p
            }
        };
        out(p);
        // prepare the neighbors, unless the user has moved on
        for r in &job.prefetch {
            if let Ok(j) = rx.try_recv() {
                next = Some(j);
                break;
            }
            if cache.get(r).is_none() {
                let p = Arc::new(make(r));
                cache.put(r, p);
            }
        }
    }
}

fn make(req: &Request) -> Preview {
    let mut p = Preview { path: req.path.clone(), png: None, modified: req.modified, facts: Vec::new(), body: Body::None };
    if req.is_dir {
        folder(&req.path, &mut p);
        return p;
    }
    match req.kind {
        Kind::Image => image_file(&req.path, &mut p),
        Kind::Video => video(&req.path, &mut p),
        Kind::Audio => media_facts(&req.path, &mut p),
        Kind::Pdf => pdf(&req.path, &mut p),
        _ => text(&req.path, req.max_bytes, &mut p),
    }
    // fit the preview area: less to encode for the terminal
    if let Body::Image(img) = &p.body {
        let (w, h) = req.max_px;
        if w > 16 && h > 16 && (img.width() > w || img.height() > h) {
            p.body = Body::Image(img.resize(w, h, image::imageops::FilterType::Triangle));
        }
    }
    if req.png
        && let Body::Image(img) = &p.body
    {
        let mut buf = std::io::Cursor::new(Vec::new());
        if img.write_to(&mut buf, image::ImageFormat::Png).is_ok() {
            p.png = Some(buf.into_inner());
        }
    }
    p
}

// ----- folders -----

fn folder(path: &Path, p: &mut Preview) {
    let Ok(rd) = std::fs::read_dir(path) else {
        p.facts.push(("Error".into(), "can't read this folder".into()));
        return;
    };
    let (mut files, mut dirs, mut hidden, mut bytes) = (0usize, 0usize, 0usize, 0u64);
    let mut kinds: HashMap<&'static str, usize> = HashMap::new();
    let mut newest: Option<(SystemTime, String)> = None;
    let mut names: Vec<(bool, String)> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = e.metadata() else { continue };
        if name.starts_with('.') {
            hidden += 1;
        }
        if m.is_dir() {
            dirs += 1;
        } else {
            files += 1;
            bytes += m.len();
            *kinds.entry(kind_name(theme::kind_of(&name, false))).or_default() += 1;
        }
        if let Ok(t) = m.modified()
            && newest.as_ref().is_none_or(|(n, _)| t > *n)
        {
            newest = Some((t, name.clone()));
        }
        names.push((m.is_dir(), name));
    }
    p.facts.push(("Folders".into(), dirs.to_string()));
    p.facts.push(("Files".into(), if files > 0 { format!("{files} · {}", human_size(bytes)) } else { "0".into() }));
    if hidden > 0 {
        p.facts.push(("Hidden".into(), hidden.to_string()));
    }
    let mut ks: Vec<(&str, usize)> = kinds.into_iter().collect();
    ks.sort_by_key(|k| std::cmp::Reverse(k.1));
    if !ks.is_empty() {
        p.facts.push(("Kinds".into(), ks.iter().take(4).map(|(k, n)| format!("{n} {k}")).collect::<Vec<_>>().join(", ")));
    }
    if let Some((t, n)) = newest {
        p.facts.push(("Newest".into(), format!("{n} · {}", crate::dates::short(t, SystemTime::now()))));
    }
    names.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| crate::listing::natural_cmp(&a.1, &b.1)));
    let lines = names
        .into_iter()
        .take(200)
        .map(|(d, n)| {
            let k = theme::kind_of(&n, d);
            Line::from(vec![
                Span::styled(format!("{} ", theme::file_icon(&n, k)), Style::default().fg(theme::kind_color(k))),
                Span::styled(if d { format!("{n}/") } else { n }, Style::default().fg(if d { theme::BLUE } else { theme::SUBTEXT })),
            ])
        })
        .collect();
    p.body = Body::Text(lines);
}

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Dir => "folders",
        Kind::Image => "images",
        Kind::Video => "videos",
        Kind::Audio => "audio",
        Kind::Pdf => "PDFs",
        Kind::Archive => "archives",
        Kind::Code => "code",
        Kind::Text => "text",
        Kind::Doc => "documents",
        Kind::Exec => "programs",
        Kind::Other => "other",
    }
}

// ----- text -----

fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static S: OnceLock<syntect::parsing::SyntaxSet> = OnceLock::new();
    S.get_or_init(syntect::parsing::SyntaxSet::load_defaults_newlines)
}

fn theme_set() -> &'static syntect::highlighting::Theme {
    static T: OnceLock<syntect::highlighting::Theme> = OnceLock::new();
    T.get_or_init(|| {
        let ts = syntect::highlighting::ThemeSet::load_defaults();
        ts.themes.get("base16-eighties.dark").or_else(|| ts.themes.values().next()).cloned().expect("a syntect theme")
    })
}

fn text(path: &Path, max: u64, p: &mut Preview) {
    let Ok(f) = std::fs::File::open(path) else {
        p.facts.push(("Error".into(), "can't open".into()));
        return;
    };
    let mut buf = Vec::new();
    use std::io::Read;
    let _ = f.take(max).read_to_end(&mut buf);
    let sample = &buf[..buf.len().min(8192)];
    if sample.contains(&0) || std::str::from_utf8(sample).is_err() && String::from_utf8_lossy(sample).chars().filter(|&c| c == '\u{FFFD}').count() > 8 {
        p.facts.push(("Content".into(), "binary".into()));
        p.body = Body::Text(hexdump(&buf[..buf.len().min(512)]));
        return;
    }
    let s = String::from_utf8_lossy(&buf).into_owned();
    let line_count = s.lines().count();
    p.facts.push(("Lines".into(), if buf.len() as u64 >= max { format!("{line_count}+") } else { line_count.to_string() }));
    p.body = Body::Text(highlight(path, &s, 400));
}

fn highlight(path: &Path, s: &str, max_lines: usize) -> Vec<Line<'static>> {
    use syntect::easy::HighlightLines;
    let ss = syntax_set();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let syntax = ss.find_syntax_by_extension(&ext).or_else(|| ss.find_syntax_by_extension(&name)).or_else(|| s.lines().next().and_then(|l| ss.find_syntax_by_first_line(l)));
    let Some(syntax) = syntax else {
        return s.lines().take(max_lines).map(|l| Line::styled(l.replace('\t', "    "), Style::default().fg(theme::SUBTEXT))).collect();
    };
    let mut h = HighlightLines::new(syntax, theme_set());
    let mut out = Vec::new();
    for line in syntect::util::LinesWithEndings::from(s).take(max_lines) {
        let Ok(regions) = h.highlight_line(line, ss) else { break };
        let spans: Vec<Span<'static>> = regions
            .into_iter()
            .map(|(st, t)| {
                let c = st.foreground;
                let mut style = Style::default().fg(Color::Rgb(c.r, c.g, c.b));
                if st.font_style.contains(syntect::highlighting::FontStyle::BOLD) {
                    style = style.add_modifier(Modifier::BOLD);
                }
                Span::styled(t.trim_end_matches(['\n', '\r']).replace('\t', "    "), style)
            })
            .collect();
        out.push(Line::from(spans));
    }
    out
}

fn hexdump(b: &[u8]) -> Vec<Line<'static>> {
    b.chunks(8)
        .enumerate()
        .map(|(i, c)| {
            let hex: String = c.iter().map(|x| format!("{x:02x} ")).collect();
            let txt: String = c.iter().map(|&x| if (32..127).contains(&x) { x as char } else { '·' }).collect();
            Line::from(vec![
                Span::styled(format!("{:04x}  ", i * 8), Style::default().fg(theme::SURFACE1)),
                Span::styled(format!("{hex:<24} "), Style::default().fg(theme::OVERLAY0)),
                Span::styled(txt, Style::default().fg(theme::SUBTEXT)),
            ])
        })
        .collect()
}

// ----- images -----

/// Images are scaled down to this many pixels on the long side before display.
const MAX_PX: u32 = 1600;

fn image_file(path: &Path, p: &mut Preview) {
    exif_facts(path, p);
    match image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string()).and_then(|r| r.decode().map_err(|e| e.to_string())) {
        Ok(img) => {
            p.facts.insert(0, ("Size".into(), format!("{} × {} px", img.width(), img.height())));
            p.body = Body::Image(shrink(img));
        }
        Err(e) => p.facts.push(("Image".into(), format!("can't decode: {e}"))),
    }
}

fn shrink(img: DynamicImage) -> DynamicImage {
    if img.width().max(img.height()) > MAX_PX { img.thumbnail(MAX_PX, MAX_PX) } else { img }
}

fn exif_facts(path: &Path, p: &mut Preview) {
    let Ok(f) = std::fs::File::open(path) else { return };
    let mut r = std::io::BufReader::new(f);
    let Ok(ex) = exif::Reader::new().read_from_container(&mut r) else { return };
    use exif::{In, Tag};
    let get = |t: Tag| ex.get_field(t, In::PRIMARY).map(|f| f.display_value().with_unit(&ex).to_string().trim_matches('"').to_string());
    let camera = [get(Tag::Make), get(Tag::Model)].into_iter().flatten().collect::<Vec<_>>().join(" ");
    if !camera.is_empty() {
        p.facts.push(("Camera".into(), camera));
    }
    if let Some(l) = get(Tag::LensModel) {
        p.facts.push(("Lens".into(), l));
    }
    if let Some(d) = get(Tag::DateTimeOriginal) {
        p.facts.push(("Taken".into(), d));
    }
    let exposure = [get(Tag::FNumber), get(Tag::ExposureTime), get(Tag::PhotographicSensitivity).map(|i| format!("ISO {i}")), get(Tag::FocalLength)]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    if !exposure.is_empty() {
        p.facts.push(("Exposure".into(), exposure));
    }
    if let (Some(la), Some(lo)) = (get(Tag::GPSLatitude), get(Tag::GPSLongitude)) {
        p.facts.push(("GPS".into(), format!("{la}, {lo}")));
    }
}

// ----- external tools -----

fn have(tool: &str) -> bool {
    static FOUND: OnceLock<std::sync::Mutex<HashMap<String, bool>>> = OnceLock::new();
    let m = FOUND.get_or_init(Default::default);
    let mut m = m.lock().unwrap();
    *m.entry(tool.to_string()).or_insert_with(|| Command::new(tool).arg("-version").output().is_ok() || Command::new(tool).arg("-v").output().is_ok())
}

fn tmp_png(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("lazyfile-{}-{tag}.png", std::process::id()))
}

fn load_png(path: &Path) -> Option<DynamicImage> {
    let img = image::open(path).ok();
    let _ = std::fs::remove_file(path);
    img.map(shrink)
}

fn pdf(path: &Path, p: &mut Preview) {
    if have("pdfinfo")
        && let Ok(o) = Command::new("pdfinfo").arg(path).output()
    {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((k, v)) = line.split_once(':') {
                let k = k.trim();
                if ["Pages", "Title", "Author", "Page size"].contains(&k) && !v.trim().is_empty() {
                    p.facts.push((k.to_string(), v.trim().to_string()));
                }
            }
        }
    }
    if !have("pdftoppm") {
        p.facts.push(("Preview".into(), "install poppler (pdftoppm) for a picture".into()));
        return;
    }
    let out = tmp_png("pdf");
    let stem = out.with_extension("");
    let ok = Command::new("pdftoppm").args(["-png", "-f", "1", "-l", "1", "-singlefile", "-scale-to", "1200"]).arg(path).arg(&stem).output().is_ok_and(|o| o.status.success());
    if ok && let Some(img) = load_png(&out) {
        p.body = Body::Image(img);
    }
}

fn media_facts(path: &Path, p: &mut Preview) {
    if !have("ffprobe") {
        return;
    }
    let Ok(o) = Command::new("ffprobe").args(["-v", "error", "-show_entries", "format=duration,bit_rate:stream=codec_type,codec_name,width,height,r_frame_rate", "-of", "json"]).arg(path).output() else {
        return;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) else { return };
    if let Some(d) = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok()) {
        let s = d as u64;
        p.facts.push(("Duration".into(), if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }));
    }
    for st in v["streams"].as_array().into_iter().flatten() {
        let codec = st["codec_name"].as_str().unwrap_or("?");
        match st["codec_type"].as_str() {
            Some("video") => {
                let fps = st["r_frame_rate"].as_str().and_then(|r| r.split_once('/')).and_then(|(a, b)| Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?)).filter(|f| f.is_finite());
                let fps = fps.map(|f| format!(" · {f:.3} fps").replace(".000", "")).unwrap_or_default();
                p.facts.push(("Video".into(), format!("{codec} {}×{}{fps}", st["width"], st["height"])));
            }
            Some("audio") => p.facts.push(("Audio".into(), codec.to_string())),
            _ => {}
        }
    }
}

fn video(path: &Path, p: &mut Preview) {
    media_facts(path, p);
    if !have("ffmpeg") {
        p.facts.push(("Preview".into(), "install ffmpeg for a picture".into()));
        return;
    }
    let out = tmp_png("video");
    // a frame a little in (the first is often black); fall back to the first
    for at in ["3", "0"] {
        let ok = Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-ss", at, "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-vf", "scale='min(1200,iw)':-2"])
            .arg(&out)
            .output()
            .is_ok_and(|o| o.status.success());
        if ok && let Some(img) = load_png(&out) {
            p.body = Body::Image(img);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(path: &Path, is_dir: bool) -> Request {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Request { path: path.to_path_buf(), modified: None, is_dir, kind: theme::kind_of(&name, is_dir), max_bytes: 4096, max_px: (0, 0), png: true }
    }

    #[test]
    fn text_is_highlighted() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("main.rs");
        std::fs::write(&f, "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        let p = make(&req(&f, false));
        let Body::Text(lines) = p.body else { panic!() };
        assert_eq!(lines.len(), 3);
        assert!(lines[0].spans.len() > 1, "highlighted into several spans");
    }

    #[test]
    fn binary_detected() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("blob.dat");
        std::fs::write(&f, [0u8, 1, 2, 3, 255, 0]).unwrap();
        let p = make(&req(&f, false));
        assert!(p.facts.iter().any(|(_, v)| v == "binary"));
    }

    #[test]
    fn folder_counts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("a.png"), "x").unwrap();
        std::fs::write(d.path().join("b.txt"), "xy").unwrap();
        let p = make(&req(d.path(), true));
        let get = |k: &str| p.facts.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone()).unwrap();
        assert_eq!(get("Folders"), "1");
        assert!(get("Files").starts_with("2 "));
    }

    #[test]
    fn image_decoded() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("pic.png");
        image::RgbImage::new(4, 3).save(&f).unwrap();
        let p = make(&req(&f, false));
        assert!(matches!(p.body, Body::Image(_)));
        assert!(p.png.as_ref().is_some_and(|b| b.starts_with(b"\x89PNG")));
        assert!(p.facts.iter().any(|(_, v)| v == "4 × 3 px"));
    }
}
