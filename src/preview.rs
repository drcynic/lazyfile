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
    /// An archive's contents: extensions (name, count, most first) and file sizes by
    /// factor of ten, drawn like a folder's.
    pub stats: Option<ArchiveStats>,
    /// A PDF: the page shown (0-based) and how many there are. A video: the position
    /// shown, of `VIDEO_STEPS`.
    pub page: u32,
    /// A binary file: its first bytes, for a dump as wide as the pane allows (the body
    /// is the same at 8 a row).
    pub hex: Option<Vec<u8>>,
    pub pages: Option<u32>,
    /// Rendered text (Markdown): for each shown line, the source line it starts at.
    pub line_map: Option<Vec<usize>>,
}

impl Preview {
    /// The shown line where source line `src` (0-based) is.
    pub fn shown_line(&self, src: usize) -> usize {
        match &self.line_map {
            Some(m) => m.iter().rposition(|&s| s <= src).unwrap_or(0),
            None => src,
        }
    }

    /// The source line shown line `shown` starts at.
    pub fn source_line(&self, shown: usize) -> usize {
        match &self.line_map {
            Some(m) => m.get(shown).or(m.last()).copied().unwrap_or(0),
            None => shown,
        }
    }
}

/// Extensions (name, count, bytes; most first) and file counts by size bucket.
pub type ArchiveStats = (Vec<(String, usize, u64)>, [usize; crate::search::SIZE_BUCKETS]);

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
    /// Small images are enlarged to fill `max_px`, at most this many times
    /// (`preview_enlarge`: 1 never, 0 without a limit).
    pub enlarge: u32,
    /// The page of a PDF (0-based).
    pub page: u32,
    /// Outside programs from the config, tried before the built-in previews.
    pub previewers: std::sync::Arc<Vec<crate::previewers::Previewer>>,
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

type CacheKey = (PathBuf, u32);

struct Cache {
    /// (path, page) → (preview, pixel size it was made for).
    map: HashMap<CacheKey, (Arc<Preview>, (u32, u32))>,
    order: Vec<CacheKey>,
}

impl Cache {
    fn get(&self, r: &Request) -> Option<Arc<Preview>> {
        self.map.get(&(r.path.clone(), r.page)).filter(|(p, px)| p.modified == r.modified && *px == r.max_px && (p.png.is_some() || !r.png || !matches!(p.body, Body::Image(_)))).map(|(p, _)| p.clone())
    }
    fn put(&mut self, r: &Request, p: Arc<Preview>) {
        self.map.insert((r.path.clone(), r.page), (p, r.max_px));
        let key = (r.path.clone(), r.page);
        self.order.retain(|x| *x != key);
        self.order.push(key);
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
                let p = Arc::new(make_safe(&job.main));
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
                let p = Arc::new(make_safe(r));
                cache.put(r, p);
            }
        }
    }
}

/// [`make`], but a bug that panics on one file says so in that file's facts, instead of
/// taking the worker down with it (and every preview after it).
fn make_safe(req: &Request) -> Preview {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| make(req))).unwrap_or_else(|e| {
        let why = e.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| e.downcast_ref::<String>().cloned()).unwrap_or_default();
        let facts = vec![("Preview".into(), format!("failed, a bug in lazyfile: {why}"))];
        Preview { path: req.path.clone(), png: None, modified: req.modified, facts, body: Body::None, stats: None, page: req.page, pages: None, line_map: None, hex: None }
    })
}

/// Files inside an archive are unpacked for a look up to this size.
const ARCHIVE_PEEK_MAX: u64 = 512 * 1024 * 1024;

fn make(req: &Request) -> Preview {
    let mut p = Preview { path: req.path.clone(), png: None, modified: req.modified, facts: Vec::new(), body: Body::None, stats: None, page: req.page, pages: None, line_map: None, hex: None };
    // a file inside an archive: unpacked to a temporary file, previewed as any file
    if !req.is_dir
        && !req.path.exists()
        && let Some((archive, inner)) = crate::archive::split(&req.path)
    {
        // a file in a snapshot: its checksum is all there is of it
        if crate::archive::detect(&archive) == Some(crate::archive::Format::Snapshot) {
            let hash = crate::archive::index(&archive).ok().and_then(|l| l.hash(&inner));
            p.facts.push(("Checksum".into(), hash.map_or_else(|| "none (it couldn't be read)".into(), |h| format!("{h:016x} (xxh3)"))));
            p.facts.push(("Snapshot".into(), "names, sizes, dates and checksums, not the files".into()));
            return p;
        }
        return match crate::archive::extract_temp(&archive, &inner, ARCHIVE_PEEK_MAX) {
            Ok(tmp) => {
                let mut q = make(&Request { path: tmp, ..req.clone() });
                q.path = req.path.clone();
                q
            }
            Err(e) => {
                p.facts.push(("Inside".into(), e));
                p
            }
        };
    }
    if req.is_dir {
        folder(&req.path, &mut p);
        return p;
    }
    // previewers from the config first; one failing leaves the file to the built-in ones
    if !req.previewers.is_empty() {
        use std::io::Read;
        let mut head = Vec::new();
        if let Ok(f) = std::fs::File::open(&req.path) {
            let _ = f.take(4096).read_to_end(&mut head);
        }
        for pv in req.previewers.iter().filter(|pv| pv.matches(&req.path, &head)) {
            match crate::previewers::run(pv, &req.path, req.max_px, req.page) {
                Ok(shown) => {
                    match shown {
                        crate::previewers::Shown::Image(img) => {
                            p.facts.push(("Size".into(), format!("{} × {} px", img.width(), img.height())));
                            p.body = Body::Image(img);
                        }
                        crate::previewers::Shown::Text(lines) => p.body = Body::Text(lines.into_iter().map(Line::raw).collect()),
                    }
                    p.facts.push(("Preview".into(), format!("via {}", pv.label())));
                    return finish(req, p);
                }
                Err(e) => p.facts.push(("Previewer".into(), format!("{}: {e}", pv.label()))),
            }
        }
    }
    // DICOM (by content or name): a frame, built in
    if crate::dicom::is_dicom(&req.path) {
        dicom(&req.path, req.page, &mut p);
        return finish(req, p);
    }
    // documents (HTML, Word, OpenDocument, PowerPoint, Excel, EPUB, RTF): read as
    // Markdown, shown as Markdown is
    if let Some(doc) = crate::docs::read(&req.path, req.max_bytes) {
        p.facts.extend(doc.facts);
        let (lines, _) = crate::markdown::render(&doc.markdown, 5000);
        p.body = Body::Text(lines);
        return p;
    }
    // archives by content (.nupkg, .docx, … are zips too)
    if !matches!(req.kind, Kind::Image | Kind::Video | Kind::Audio | Kind::Pdf)
        && let Some(format) = crate::archive::detect(&req.path)
    {
        archive(&req.path, format, &mut p);
        return p;
    }
    match req.kind {
        Kind::Image => image_file(&req.path, &mut p),
        Kind::Video => video(&req.path, req.page, &mut p),
        Kind::Audio => {
            media_facts(&req.path, &mut p);
        }
        Kind::Pdf => pdf(&req.path, req.page, &mut p),
        _ => text(&req.path, req.max_bytes, &mut p),
    }
    finish(req, p)
}

/// The last touches: a picture fitted to the preview area (a big one smaller, less to
/// encode for the terminal; a small one bigger, up to `preview_enlarge` times), and
/// encoded as PNG where the terminal takes it so.
fn finish(req: &Request, mut p: Preview) -> Preview {
    if let Body::Image(img) = &p.body {
        let (w, h) = req.max_px;
        if w > 16 && h > 16 && (img.width() > w || img.height() > h) {
            p.body = Body::Image(img.resize(w, h, image::imageops::FilterType::Triangle));
        } else if w > 16 && h > 16 && req.enlarge != 1 {
            // a small picture (a 512 px CT slice on a big screen) fills the room, smoothly;
            // by default not beyond a few times its size: an icon doesn't become a blur
            let most = if req.enlarge == 0 { f64::INFINITY } else { f64::from(req.enlarge) };
            let f = (f64::from(w) / f64::from(img.width().max(1))).min(f64::from(h) / f64::from(img.height().max(1))).min(most);
            if f > 1.1 {
                let (nw, nh) = ((f64::from(img.width()) * f) as u32, (f64::from(img.height()) * f) as u32);
                p.body = Body::Image(img.resize(nw, nh, image::imageops::FilterType::CatmullRom));
            }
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

/// An item's name in a folder's or archive's list: folders blue with a `/`, files with
/// their extension dimmer, as in the list.
fn item_name(n: String, dir: bool) -> Vec<Span<'static>> {
    if dir {
        return vec![Span::styled(format!("{n}/"), Style::default().fg(theme::BLUE))];
    }
    match n.rfind('.').filter(|&i| i > 0 && i + 1 < n.len()) {
        Some(i) => {
            let ext = n[i..].to_string();
            let mut base = n;
            base.truncate(i);
            vec![Span::styled(base, Style::default().fg(theme::SUBTEXT)), Span::styled(ext, Style::default().fg(theme::blend(theme::SUBTEXT, theme::BASE, 0.65)))]
        }
        None => vec![Span::styled(n, Style::default().fg(theme::SUBTEXT))],
    }
}

fn folder(path: &Path, p: &mut Preview) {
    // (also a folder inside an archive)
    let Ok(entries) = crate::listing::read_dir(path) else {
        p.facts.push(("Error".into(), "can't read this folder".into()));
        return;
    };
    let mut names: Vec<(bool, String)> = entries.into_iter().map(|e| (e.is_dir, e.name)).collect();
    names.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| crate::listing::natural_cmp(&a.1, &b.1)));
    let lines = names
        .into_iter()
        .take(200)
        .map(|(d, n)| {
            let k = theme::kind_of(&n, d);
            let mut v = vec![Span::styled(format!("{} ", theme::file_icon(&n, k)), Style::default().fg(theme::file_color(&n, k)))];
            v.extend(item_name(n, d));
            Line::from(v)
        })
        .collect();
    p.body = Body::Text(lines);
}

// ----- archives -----

/// Entries listed at most (a tar.gz must be unpacked to be listed).
const ARCHIVE_MAX_ENTRIES: usize = 200_000;

/// A tar must be read through to be listed (a tar.gz unpacked): bigger ones aren't.
const TAR_MAX_BYTES: u64 = 512 * 1024 * 1024;

fn archive(path: &Path, format: crate::archive::Format, p: &mut Preview) {
    let packed = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if format != crate::archive::Format::Zip && packed > TAR_MAX_BYTES {
        p.facts.push(("Archive".into(), format.label().into()));
        p.facts.push(("Contents".into(), "too big to list here".into()));
        return;
    }
    let listing = match crate::archive::list(path, format, ARCHIVE_MAX_ENTRIES) {
        Ok(l) => l,
        Err(e) => {
            p.facts.push(("Archive".into(), format.label().into()));
            p.facts.push(("Error".into(), e));
            return;
        }
    };
    let files: Vec<&crate::archive::Entry> = listing.entries.iter().filter(|e| !e.is_dir).collect();
    let unpacked: u64 = files.iter().map(|e| e.size).sum();
    let more = if listing.truncated { "+" } else { "" };
    p.facts.push(("Archive".into(), format.label().into()));
    p.facts.push(("Contents".into(), format!("{}{more} files · {}{more} unpacked", files.len(), human_size(unpacked))));
    if unpacked > 0 && packed > 0 {
        p.facts.push(("Packed".into(), format!("{}% of the unpacked size", (packed * 100 / unpacked).max(1))));
    }
    if listing.encrypted > 0 {
        p.facts.push(("Encrypted".into(), format!("{} entries (need a password)", listing.encrypted)));
    }
    // what it's made of, like a folder
    let mut exts: HashMap<String, (usize, u64)> = HashMap::new();
    let mut sizes = [0usize; crate::search::SIZE_BUCKETS];
    for e in &files {
        let name = e.path.rsplit('/').next().unwrap_or(&e.path);
        let slot = exts.entry(crate::search::extension(name).into_owned()).or_default();
        slot.0 += 1;
        slot.1 += e.size;
        sizes[crate::search::size_bucket(e.size)] += 1;
    }
    let mut exts: Vec<(String, usize, u64)> = exts.into_iter().map(|(k, (n, b))| (k, n, b)).collect();
    exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    if !files.is_empty() {
        p.stats = Some((exts, sizes));
    }
    // the first level, folders first, with what's below them
    let lines = crate::archive::top_level(&listing.entries)
        .into_iter()
        .take(200)
        .map(|(n, d, count, bytes)| {
            let k = theme::kind_of(&n, d);
            let info = if d { format!("  {count} · {}", human_size(bytes)) } else { format!("  {}", human_size(bytes)) };
            let mut v = vec![Span::styled(format!("{} ", theme::file_icon(&n, k)), Style::default().fg(theme::file_color(&n, k)))];
            v.extend(item_name(n, d));
            v.push(Span::styled(info, Style::default().fg(theme::OVERLAY0)));
            Line::from(v)
        })
        .collect();
    p.body = Body::Text(lines);
}

// ----- text -----

pub fn syntax_set() -> &'static syntect::parsing::SyntaxSet {
    static S: OnceLock<syntect::parsing::SyntaxSet> = OnceLock::new();
    // syntect's own syntaxes and those in src/syntaxes, put together by build.rs
    S.get_or_init(|| syntect::dumps::from_uncompressed_data(include_bytes!(concat!(env!("OUT_DIR"), "/syntaxes.packdump"))).expect("the syntax set built in"))
}

pub fn theme_set() -> &'static syntect::highlighting::Theme {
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
        let bytes = buf[..buf.len().min(HEX_BYTES)].to_vec();
        p.body = Body::Text(hexdump(&bytes, 8));
        p.hex = Some(bytes);
        return;
    }
    let s = String::from_utf8_lossy(&buf).into_owned();
    let line_count = s.lines().count();
    p.facts.push(("Lines".into(), if buf.len() as u64 >= max { format!("{line_count}+") } else { line_count.to_string() }));
    // Markdown reads like a page (the source is what quick edit shows)
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if matches!(ext.as_str(), "md" | "markdown" | "mdown" | "mkd") {
        let (lines, map) = crate::markdown::render(&s, 5000);
        p.body = Body::Text(lines);
        p.line_map = Some(map);
        return;
    }
    p.body = Body::Text(highlight(path, &s, 5000));
}

/// The syntax for a file: by extension, by name (Makefile), by its first line (#!).
pub fn find_syntax(path: &Path, first_line: &str) -> Option<&'static syntect::parsing::SyntaxReference> {
    let ss = syntax_set();
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    ss.find_syntax_by_extension(&ext).or_else(|| ss.find_syntax_by_extension(&name)).or_else(|| ss.find_syntax_by_first_line(first_line))
}

/// Text highlighted as `path`'s kind (code blocks in Markdown use a made-up name).
pub fn highlight_text(path: &Path, s: &str, max_lines: usize) -> Vec<Line<'static>> {
    highlight(path, s, max_lines)
}

fn highlight(path: &Path, s: &str, max_lines: usize) -> Vec<Line<'static>> {
    use syntect::easy::HighlightLines;
    let ss = syntax_set();
    let syntax = find_syntax(path, s.lines().next().unwrap_or(""));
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

/// The bytes a binary file's preview shows.
const HEX_BYTES: usize = 1024;

/// Columns a hex dump of `per` bytes a row takes.
pub fn hexdump_width(per: usize) -> usize {
    6 + per * 3 + 1 + per
}

/// Bytes as rows of `per`: the offset, the bytes in hex, the printable ones as text.
pub fn hexdump(b: &[u8], per: usize) -> Vec<Line<'static>> {
    b.chunks(per)
        .enumerate()
        .map(|(i, c)| {
            let hex: String = c.iter().map(|x| format!("{x:02x} ")).collect();
            let txt: String = c.iter().map(|&x| if (32..127).contains(&x) { x as char } else { '·' }).collect();
            Line::from(vec![
                Span::styled(format!("{:04x}  ", i * per), Style::default().fg(theme::SURFACE1)),
                Span::styled(format!("{hex:<w$} ", w = per * 3), Style::default().fg(theme::OVERLAY0)),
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
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let decoded = if ext == "heic" || ext == "heif" { heif(path) } else { decode_upright(path) };
    match decoded {
        Ok(img) => {
            // (a JPEG 2000 may be decoded smaller: its own size from its header)
            let (w, h) = jpeg2000_size(path).unwrap_or((img.width(), img.height()));
            p.facts.insert(0, ("Size".into(), format!("{w} × {h} px")));
            p.body = Body::Image(shrink(img));
        }
        Err(e) => p.facts.push(("Image".into(), format!("can't decode: {e}"))),
    }
}

/// A DICOM file: one frame (its frames are pages, as a PDF's), what it says about it.
fn dicom(path: &Path, frame: u32, p: &mut Preview) {
    match crate::dicom::read(path, frame) {
        Ok(s) => {
            p.facts.extend(s.facts);
            p.pages = (s.frames > 1).then_some(s.frames);
            p.body = Body::Image(shrink(s.image));
        }
        Err(e) => p.facts.push(("DICOM".into(), format!("can't decode: {e}"))),
    }
}

/// Decode an image the way it is meant to be seen: turned as its EXIF orientation says
/// (phones store photos as the sensor saw them and note the turn).
pub fn decode_upright(path: &Path) -> Result<DynamicImage, String> {
    use image::ImageDecoder;
    // JPEG 2000: a decoder of its own (by content, whatever the name)
    if let Some(dims) = jpeg2000_size(path) {
        return jpeg2000(path, dims);
    }
    let r = image::ImageReader::open(path).and_then(|r| r.with_guessed_format()).map_err(|e| e.to_string())?;
    let mut dec = r.into_decoder().map_err(|e| e.to_string())?;
    let orientation = dec.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(dec).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// A JPEG 2000 file's width and height, from its header (a .jp2's `ihdr` box, or a
/// bare codestream's `SIZ` marker); None when it isn't one.
pub fn jpeg2000_size(path: &Path) -> Option<(u32, u32)> {
    use std::io::Read;
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(64 * 1024).read_to_end(&mut head).ok()?;
    jpeg2000_size_in(&head)
}

fn jpeg2000_size_in(head: &[u8]) -> Option<(u32, u32)> {
    let be = |b: &[u8]| u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
    const JP2: [u8; 12] = [0, 0, 0, 0x0c, b'j', b'P', b' ', b' ', 0x0d, 0x0a, 0x87, 0x0a];
    if head.starts_with(&JP2) {
        // the image header box: height, then width
        let at = head.windows(4).position(|w| w == b"ihdr")? + 4;
        let b = head.get(at..at + 8)?;
        return Some((be(&b[4..8]), be(&b[0..4])));
    }
    // a bare codestream: SOC, then SIZ (length, capabilities, then the grid's size and offset)
    if head.starts_with(&[0xff, 0x4f, 0xff, 0x51]) {
        let b = head.get(8..24)?;
        let (w, h, x0, y0) = (be(&b[0..4]), be(&b[4..8]), be(&b[8..12]), be(&b[12..16]));
        return Some((w.saturating_sub(x0), h.saturating_sub(y0)));
    }
    None
}

/// Previews need no more than this many pixels a side: a bigger JPEG 2000 is decoded at
/// a reduced resolution (each step halves the sides, and saves most of the work).
const J2K_SIDE_MAX: u32 = 2048;

fn jpeg2000(path: &Path, (w, h): (u32, u32)) -> Result<DynamicImage, String> {
    if w == 0 || h == 0 {
        return Err("no picture in it".into());
    }
    let mut reduce = 0;
    while reduce < 16 && (w.max(h) >> reduce) > J2K_SIDE_MAX {
        reduce += 1;
    }
    // a file with fewer resolution levels can't be reduced that far: less, then, but
    // never into a picture too big to hold
    let mut last = String::new();
    for r in (0..=reduce).rev() {
        if u64::from(w >> r) * u64::from(h >> r) > 100_000_000 {
            return Err(format!("too big to show ({w} × {h} px){}", if last.is_empty() { String::new() } else { format!(": {last}") }));
        }
        match jpeg2k::Image::from_file_with(path, jpeg2k::DecodeParameters::new().reduce(r)) {
            Ok(img) => return DynamicImage::try_from(&img).map_err(|e| e.to_string()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(last)
}

/// HEIC/HEIF (iPhone photos): decoded by an outside tool into a temporary JPEG, which
/// comes out upright (the tools apply the file's own rotation). libheif's `heif-dec`
/// (`heif-convert` before 1.17), else ImageMagick; without them, no picture.
fn heif(path: &Path) -> Result<DynamicImage, String> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (path, meta.len(), meta.modified().ok()).hash(&mut h);
    let dir = crate::private::dir("heif")?;
    let out = dir.join(format!("{:016x}.jpg", h.finish()));
    if !out.is_file() {
        // written under another name first: a decode cut off never passes for a picture
        let part = out.with_extension("part.jpg");
        let src = path.as_os_str();
        let tries: [(&str, Vec<&std::ffi::OsStr>); 3] = [
            ("heif-dec", vec!["-q".as_ref(), "85".as_ref(), src, part.as_os_str()]),
            ("heif-convert", vec!["-q".as_ref(), "85".as_ref(), src, part.as_os_str()]),
            ("magick", vec![src, "-auto-orient".as_ref(), "-thumbnail".as_ref(), "2000x2000>".as_ref(), part.as_os_str()]),
        ];
        let mut last = String::from("needs heif-dec (libheif) or ImageMagick");
        for (tool, args) in tries {
            match limited(std::process::Command::new(tool).args(&args)) {
                Ok(o) if o.status.success() && part.is_file() && std::fs::rename(&part, &out).is_ok() => break,
                Ok(o) => last = String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("failed").to_string(),
                Err(_) => {}
            }
        }
        if !out.is_file() {
            return Err(last);
        }
    }
    // the tools have turned it already: read the pixels as they are
    image::open(&out).map_err(|e| e.to_string())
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
    if !place_facts(path, p)
        && let (Some(la), Some(lo)) = (get(Tag::GPSLatitude), get(Tag::GPSLongitude))
    {
        p.facts.push(("GPS".into(), format!("{la}, {lo}")));
    }
}

/// Where a photo or video was taken: the place from the built-in list of cities (as
/// `$P` names it when renaming), and the position in short; false without one.
fn place_facts(path: &Path, p: &mut Preview) -> bool {
    let Some((lat, lon)) = crate::taken::read(path).and_then(|t| t.pos) else { return false };
    if let Some(place) = crate::places::at(lat, lon) {
        let name = crate::places::format(&place, "city, region, country");
        if !name.is_empty() {
            p.facts.push(("Place".into(), name));
        }
    }
    p.facts.push(("GPS".into(), gps_text(lat, lon)));
    true
}

/// `52.47828° N, 13.42363° E` (five decimals: about a metre).
fn gps_text(lat: f64, lon: f64) -> String {
    format!("{:.5}° {}, {:.5}° {}", lat.abs(), if lat < 0.0 { 'S' } else { 'N' }, lon.abs(), if lon < 0.0 { 'W' } else { 'E' })
}

// ----- external tools -----

fn have(tool: &str) -> bool {
    static FOUND: OnceLock<std::sync::Mutex<HashMap<String, bool>>> = OnceLock::new();
    let m = FOUND.get_or_init(Default::default);
    let mut m = m.lock().unwrap();
    *m.entry(tool.to_string()).or_insert_with(|| Command::new(tool).arg("-version").output().is_ok() || Command::new(tool).arg("-v").output().is_ok())
}

/// How long an outside tool may take for a preview: one that hangs on a file (broken,
/// or made to) would hold up every preview after it.
const TOOL_MAX: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 2 } else { 10 });

/// Run a preview tool, its output collected, killed when it takes longer than
/// [`TOOL_MAX`].
pub fn limited(cmd: &mut Command) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    let mut child = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
    // read beside it, so a full pipe never stalls the tool
    let pipe = |r: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut r) = r {
                let _ = r.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = pipe(child.stdout.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let err = pipe(child.stderr.take().map(|r| Box::new(r) as Box<dyn Read + Send>));
    let start = std::time::Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait()? {
            break st;
        }
        if start.elapsed() > TOOL_MAX {
            let _ = child.kill();
            let _ = child.wait();
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "took too long"));
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    };
    Ok(std::process::Output { status, stdout: out.join().unwrap_or_default(), stderr: err.join().unwrap_or_default() })
}

fn tmp_png(tag: &str) -> PathBuf {
    let dir = crate::private::dir("frames").unwrap_or_else(|_| std::env::temp_dir());
    dir.join(format!("{}-{tag}.png", std::process::id()))
}

fn load_png(path: &Path) -> Option<DynamicImage> {
    let img = image::open(path).ok();
    let _ = std::fs::remove_file(path);
    img.map(shrink)
}

fn pdf(path: &Path, page: u32, p: &mut Preview) {
    if have("pdfinfo")
        && let Ok(o) = limited(Command::new("pdfinfo").arg(path))
    {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some((k, v)) = line.split_once(':') {
                let (k, v) = (k.trim(), v.trim());
                if k == "Pages" {
                    p.pages = v.parse().ok();
                } else if ["Title", "Author", "Page size"].contains(&k) && !v.is_empty() {
                    p.facts.push((k.to_string(), v.to_string()));
                }
            }
        }
        // which page is shown, of how many (the wheel or ↑↓ while reading turn pages)
        if let Some(n) = p.pages {
            let at = if n > 1 { format!("{} / {n}", page.min(n - 1) + 1) } else { "1".into() };
            p.facts.insert(0, ("Page".into(), at));
        }
    }
    let page = p.pages.map_or(page, |n| page.min(n.saturating_sub(1)));
    if !have("pdftoppm") {
        p.facts.push(("Preview".into(), "install poppler (pdftoppm) for a picture".into()));
        return;
    }
    let out = tmp_png("pdf");
    let stem = out.with_extension("");
    let n = (page + 1).to_string();
    let ok = limited(Command::new("pdftoppm").args(["-png", "-f", &n, "-l", &n, "-singlefile", "-scale-to", "1200"]).arg(path).arg(&stem)).is_ok_and(|o| o.status.success());
    if ok && let Some(img) = load_png(&out) {
        p.body = Body::Image(img);
    }
}

/// Duration, codecs, size… from ffprobe; returns the duration in seconds.
fn media_facts(path: &Path, p: &mut Preview) -> Option<f64> {
    if !have("ffprobe") {
        return None;
    }
    // local files only: a "video" that is a playlist doesn't make it fetch anything
    let Ok(o) = limited(Command::new("ffprobe").args(["-v", "error", "-protocol_whitelist", "file,pipe", "-show_entries", "format=duration,bit_rate:stream=codec_type,codec_name,width,height,r_frame_rate", "-of", "json"]).arg(path)) else {
        return None;
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) else { return None };
    let duration = v["format"]["duration"].as_str().and_then(|d| d.parse::<f64>().ok());
    if let Some(d) = duration {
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
    duration
}

/// Positions a video can be scrubbed to (the wheel moves one, like PDF pages).
pub const VIDEO_STEPS: u32 = 50;

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Where step `step` of a video `duration` seconds long is: step 0 a little in (the first
/// frame is often black), the last just before the end.
fn video_time(step: u32, duration: f64) -> f64 {
    if step == 0 {
        return 3.0f64.min(duration / 10.0);
    }
    (duration * step as f64 / (VIDEO_STEPS - 1) as f64).min((duration - 0.5).max(0.0))
}

fn video(path: &Path, step: u32, p: &mut Preview) {
    let duration = media_facts(path, p);
    place_facts(path, p);
    if !have("ffmpeg") {
        p.facts.push(("Preview".into(), "install ffmpeg for a picture".into()));
        return;
    }
    let out = tmp_png("video");
    // scrubbing: where we are, as a little timeline
    let mut times = vec!["3".to_string(), "0".to_string()];
    if let Some(d) = duration.filter(|d| *d > 1.0) {
        let step = step.min(VIDEO_STEPS - 1);
        p.pages = Some(VIDEO_STEPS);
        p.page = step;
        let t = video_time(step, d);
        const BAR: usize = 24;
        let at = ((step as usize * (BAR - 1)) / (VIDEO_STEPS as usize - 1)).min(BAR - 1);
        let bar: String = (0..BAR).map(|i| if i == at { '●' } else if i < at { '━' } else { '─' }).collect();
        // the seek bar shows the duration: no separate row (audio keeps it)
        p.facts.retain(|(k, _)| k != "Duration");
        p.facts.insert(0, ("At".into(), format!("{bar} {} / {}", clock(t), clock(d))));
        times = vec![format!("{t:.2}"), "0".to_string()];
    }
    // the frame there; fall back to the first
    for at in &times {
        let ok = limited(
            Command::new("ffmpeg")
            .args(["-v", "error", "-y", "-protocol_whitelist", "file,pipe", "-ss", at.as_str(), "-i"])
            .arg(path)
            .args(["-frames:v", "1", "-vf", "scale='min(1200,iw)':-2"])
            .arg(&out)
        )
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

    #[test]
    fn photos_turn_as_their_exif_says() {
        let d = tempfile::tempdir().unwrap();
        // a 4 × 2 picture, stored as the sensor saw it, noted "turn 90° clockwise" (6)
        let mut jpg = Vec::new();
        DynamicImage::new_rgb8(4, 2).write_to(&mut std::io::Cursor::new(&mut jpg), image::ImageFormat::Jpeg).unwrap();
        let tiff: &[u8] = &[b'M', b'M', 0, 42, 0, 0, 0, 8, 0, 1, 0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0, 0, 0, 0, 0];
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(tiff);
        let len = (app1.len() + 2) as u16;
        let mut out = jpg[..2].to_vec();
        out.extend_from_slice(&[0xFF, 0xE1]);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&app1);
        out.extend_from_slice(&jpg[2..]);
        let p = d.path().join("photo-001.jpg");
        std::fs::write(&p, &out).unwrap();
        let img = decode_upright(&p).unwrap();
        assert_eq!((img.width(), img.height()), (2, 4), "shown upright, as portrait");
        // without the note: as stored
        let q = d.path().join("photo-002.jpg");
        std::fs::write(&q, &jpg).unwrap();
        let img = decode_upright(&q).unwrap();
        assert_eq!((img.width(), img.height()), (4, 2));
    }

    /// A tiny PDF with `n` empty pages (no xref table: poppler rebuilds it).
    fn tiny_pdf(n: usize) -> String {
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 3 + i)).collect();
        let mut out = format!("%PDF-1.4\n1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj\n2 0 obj << /Type /Pages /Kids [{}] /Count {n} >> endobj\n", kids.join(" "));
        for i in 0..n {
            out.push_str(&format!("{} 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] >> endobj\n", 3 + i));
        }
        out.push_str("trailer << /Root 1 0 R >>\n%%EOF\n");
        out
    }

    #[test]
    fn video_scrubbing() {
        assert_eq!(video_time(0, 100.0), 3.0);
        assert_eq!(video_time(VIDEO_STEPS - 1, 100.0), 99.5);
        assert!((video_time(VIDEO_STEPS / 2, 100.0) - 51.0).abs() < 1.5);
        if !have("ffmpeg") || !have("ffprobe") {
            return; // ffmpeg is optional
        }
        // a 4 second test pattern, made here
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("clip.mp4");
        let ok = Command::new("ffmpeg").args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=4:size=64x48:rate=10", "-pix_fmt", "yuv420p"]).arg(&f).output().is_ok_and(|o| o.status.success());
        if !ok {
            return;
        }
        let mut r = req(&f, false);
        r.page = 30;
        let p = make(&r);
        assert_eq!(p.pages, Some(VIDEO_STEPS));
        assert!(p.facts.iter().any(|(k, v)| k == "At" && v.contains("/ 0:04")), "{:?}", p.facts);
        assert!(matches!(p.body, Body::Image(_)), "the frame there");
    }

    #[test]
    fn pdf_pages() {
        if !have("pdfinfo") || !have("pdftoppm") {
            return; // poppler is optional
        }
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("doc.pdf");
        std::fs::write(&f, tiny_pdf(3)).unwrap();
        let mut r = req(&f, false);
        r.page = 1;
        let p = make(&r);
        assert_eq!(p.pages, Some(3));
        assert!(p.facts.iter().any(|(k, v)| k == "Page" && v == "2 / 3"), "{:?}", p.facts);
        assert!(matches!(p.body, Body::Image(_)), "page 2 rendered");
    }

    fn req(path: &Path, is_dir: bool) -> Request {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        Request { path: path.to_path_buf(), modified: None, is_dir, kind: theme::kind_of(&name, is_dir), max_bytes: 4096, max_px: (0, 0), png: true, enlarge: 1, page: 0, previewers: Default::default() }
    }

    #[test]
    fn a_file_in_a_snapshot_shows_its_checksum() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("project");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("notes.txt"), "hello").unwrap();
        let snap = d.path().join("project.ncdu.json");
        crate::snapshot::write(&folder, &snap, &mut |_| {}).unwrap();
        let p = make(&req(&snap.join("notes.txt"), false));
        let want = format!("{:016x} (xxh3)", crate::snapshot::checksum(&folder.join("notes.txt")).unwrap());
        assert!(p.facts.contains(&("Checksum".into(), want)), "{:?}", p.facts);
    }

    #[test]
    #[cfg(unix)]
    fn a_tool_that_hangs_is_stopped() {
        let t = std::time::Instant::now();
        // (a short limit would need a parameter; sleep longer than the limit instead)
        let r = limited(Command::new("sh").args(["-c", "echo hi; sleep 30"]));
        assert!(r.is_err_and(|e| e.kind() == std::io::ErrorKind::TimedOut));
        assert!(t.elapsed() < TOOL_MAX + std::time::Duration::from_secs(2));
        let o = limited(Command::new("sh").args(["-c", "echo hi"])).unwrap();
        assert_eq!(o.stdout, b"hi\n");
    }

    #[test]
    fn small_pictures_fill_the_preview() {
        let shown = |w: u32, h: u32, max_px: (u32, u32), enlarge: u32| {
            let req = Request { max_px, enlarge, png: false, ..req(Path::new("/x.png"), false) };
            let p = Preview { path: req.path.clone(), png: None, modified: None, facts: Vec::new(), body: Body::Image(DynamicImage::new_rgb8(w, h)), stats: None, page: 0, pages: None, line_map: None, hex: None };
            match finish(&req, p).body {
                Body::Image(img) => (img.width(), img.height()),
                _ => panic!("a picture"),
            }
        };
        // a 512 px slice in a 1000 × 1400 px preview: as wide as the preview
        assert_eq!(shown(512, 512, (1000, 1400), 4), (1000, 1000));
        // a 300 × 100 strip: as wide as it fits, keeping its shape
        assert_eq!(shown(300, 100, (900, 900), 4), (900, 300));
        // an icon: at most four times its size
        assert_eq!(shown(16, 16, (1000, 1000), 4), (64, 64));
        // nearly fitting already, or switched off: as it is
        assert_eq!(shown(950, 950, (1000, 1000), 4), (950, 950));
        assert_eq!(shown(512, 512, (1000, 1400), 1), (512, 512));
        // a big one still made smaller
        assert_eq!(shown(4000, 2000, (1000, 1000), 4), (1000, 500));
        assert_eq!(shown(4000, 2000, (1000, 1000), 1), (1000, 500));
        // a 194 px slice: four times by default, eight when set, the whole room without a limit
        assert_eq!(shown(194, 194, (1600, 1400), 4), (776, 776));
        assert_eq!(shown(194, 194, (1600, 1400), 8), (1400, 1400));
        assert_eq!(shown(194, 194, (1600, 1400), 0), (1400, 1400));
        assert_eq!(shown(16, 16, (1000, 1000), 0), (1000, 1000));
    }

    #[test]
    #[cfg(unix)]
    fn previewers_come_first_and_fall_back() {
        use crate::previewers::{Output, Previewer};
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("data.txt");
        std::fs::write(&f, "plain text\n").unwrap();
        let pv = |cmd: &str| Previewer { name: "upper".into(), matches: vec!["*.txt".into()], command: vec!["sh".into(), "-c".into(), cmd.into(), "sh".into(), "{path}".into()], output: Output::Text };
        let text = |p: &Preview| match &p.body {
            Body::Text(l) => l.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>()).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        };
        // matching: its output, before the built-in text preview
        let r = Request { previewers: std::sync::Arc::new(vec![pv("tr a-z A-Z < \"$1\"")]), ..req(&f, false) };
        let p = make(&r);
        assert_eq!(text(&p), "PLAIN TEXT");
        assert!(p.facts.contains(&("Preview".into(), "via upper".into())));
        // failing: the built-in preview, and why it failed
        let r = Request { previewers: std::sync::Arc::new(vec![pv("echo broken >&2; exit 1")]), ..req(&f, false) };
        let p = make(&r);
        assert!(text(&p).contains("plain text"), "{}", text(&p));
        assert!(p.facts.contains(&("Previewer".into(), "upper: broken".into())), "{:?}", p.facts);
        // not matching: not run
        let other = d.path().join("data.md");
        std::fs::write(&other, "x").unwrap();
        let r = Request { previewers: std::sync::Arc::new(vec![pv("exit 1")]), ..req(&other, false) };
        assert!(!make(&r).facts.iter().any(|(k, _)| k == "Previewer"));
    }

    #[test]
    fn positions_read_short_with_their_place() {
        assert_eq!(gps_text(52.478283, 13.423633), "52.47828° N, 13.42363° E");
        assert_eq!(gps_text(-33.8688, -70.5), "33.86880° S, 70.50000° W");
        let berlin = crate::places::at(52.4783, 13.4236).expect("near Berlin");
        assert!(crate::places::format(&berlin, "city, region, country").starts_with("Berlin"));
    }

    #[test]
    fn jpeg_2000_files_and_codestreams() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/testdata");
        for name in ["gradient.jp2", "gradient.j2k"] {
            assert_eq!(jpeg2000_size(&dir.join(name)), Some((64, 48)), "{name}");
            let img = decode_upright(&dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert_eq!((img.width(), img.height()), (64, 48));
        }
        // wide: decoded at a reduced resolution, its size told from the header
        let wide = dir.join("wide.jp2");
        let img = decode_upright(&wide).unwrap();
        assert!(img.width() <= J2K_SIDE_MAX && img.width() >= J2K_SIDE_MAX / 2, "{}", img.width());
        let p = make(&req(&wide, false));
        assert!(p.facts.contains(&("Size".into(), "5000 × 40 px".into())), "{:?}", p.facts);
        // found by content, whatever the name; not a JPEG 2000: None
        let d = tempfile::tempdir().unwrap();
        std::fs::copy(dir.join("gradient.jp2"), d.path().join("scan.bin")).unwrap();
        assert_eq!(jpeg2000_size(&d.path().join("scan.bin")), Some((64, 48)));
        assert_eq!(jpeg2000_size_in(b"\x89PNG\r\n"), None);
    }

    #[test]
    fn dicom_files_show_a_frame() {
        let d = tempfile::tempdir().unwrap();
        // no extension, as scanners write them: found by content
        let f = d.path().join("IM0001");
        let frame: Vec<u16> = (0..12).collect();
        std::fs::write(&f, crate::dicom::sample(4, 3, &[frame.clone(), frame], 8, "MONOCHROME2")).unwrap();
        let mut r = req(&f, false);
        r.page = 1;
        let p = make(&r);
        assert!(matches!(p.body, Body::Image(_)), "{:?}", p.facts);
        assert_eq!(p.pages, Some(2), "frames turn as pages");
        assert!(p.facts.contains(&("Frame".into(), "2 / 2".into())), "{:?}", p.facts);
        // one that can't be read says so, and shows nothing
        let bad = d.path().join("broken.dcm");
        std::fs::write(&bad, b"nothing").unwrap();
        let p = make(&req(&bad, false));
        assert!(p.facts.iter().any(|(k, v)| k == "DICOM" && v.starts_with("can't decode")), "{:?}", p.facts);
    }

    #[test]
    fn html_reads_like_a_page() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("index.html");
        std::fs::write(&f, "<html><head><title>Home</title></head><body><h1>Welcome</h1><p>Hello <b>there</b>.</p></body></html>").unwrap();
        let p = make(&req(&f, false));
        let Body::Text(lines) = p.body else { panic!() };
        let text: Vec<String> = lines.iter().map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect()).collect();
        assert_eq!(text.iter().filter(|l| !l.is_empty()).cloned().collect::<Vec<_>>(), ["Welcome", "Hello there."], "no tags, no marks");
        assert!(p.facts.contains(&("Title".into(), "Home".into())), "{:?}", p.facts);
    }

    #[test]
    fn toml_is_highlighted() {
        let src = "# lazyfile\n[[previewers]]\nname = \"DICOM\" # a comment\nmatch = [\"*.dcm\", 'x']\nsize = 1_000\nok = true\nwhen = 2026-12-15\nt = { a = 1, b = \"c\" }\n";
        assert_eq!(find_syntax(Path::new("config.toml"), "").map(|s| s.name.as_str()), Some("TOML"));
        assert_eq!(find_syntax(Path::new("Cargo.lock"), "").map(|s| s.name.as_str()), Some("TOML"));
        let lines = highlight(Path::new("config.toml"), src, 100);
        assert_eq!(lines.len(), 8);
        // every line in more than one color: comment, section, key, string, number, …
        for (i, l) in lines.iter().enumerate().skip(1) {
            let colors: std::collections::HashSet<_> = l.spans.iter().filter(|s| !s.content.trim().is_empty()).map(|s| s.style.fg).collect();
            assert!(colors.len() > 1, "line {i}: {:?}", l.spans);
        }
        let text: String = lines.iter().flat_map(|l| l.spans.iter().map(|s| s.content.to_string())).collect::<Vec<_>>().join("");
        assert_eq!(text.replace('\n', ""), src.replace('\n', ""));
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
        // the bytes kept: a dump as wide as the pane allows
        assert_eq!(p.hex.as_deref(), Some(&[0u8, 1, 2, 3, 255, 0][..]));
        let bytes: Vec<u8> = (0..40).collect();
        let text = |l: &Line| l.spans.iter().map(|s| s.content.as_ref()).collect::<String>();
        let rows = hexdump(&bytes, 16);
        assert_eq!(rows.len(), 3);
        assert!(text(&rows[1]).starts_with("0010  10 11 12"), "{:?}", text(&rows[1]));
        assert_eq!(text(&rows[0]).chars().count(), hexdump_width(16), "a full row fills its width");
        assert_eq!(hexdump(&bytes, 8).len(), 5);
        assert!(p.facts.iter().any(|(_, v)| v == "binary"));
    }

    #[test]
    fn folder_preview_has_no_directly_row() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("a.png"), "x").unwrap();
        std::fs::write(d.path().join("b.txt"), "xy").unwrap();
        let p = make(&req(d.path(), true));
        let get = |k: &str| p.facts.iter().find(|(kk, _)| kk == k).map(|(_, v)| v.clone()).unwrap();
        assert!(p.facts.iter().all(|(k, _)| k != "Directly"), "the counts are in Total and the histograms");
        let _ = get;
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
