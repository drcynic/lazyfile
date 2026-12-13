//! `/`: find files below the shown folder by name (fuzzy).
//!
//! A background thread lists everything below the folder, breadth first, and sends
//! the paths in batches; the UI matches the query against what has arrived so far.
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// A path below the root, whether it is a folder, and its size (files only).
pub type Item = (String, bool, u64);

/// What the matches are made of (for the sidebar).
#[derive(Default, Debug, Clone)]
pub struct Summary {
    pub files: usize,
    pub dirs: usize,
    pub bytes: u64,
    /// Extensions by number of files, most first: (extension, files, bytes). "" for none.
    pub exts: Vec<(String, usize, u64)>,
    /// Files by size, one bucket per factor of ten: < 100 B, < 1k, < 10k, … , ≥ 1G.
    pub sizes: [usize; SIZE_BUCKETS],
}

pub const SIZE_BUCKETS: usize = 9;
/// The lower bound of each size bucket.
pub const SIZE_LABELS: [&str; SIZE_BUCKETS] = ["0", "100", "1k", "10k", "100k", "1M", "10M", "100M", "1G"];

/// The size bucket of `bytes`.
pub fn size_bucket(bytes: u64) -> usize {
    let mut b = 0;
    let mut limit = 100u64;
    while bytes >= limit && b + 1 < SIZE_BUCKETS {
        b += 1;
        limit = limit.saturating_mul(10);
    }
    b
}

/// The extension of a file name, lowercase; "" for none (also ".bashrc").
pub fn extension(name: &str) -> std::borrow::Cow<'_, str> {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => {
            let e = &name[i + 1..];
            if e.bytes().any(|c| c.is_ascii_uppercase()) { e.to_ascii_lowercase().into() } else { e.into() }
        }
        _ => "".into(),
    }
}

/// Narrow `ranked` (indices into `paths`, best first) to an extension and/or a size
/// bucket, and count what they are made of. Like shop filters, each part of the summary
/// counts as if its own filter weren't set: the extensions within the size bucket, the
/// sizes within the extension. Folders drop out while a filter is set.
pub fn facet(paths: &[Item], ranked: &[usize], ext: Option<&str>, size: Option<usize>) -> (Vec<usize>, Summary) {
    let mut sum = Summary::default();
    let mut exts: HashMap<std::borrow::Cow<'_, str>, (usize, u64)> = HashMap::new();
    let filtering = ext.is_some() || size.is_some();
    let mut hits = if filtering { Vec::new() } else { ranked.to_vec() };
    for &i in ranked {
        let (p, is_dir, bytes) = &paths[i];
        if *is_dir {
            if !filtering {
                sum.dirs += 1;
            }
            continue;
        }
        let name = p.rsplit('/').next().unwrap_or(p);
        let e = extension(name);
        let bucket = size_bucket(*bytes);
        let ext_ok = ext.is_none_or(|x| x == e);
        let size_ok = size.is_none_or(|b| b == bucket);
        if size_ok {
            let c = exts.entry(e).or_default();
            c.0 += 1;
            c.1 += bytes;
        }
        if ext_ok {
            sum.sizes[bucket] += 1;
        }
        if ext_ok && size_ok {
            sum.files += 1;
            sum.bytes += bytes;
            if filtering {
                hits.push(i);
            }
        }
    }
    sum.exts = exts.into_iter().map(|(k, (n, b))| (k.into_owned(), n, b)).collect();
    sum.exts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    (hits, sum)
}

/// Count what `hits` are made of (no filters).
#[cfg(test)]
pub fn summarize(paths: &[Item], hits: &[usize]) -> Summary {
    facet(paths, hits, None, None).1
}

/// Folders never searched (noise).
const SKIP: [&str; 2] = [".git", "node_modules"];

pub struct Search {
    pub root: PathBuf,
    pub input: crate::input::TextInput,
    /// Relative paths and whether they are folders.
    pub paths: Vec<Item>,
    pub done: bool,
    /// The listing stops after this many entries.
    pub max: usize,
    /// All matches of the query, best first (indices into paths).
    ranked: Vec<usize>,
    /// The matches shown: `ranked` narrowed by the filters. Only the rows on screen are
    /// drawn, and their matched characters are found when drawn.
    pub hits: Vec<usize>,
    /// Only files with this extension ("" for none), chosen in the sidebar.
    pub ext_filter: Option<String>,
    /// Only files in this size bucket, chosen in the sidebar.
    pub size_filter: Option<usize>,
    /// The sidebar lists every extension, not only the most common.
    pub all_exts: bool,
    /// First extension row shown while all are listed (the wheel scrolls them).
    pub ext_offset: usize,
    /// Matched character positions of the rows drawn so far.
    positions: HashMap<usize, Vec<u32>>,
    /// What the matches are made of.
    pub summary: Summary,
    pub cursor: usize,
    pub offset: usize,
    /// Scroll to keep the cursor in view; off after the mouse wheel scrolled.
    pub follow: bool,
    /// Identifies the listing, so batches of an older search are ignored.
    pub generation: u64,
    /// Set to stop this search's listing.
    stop: Arc<AtomicBool>,
    /// Fuzzy (m.*p.*3) instead of plain text matching.
    pub fuzzy: bool,
    matched_query: Option<(String, usize, bool)>,
    matched_at: Instant,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Search {
    pub fn start(root: PathBuf, show_hidden: bool, max: usize, out: impl Fn(u64, Vec<Item>, bool) + Send + 'static) -> Search {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let (r, st) = (root.clone(), stop.clone());
        std::thread::Builder::new().name("search".into()).spawn(move || walk(&r, show_hidden, max, generation, &st, out)).expect("spawn search");
        Search {
            root,
            input: Default::default(),
            paths: Vec::new(),
            done: false,
            max,
            ranked: Vec::new(),
            hits: Vec::new(),
            ext_filter: None,
            size_filter: None,
            all_exts: false,
            ext_offset: 0,
            positions: HashMap::new(),
            summary: Summary::default(),
            cursor: 0,
            offset: 0,
            follow: true,
            generation,
            stop,
            fuzzy: false,
            matched_query: None,
            matched_at: Instant::now(),
        }
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn add(&mut self, batch: Vec<Item>, done: bool) {
        self.paths.extend(batch);
        self.done = done;
    }

    /// The listing stopped at the limit: there may be more below.
    pub fn capped(&self) -> bool {
        self.done && self.paths.len() >= self.max
    }

    /// Match the query again if it or the paths changed. While the listing grows, at
    /// most every 300 ms (matching millions of paths takes a moment).
    /// Items were renamed (old path → new path, folders included): follow them.
    pub fn renamed(&mut self, pairs: &[(PathBuf, PathBuf)]) {
        for item in &mut self.paths {
            let full = self.root.join(&item.0);
            if let Some((a, b)) = pairs.iter().find(|(a, _)| full.starts_with(a))
                && let Ok(rest) = full.strip_prefix(a)
                && let Ok(rel) = b.join(rest).strip_prefix(&self.root)
            {
                item.0 = rel.to_string_lossy().into_owned();
            }
        }
        self.positions.clear();
        self.matched_query = None;
        self.refresh();
    }

    pub fn refresh(&mut self) {
        let q = self.input.text();
        let key = (q.clone(), self.paths.len(), self.fuzzy);
        if self.matched_query.as_ref() == Some(&key) {
            return;
        }
        let same_query = self.matched_query.as_ref().is_some_and(|(old, _, f)| *old == q && *f == self.fuzzy);
        if same_query && !self.done && self.matched_at.elapsed() < Duration::from_millis(300) {
            return;
        }
        self.matched_query = Some(key);
        self.matched_at = Instant::now();
        self.positions.clear();
        self.ranked = if self.fuzzy { rank(&self.paths, &q) } else { rank_text(&self.paths, &q) };
        self.apply_filters();
        if !same_query {
            self.cursor = 0;
            self.offset = 0;
        }
    }

    fn apply_filters(&mut self) {
        (self.hits, self.summary) = facet(&self.paths, &self.ranked, self.ext_filter.as_deref(), self.size_filter);
        self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
    }

    /// Apply changed filters.
    pub fn refresh_filters(&mut self) {
        self.apply_filters();
        self.cursor = 0;
        self.offset = 0;
    }

    /// Show only files with extension `e`; again: all.
    pub fn toggle_ext(&mut self, e: &str) {
        self.ext_filter = if self.ext_filter.as_deref() == Some(e) { None } else { Some(e.to_string()) };
        self.apply_filters();
        self.cursor = 0;
        self.offset = 0;
    }

    /// Show only files in size bucket `b`; again: all.
    pub fn toggle_size(&mut self, b: usize) {
        self.size_filter = if self.size_filter == Some(b) { None } else { Some(b) };
        self.apply_filters();
        self.cursor = 0;
        self.offset = 0;
    }

    pub fn focused(&self) -> Option<PathBuf> {
        self.hits.get(self.cursor).map(|i| self.root.join(&self.paths[*i].0))
    }

    /// The matched character positions in path `i` (for underlining).
    pub fn positions(&mut self, i: usize) -> &[u32] {
        let q = self.input.text();
        let fuzzy = self.fuzzy;
        let path = &self.paths[i].0;
        self.positions.entry(i).or_insert_with(|| if fuzzy { fuzzy_positions(path, &q) } else { text_positions(path, &q) })
    }
}

/// Where `w` (lowercase ASCII) occurs last in `hay`, ignoring ASCII case.
fn rfind_ascii(hay: &[u8], w: &[u8]) -> Option<usize> {
    if w.len() > hay.len() {
        return None;
    }
    (0..=hay.len() - w.len()).rev().find(|&s| hay[s..s + w.len()].eq_ignore_ascii_case(w))
}

/// Where each word occurs last in the path (char positions), or None if one is missing.
fn text_match(lower: &[char], words: &[Vec<char>]) -> Option<Vec<usize>> {
    words
        .iter()
        .map(|w| {
            if w.len() > lower.len() {
                return None;
            }
            (0..=lower.len() - w.len()).rev().find(|&s| lower[s..s + w.len()] == w[..])
        })
        .collect()
}

fn lower_chars(s: &str) -> Vec<char> {
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

/// Plain text: every word of the query appears in the path (any case). Hits in the
/// file name come first, then shallower and shorter paths. All matches, best first.
pub fn rank_text(paths: &[Item], query: &str) -> Vec<usize> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
    if words.is_empty() {
        return (0..paths.len()).collect();
    }
    let ascii = words.iter().all(|w| w.is_ascii());
    let wchars: Vec<Vec<char>> = words.iter().map(|w| w.chars().collect()).collect();
    // (fewer words in the name last, depth, length, index): sorts best first
    let mut hits: Vec<(u32, u32, u32, u32)> = Vec::new();
    for (i, (p, _, _)) in paths.iter().enumerate() {
        let in_name = if ascii {
            // fast path: bytes, no allocation
            let b = p.as_bytes();
            let name_start = b.iter().rposition(|&c| c == b'/').map(|x| x + 1).unwrap_or(0);
            let mut n = 0;
            let mut ok = true;
            for w in &words {
                match rfind_ascii(b, w.as_bytes()) {
                    Some(s) => n += u32::from(s >= name_start),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            n
        } else {
            let lower = lower_chars(p);
            let name_start = lower.iter().rposition(|&c| c == '/').map(|x| x + 1).unwrap_or(0);
            match text_match(&lower, &wchars) {
                Some(starts) => starts.iter().filter(|&&s| s >= name_start).count() as u32,
                None => continue,
            }
        };
        let depth = p.bytes().filter(|&c| c == b'/').count() as u32;
        hits.push((u32::MAX - in_name, depth, p.len() as u32, i as u32));
    }
    hits.sort_unstable();
    hits.into_iter().map(|h| h.3 as usize).collect()
}

/// The characters of `path` the text query matched.
pub fn text_positions(path: &str, query: &str) -> Vec<u32> {
    let words: Vec<Vec<char>> = query.split_whitespace().map(lower_chars).collect();
    let lower = lower_chars(path);
    let Some(starts) = text_match(&lower, &words) else { return Vec::new() };
    let mut idx: Vec<u32> = starts.iter().zip(&words).flat_map(|(&s, w)| (s..s + w.len()).map(|x| x as u32)).collect();
    idx.sort_unstable();
    idx.dedup();
    idx
}

/// All fuzzy matches of `query`, best first; without a query all paths (shallow first).
pub fn rank(paths: &[Item], query: &str) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..paths.len()).collect();
    }
    let mut cfg = Config::DEFAULT;
    cfg.set_match_paths();
    let mut m = Matcher::new(cfg);
    let pat = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(u32, u32, u32)> =
        paths.iter().enumerate().filter_map(|(i, (p, _, _))| pat.score(Utf32Str::new(p, &mut buf), &mut m).map(|s| (u32::MAX - s, p.len() as u32, i as u32))).collect();
    // best score first; shorter paths win ties
    scored.sort_unstable();
    scored.into_iter().map(|h| h.2 as usize).collect()
}

/// The characters of `path` the fuzzy query matched.
pub fn fuzzy_positions(path: &str, query: &str) -> Vec<u32> {
    if query.trim().is_empty() {
        return Vec::new();
    }
    let mut cfg = Config::DEFAULT;
    cfg.set_match_paths();
    let mut m = Matcher::new(cfg);
    let pat = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let mut idx = Vec::new();
    pat.indices(Utf32Str::new(path, &mut buf), &mut m, &mut idx);
    idx.sort_unstable();
    idx.dedup();
    idx
}

fn walk(root: &Path, show_hidden: bool, max: usize, generation: u64, stop: &AtomicBool, out: impl Fn(u64, Vec<Item>, bool)) {
    let mut queue = VecDeque::from([PathBuf::new()]);
    let mut batch = Vec::new();
    let mut count = 0;
    let mut last_send = std::time::Instant::now();
    while let Some(rel) = queue.pop_front() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(rd) = std::fs::read_dir(root.join(&rel)) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if (!show_hidden && name.starts_with('.')) || SKIP.contains(&name.as_str()) {
                continue;
            }
            let Ok(ft) = e.file_type() else { continue };
            let child = rel.join(&name);
            let is_dir = ft.is_dir();
            if is_dir {
                queue.push_back(child.clone());
            }
            // sizes of files (symlinks: the link itself)
            let size = if ft.is_file() { e.metadata().map(|m| m.len()).unwrap_or(0) } else { 0 };
            batch.push((child.to_string_lossy().into_owned(), is_dir, size));
            count += 1;
            if count >= max {
                out(generation, std::mem::take(&mut batch), true);
                return;
            }
        }
        if batch.len() >= 5000 || (!batch.is_empty() && last_send.elapsed().as_millis() > 100) {
            out(generation, std::mem::take(&mut batch), false);
            last_send = std::time::Instant::now();
        }
    }
    out(generation, batch, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuzzy_rank() {
        let paths: Vec<Item> = ["src/main.rs", "src/app.rs", "docs/manual.md", "Cargo.toml"].iter().map(|p| (p.to_string(), false, 0)).collect();
        let hits = rank(&paths, "main");
        assert_eq!(paths[hits[0]].0, "src/main.rs");
        assert!(!fuzzy_positions(&paths[hits[0]].0, "main").is_empty());
        assert!(rank(&paths, "zzz").is_empty());
        assert_eq!(rank(&paths, "").len(), 4);
    }

    #[test]
    fn text_rank() {
        let paths: Vec<Item> =
            ["build/x1mp3y.o", "music/song.mp3", "mp3/readme.txt", "deep/er/other.MP3", "m/p/3.txt"].iter().map(|p| (p.to_string(), false, 0)).collect();
        let hits = rank_text(&paths, "mp3");
        let names: Vec<&str> = hits.iter().map(|&i| paths[i].0.as_str()).collect();
        // contiguous only; names before folders; shallow first
        assert_eq!(names, vec!["build/x1mp3y.o", "music/song.mp3", "deep/er/other.MP3", "mp3/readme.txt"]);
        assert!(!names.contains(&"m/p/3.txt"));
        assert_eq!(text_positions("music/song.mp3", "mp3"), vec![11, 12, 13]);
        assert_eq!(rank_text(&paths, "song mp3").len(), 1);
        // non-ASCII queries take the slow path, with the same result
        let umlaut: Vec<Item> = ["Bilder/Übersicht.png", "x/ueber.txt"].iter().map(|p| (p.to_string(), false, 0)).collect();
        assert_eq!(rank_text(&umlaut, "über"), vec![0]);
        assert_eq!(text_positions("Bilder/Übersicht.png", "über"), vec![7, 8, 9, 10]);
    }

    #[test]
    fn walks_breadth_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/deep.txt"), "").unwrap();
        std::fs::write(d.path().join("top.txt"), "").unwrap();
        std::fs::create_dir_all(d.path().join(".git/objects")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Search::start(d.path().to_path_buf(), true, 1000, move |g, b, done| {
            tx.send((g, b, done)).unwrap();
        });
        while !s.done {
            let (_, b, done) = rx.recv().unwrap();
            s.add(b, done);
        }
        let names: Vec<&str> = s.paths.iter().map(|(p, _, _)| p.as_str()).collect();
        assert!(names.contains(&"a/b/deep.txt"));
        assert!(!names.iter().any(|n| n.starts_with(".git")));
        let top = names.iter().position(|n| *n == "top.txt").unwrap();
        let deep = names.iter().position(|n| *n == "a/b/deep.txt").unwrap();
        assert!(top < deep);
        s.input.set("deep");
        s.refresh();
        assert_eq!(s.focused().unwrap(), d.path().join("a/b/deep.txt"));
        assert!(!s.capped());
    }

    #[test]
    fn summary_of_matches() {
        assert_eq!(size_bucket(0), 0);
        assert_eq!(size_bucket(99), 0);
        assert_eq!(size_bucket(100), 1);
        assert_eq!(size_bucket(12_345), 3);
        assert_eq!(size_bucket(5_000_000_000), SIZE_BUCKETS - 1);
        let paths: Vec<Item> = vec![
            ("a/one.PNG".into(), false, 2000),
            ("a/two.png".into(), false, 50),
            ("b/notes.txt".into(), false, 300),
            ("b/.bashrc".into(), false, 10),
            ("b".into(), true, 0),
        ];
        let s = summarize(&paths, &[0, 1, 2, 3, 4]);
        assert_eq!((s.files, s.dirs, s.bytes), (4, 1, 2360));
        assert_eq!(s.exts[0], ("png".to_string(), 2, 2050));
        assert!(s.exts.iter().any(|e| e.0.is_empty() && e.1 == 1), "no extension");
        assert_eq!(s.sizes[0], 2);
        assert_eq!(s.sizes[1], 1);
        assert_eq!(s.sizes[2], 1);
        // only what matches
        assert_eq!(summarize(&paths, &[2]).files, 1);
        // filters: each part counts without its own filter
        let all = [0, 1, 2, 3, 4];
        let (hits, s) = facet(&paths, &all, Some("png"), None);
        assert_eq!(hits, vec![0, 1]);
        assert_eq!((s.files, s.dirs), (2, 0));
        assert_eq!(s.exts.len(), 3, "every extension stays listed");
        assert_eq!(s.sizes.iter().sum::<usize>(), 2, "sizes of the pngs");
        let (hits, s) = facet(&paths, &all, Some("png"), Some(2));
        assert_eq!(hits, vec![0]);
        assert_eq!(s.exts.iter().map(|e| e.1).sum::<usize>(), 1, "extensions within 1k–10k");
        let (hits, _) = facet(&paths, &all, Some(""), None);
        assert_eq!(hits, vec![3]);
    }

    #[test]
    fn listing_limit() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..20 {
            std::fs::write(d.path().join(format!("f{i}")), "").unwrap();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Search::start(d.path().to_path_buf(), true, 5, move |g, b, done| {
            tx.send((g, b, done)).unwrap();
        });
        while !s.done {
            let (_, b, done) = rx.recv().unwrap();
            s.add(b, done);
        }
        assert_eq!(s.paths.len(), 5);
        assert!(s.capped());
    }
}

#[cfg(test)]
mod bench {
    use super::*;

    /// `cargo test --release bench_ -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn bench_two_million() {
        let paths: Vec<Item> = (0..2_000_000).map(|i| (format!("dir{}/sub{}/some-file-name-{i}.txt", i % 997, i % 31), false, i as u64)).collect();
        for q in ["", "file", "name-1999", "sub3 name"] {
            let t = Instant::now();
            let n = rank_text(&paths, q).len();
            println!("text {q:>12}: {n:>8} hits in {:?}", t.elapsed());
        }
        let all: Vec<usize> = (0..paths.len()).collect();
        let t = Instant::now();
        let sum = summarize(&paths, &all);
        println!("summary of {} files in {:?}", sum.files, t.elapsed());
        let t = Instant::now();
        let n = rank(&paths, "sfn19").len();
        println!("fuzzy sfn19: {n} hits in {:?}", t.elapsed());
    }
}
