//! `/`: find files below the shown folder by name (fuzzy).
//!
//! A background thread lists everything below the folder, breadth first, and sends
//! the paths in batches; the UI matches the query against what has arrived so far.
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
    pub cursor: usize,
    pub offset: usize,
    /// Identifies the running listing; a new search cancels the old one.
    pub generation: u64,
    matched_query: Option<(String, usize)>,
}

static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Search {
    pub fn start(root: PathBuf, show_hidden: bool, out: impl Fn(u64, Vec<(String, bool)>, bool) + Send + 'static) -> Search {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let r = root.clone();
        std::thread::Builder::new().name("search".into()).spawn(move || walk(&r, show_hidden, generation, out)).expect("spawn search");
        Search {
            root,
            input: Default::default(),
            paths: Vec::new(),
            done: false,
            hits: Vec::new(),
            cursor: 0,
            offset: 0,
            generation,
            matched_query: None,
        }
    }

    pub fn cancel(&self) {
        GENERATION.fetch_add(1, Ordering::Relaxed);
    }

    pub fn add(&mut self, batch: Vec<(String, bool)>, done: bool) {
        self.paths.extend(batch);
        self.done = done;
    }

    /// Match the query again if it or the paths changed.
    pub fn refresh(&mut self) {
        let q = self.input.text();
        if self.matched_query.as_ref() == Some(&(q.clone(), self.paths.len())) {
            return;
        }
        let same_query = self.matched_query.as_ref().is_some_and(|(old, _)| *old == q);
        self.matched_query = Some((q.clone(), self.paths.len()));
        self.hits = rank(&self.paths, &q, 1000);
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

/// The best `limit` matches of `query`; without a query the first paths (shallow first).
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

fn walk(root: &Path, show_hidden: bool, generation: u64, out: impl Fn(u64, Vec<(String, bool)>, bool)) {
    let mut queue = VecDeque::from([PathBuf::new()]);
    let mut batch = Vec::new();
    let mut count = 0;
    let mut last_send = std::time::Instant::now();
    while let Some(rel) = queue.pop_front() {
        if GENERATION.load(Ordering::Relaxed) != generation {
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
