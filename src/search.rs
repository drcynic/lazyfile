//! `/`: find files below the shown folder by name (fuzzy).
//!
//! A background thread lists everything below the folder, breadth first, and sends
//! the paths in batches; the UI matches the query against what has arrived so far.
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Folders never searched (noise).
const SKIP: [&str; 2] = [".git", "node_modules"];
/// Stop listing after this many entries.
pub const MAX_ENTRIES: usize = 500_000;

pub struct Search {
    pub root: PathBuf,
    pub input: crate::input::TextInput,
    /// Relative paths and whether they are folders.
    pub paths: Vec<(String, bool)>,
    pub done: bool,
    /// Best matches: (index into paths, matched char positions).
    pub hits: Vec<(usize, Vec<u32>)>,
    /// File sizes of the hits shown so far (index into paths).
    pub sizes: std::collections::HashMap<usize, Option<u64>>,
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
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Search {
    pub fn start(root: PathBuf, show_hidden: bool, out: impl Fn(u64, Vec<(String, bool)>, bool) + Send + 'static) -> Search {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let (r, st) = (root.clone(), stop.clone());
        std::thread::Builder::new().name("search".into()).spawn(move || walk(&r, show_hidden, generation, &st, out)).expect("spawn search");
        Search {
            root,
            input: Default::default(),
            paths: Vec::new(),
            done: false,
            hits: Vec::new(),
            sizes: Default::default(),
            cursor: 0,
            offset: 0,
            follow: true,
            generation,
            stop,
            fuzzy: false,
            matched_query: None,
        }
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn add(&mut self, batch: Vec<(String, bool)>, done: bool) {
        self.paths.extend(batch);
        self.done = done;
    }

    /// Match the query again if it or the paths changed.
    pub fn refresh(&mut self) {
        let q = self.input.text();
        let key = (q.clone(), self.paths.len(), self.fuzzy);
        if self.matched_query.as_ref() == Some(&key) {
            return;
        }
        let same_query = self.matched_query.as_ref().is_some_and(|(old, _, f)| *old == q && *f == self.fuzzy);
        self.matched_query = Some(key);
        self.hits = if self.fuzzy { rank(&self.paths, &q, 1000) } else { rank_text(&self.paths, &q, 1000) };
        if !same_query {
            self.cursor = 0;
            self.offset = 0;
        }
        self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
    }

    pub fn focused(&self) -> Option<PathBuf> {
        self.hits.get(self.cursor).map(|(i, _)| self.root.join(&self.paths[*i].0))
    }
}

/// Plain text: every word of the query appears in the path (any case). Hits in the
/// file name come first, then shallower and shorter paths.
pub fn rank_text(paths: &[(String, bool)], query: &str, limit: usize) -> Vec<(usize, Vec<u32>)> {
    let words: Vec<Vec<char>> = query.split_whitespace().map(|w| w.chars().flat_map(|c| c.to_lowercase()).collect()).collect();
    if words.is_empty() {
        return (0..paths.len().min(limit)).map(|i| (i, Vec::new())).collect();
    }
    let mut hits: Vec<(usize, u32, Vec<u32>)> = Vec::new();
    for (i, (p, _)) in paths.iter().enumerate() {
        let lower: Vec<char> = p.chars().flat_map(|c| c.to_lowercase().next()).collect();
        let name_start = lower.iter().rposition(|&c| c == '/').map(|i| i + 1).unwrap_or(0);
        let mut idx = Vec::new();
        let mut in_name = 0u32;
        let mut ok = true;
        for w in &words {
            // the last occurrence: prefers the file name over folders
            let found = (0..=lower.len().saturating_sub(w.len())).rev().find(|&s| lower.get(s..s + w.len()) == Some(&w[..]));
            match found {
                Some(s) => {
                    if s >= name_start {
                        in_name += 1;
                    }
                    idx.extend((s..s + w.len()).map(|x| x as u32));
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            idx.sort_unstable();
            idx.dedup();
            hits.push((i, in_name, idx));
        }
    }
    let depth = |i: usize| paths[i].0.matches('/').count();
    hits.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| depth(a.0).cmp(&depth(b.0))).then_with(|| paths[a.0].0.len().cmp(&paths[b.0].0.len())));
    hits.truncate(limit);
    hits.into_iter().map(|(i, _, idx)| (i, idx)).collect()
}

/// The best `limit` fuzzy matches of `query`; without a query the first paths (shallow first).
pub fn rank(paths: &[(String, bool)], query: &str, limit: usize) -> Vec<(usize, Vec<u32>)> {
    if query.trim().is_empty() {
        return (0..paths.len().min(limit)).map(|i| (i, Vec::new())).collect();
    }
    let mut cfg = Config::DEFAULT;
    cfg.set_match_paths();
    let mut m = Matcher::new(cfg);
    let pat = Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart);
    let mut buf = Vec::new();
    let mut scored: Vec<(usize, u32)> = paths.iter().enumerate().filter_map(|(i, (p, _))| pat.score(Utf32Str::new(p, &mut buf), &mut m).map(|s| (i, s))).collect();
    // best score first; shorter paths win ties
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| paths[a.0].0.len().cmp(&paths[b.0].0.len())));
    scored.truncate(limit);
    scored
        .into_iter()
        .map(|(i, _)| {
            let mut idx = Vec::new();
            pat.indices(Utf32Str::new(&paths[i].0, &mut buf), &mut m, &mut idx);
            idx.sort_unstable();
            idx.dedup();
            (i, idx)
        })
        .collect()
}

fn walk(root: &Path, show_hidden: bool, generation: u64, stop: &AtomicBool, out: impl Fn(u64, Vec<(String, bool)>, bool)) {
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
            batch.push((child.to_string_lossy().into_owned(), is_dir));
            count += 1;
            if count >= MAX_ENTRIES {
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
        let paths: Vec<(String, bool)> = ["src/main.rs", "src/app.rs", "docs/manual.md", "Cargo.toml"].iter().map(|p| (p.to_string(), false)).collect();
        let hits = rank(&paths, "main", 10);
        assert_eq!(paths[hits[0].0].0, "src/main.rs");
        assert!(!hits[0].1.is_empty());
        assert!(rank(&paths, "zzz", 10).is_empty());
        assert_eq!(rank(&paths, "", 2).len(), 2);
    }

    #[test]
    fn text_rank() {
        let paths: Vec<(String, bool)> =
            ["build/x1mp3y.o", "music/song.mp3", "mp3/readme.txt", "deep/er/other.MP3", "m/p/3.txt"].iter().map(|p| (p.to_string(), false)).collect();
        let hits = rank_text(&paths, "mp3", 10);
        let names: Vec<&str> = hits.iter().map(|(i, _)| paths[*i].0.as_str()).collect();
        // contiguous only; names before folders; shallow first
        assert_eq!(names, vec!["build/x1mp3y.o", "music/song.mp3", "deep/er/other.MP3", "mp3/readme.txt"]);
        assert!(!names.contains(&"m/p/3.txt"));
        assert_eq!(hits[1].1, vec![11, 12, 13]);
        assert_eq!(rank_text(&paths, "song mp3", 10).len(), 1);
    }

    #[test]
    fn walks_breadth_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("a/b")).unwrap();
        std::fs::write(d.path().join("a/b/deep.txt"), "").unwrap();
        std::fs::write(d.path().join("top.txt"), "").unwrap();
        std::fs::create_dir_all(d.path().join(".git/objects")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Search::start(d.path().to_path_buf(), true, move |g, b, done| {
            tx.send((g, b, done)).unwrap();
        });
        while !s.done {
            let (_, b, done) = rx.recv().unwrap();
            s.add(b, done);
        }
        let names: Vec<&str> = s.paths.iter().map(|(p, _)| p.as_str()).collect();
        assert!(names.contains(&"a/b/deep.txt"));
        assert!(!names.iter().any(|n| n.starts_with(".git")));
        let top = names.iter().position(|n| *n == "top.txt").unwrap();
        let deep = names.iter().position(|n| *n == "a/b/deep.txt").unwrap();
        assert!(top < deep);
        s.input.set("deep");
        s.refresh();
        assert_eq!(s.focused().unwrap(), d.path().join("a/b/deep.txt"));
    }
}
