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

/// A path below the search's folder as text, parted by `/` on every system (patterns
/// and folder names typed in the search use `/`; Windows takes it as a separator too).
pub fn slashed(rel: &Path) -> String {
    let parts: Vec<_> = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    parts.join("/")
}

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
    /// The same, each bucket in four (see [`size_fine`]), for a finer histogram.
    pub fine: Vec<usize>,
}

pub const SIZE_BUCKETS: usize = 9;
/// The lower bound of each size bucket.
pub const SIZE_LABELS: [&str; SIZE_BUCKETS] = ["0", "100", "1k", "10k", "100k", "1M", "10M", "100M", "1G"];

/// Steps per size bucket: quarters of its factor of ten, from its lower bound ×1, ×1.78,
/// ×3.16 and ×5.62 (the first bucket, 0–100 B, as if it started at 10). One braille
/// dot row each: a row of the histogram filled top to bottom.
pub const FINE_STEPS: usize = 4;
pub const SIZE_FINE: usize = SIZE_BUCKETS * FINE_STEPS;

/// The fine size step of `bytes` (bucket × 4 + step).
pub fn size_fine(bytes: u64) -> usize {
    let b = size_bucket(bytes);
    let lower = if b == 0 { 10 } else { 10u64.saturating_pow(b as u32 + 1) };
    let step = [178u64, 316, 562].iter().take_while(|&&k| bytes as u128 * 100 >= lower as u128 * k as u128).count();
    b * FINE_STEPS + step
}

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
            sum.fine.resize(SIZE_FINE, 0);
            sum.fine[size_fine(*bytes)] += 1;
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

/// Folders never read (noise): by the drive index always, by the search unless the
/// config's `search_skip` says otherwise (this is its default).
pub(crate) const SKIP: [&str; 2] = [".git", "node_modules"];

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
    /// How the hits are ordered (Shift+S); None: best match first.
    pub sort: Option<crate::listing::SortKey>,
    /// Modification times of hits, read when sorting by date (by path index).
    mtimes: std::collections::HashMap<usize, std::time::SystemTime>,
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
    /// The query is one regular expression (any case).
    pub regex: bool,
    /// The regex doesn't compile (shown in the title).
    pub bad_regex: bool,
    /// What hides hits, and how many each hides: (as shown, count, from the config).
    /// The config's `search_hide` first, then the words after `|` in the query.
    pub hidden: Vec<(String, usize, bool)>,
    /// The config's `search_hide` for this search: (as written, as a pattern here).
    pub standing: Vec<(String, String)>,
    /// The list of what's hidden is open (under the hits).
    pub hidden_open: bool,
    /// Names never read in this search (the config's `search_skip`).
    skip: Vec<String>,
    /// Which of them it came across (shown in the hidden row, without counts).
    skipped: Arc<std::sync::Mutex<Vec<String>>>,
    matched_query: Option<(String, usize, bool, bool)>,
    matched_at: Instant,
    /// A matching pass under way.
    matching: Option<Matching>,
    /// How long one slice of it may take.
    slice: Duration,
    /// Text to look for inside the files (Tab switches to it).
    pub grep: crate::input::TextInput,
    /// Typing goes into `grep` instead of the name query.
    pub in_grep: bool,
    /// Files whose content matches `grep_for`: path index → (line number, the line).
    pub grep_hits: HashMap<usize, (u32, String)>,
    /// What the content scan looks for, and over which name query (empty: none).
    grep_for: (String, String, usize),
    pub grep_done: bool,
    /// A new scan started: the old hits stay shown until its first batch.
    grep_stale: bool,
    /// Identifies the content scan, so batches of an older one are ignored.
    pub grep_gen: u64,
    grep_stop: Arc<AtomicBool>,
    /// Paths from the drive's index (shown at once), by path → their index in `paths`,
    /// until the listing has checked them; and which of them the listing found.
    seed: HashMap<String, usize>,
    seen: Vec<bool>,
    /// Entries the listing reported (to tell whether it stopped at the limit).
    walked: usize,
    /// Items gone to the trash since listed (by index): never shown again.
    gone: std::collections::HashSet<usize>,
}

/// How long one slice of matching may take (then keys and drawing get a turn).
const SLICE: Duration = Duration::from_millis(6);

/// A matching pass, done in slices.
struct Matching {
    /// The query, how many paths, fuzzy, regex.
    key: (String, usize, bool, bool),
    scorer: Scorer,
    /// What hides hits, with how many each hid, and how it's shown.
    hide: Vec<regex::Regex>,
    entries: Vec<(String, String, bool)>,
    counts: Vec<usize>,
    hits: Vec<Score>,
    /// The next path to look at.
    next: usize,
    same_query: bool,
}

/// A file whose content matches: path index, line number (1-based), the line.
pub type GrepHit = (usize, u32, String);

/// Files bigger than this aren't searched inside.
const GREP_MAX_BYTES: u64 = 32 * 1024 * 1024;

static GENERATION: AtomicU64 = AtomicU64::new(0);

impl Search {
    /// List below `root` in a worker. `seed`: what the drive's index knows there, shown
    /// at once and checked by the listing (gone ones leave when it's done).
    pub fn start(root: PathBuf, show_hidden: bool, max: usize, skip: &[String], seed: Vec<Item>, out: impl Fn(u64, Vec<Item>, bool) + Send + 'static) -> Search {
        let generation = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        let stop = Arc::new(AtomicBool::new(false));
        let skip: Vec<String> = skip.iter().map(|w| w.trim_end_matches('/').to_string()).filter(|w| !w.is_empty()).collect();
        let skipped = Arc::new(std::sync::Mutex::new(Vec::new()));
        // the index never has .git and node_modules, but may have what's skipped here
        let seed: Vec<Item> = seed.into_iter().filter(|it| !it.0.split('/').any(|n| skip.iter().any(|w| w == n))).collect();
        let (r, st, sk, sd) = (root.clone(), stop.clone(), skip.clone(), skipped.clone());
        std::thread::Builder::new().name("search".into()).spawn(move || walk(&r, show_hidden, max, &sk, &sd, generation, &st, out)).expect("spawn search");
        Search {
            root,
            input: Default::default(),
            seen: vec![false; seed.len()],
            seed: seed.iter().enumerate().map(|(i, it)| (it.0.clone(), i)).collect(),
            walked: 0,
            gone: Default::default(),
            paths: seed,
            done: false,
            max,
            ranked: Vec::new(),
            hits: Vec::new(),
            ext_filter: None,
            size_filter: None,
            sort: None,
            mtimes: Default::default(),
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
            regex: false,
            bad_regex: false,
            hidden: Vec::new(),
            standing: Vec::new(),
            skip,
            skipped,
            hidden_open: false,
            matched_query: None,
            matched_at: Instant::now(),
            matching: None,
            slice: if cfg!(test) { Duration::MAX } else { SLICE },
            grep: Default::default(),
            in_grep: false,
            grep_hits: HashMap::new(),
            grep_for: Default::default(),
            grep_done: true,
            grep_stale: false,
            grep_gen: 0,
            grep_stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// The text being typed: the name query or the content query.
    pub fn typing(&mut self) -> &mut crate::input::TextInput {
        if self.in_grep { &mut self.grep } else { &mut self.input }
    }

    /// Content search wanted: something typed in its field.
    pub fn grepping(&self) -> bool {
        !self.grep.text().is_empty()
    }

    /// Start (or restart) the content scan when its text, the name query or the listing
    /// changed. The scan covers the files the name query matches.
    pub fn update_grep(&mut self, out: impl Fn(u64, Vec<GrepHit>, bool) + Send + 'static) {
        let want = (self.grep.text(), self.input.text(), if self.done { self.paths.len() } else { 0 });
        if want == self.grep_for {
            return;
        }
        self.grep_stop.store(true, Ordering::Relaxed);
        self.grep_for = want.clone();
        self.positions.clear();
        if want.0.is_empty() {
            self.grep_hits.clear();
            self.grep_done = true;
            self.apply_filters();
            return;
        }
        // the old hits stay until the new scan reports (no blank list while typing)
        self.grep_stale = true;
        self.grep_gen = GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        self.grep_stop = Arc::new(AtomicBool::new(false));
        self.grep_done = false;
        let files: Vec<(usize, PathBuf)> = self.ranked.iter().filter(|&&i| !self.paths[i].1).map(|&i| (i, self.root.join(&self.paths[i].0))).collect();
        let (g, stop, text) = (self.grep_gen, self.grep_stop.clone(), want.0);
        std::thread::Builder::new().name("grep".into()).spawn(move || grep_files(files, &text, g, &stop, out)).expect("spawn grep");
    }

    /// Batches of the content scan.
    pub fn add_grep(&mut self, batch: Vec<GrepHit>, done: bool) {
        if self.grep_stale {
            self.grep_stale = false;
            self.grep_hits.clear();
        }
        for (i, line, text) in batch {
            self.grep_hits.insert(i, (line, text));
        }
        self.grep_done = done;
        self.apply_filters();
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.grep_stop.store(true, Ordering::Relaxed);
    }

    pub fn add(&mut self, batch: Vec<Item>, done: bool) {
        self.walked += batch.len();
        if self.seed.is_empty() {
            self.paths.extend(batch);
        } else {
            for it in batch {
                match self.seed.get(&it.0) {
                    Some(&i) => {
                        self.seen[i] = true;
                        self.paths[i] = it;
                    }
                    None => self.paths.push(it),
                }
            }
        }
        self.done = done;
        if done && !self.seed.is_empty() {
            self.checked();
        }
    }

    /// Still showing paths from the index the listing hasn't confirmed yet.
    pub fn checking(&self) -> bool {
        !self.seed.is_empty()
    }

    /// The listing is done: paths from the index it didn't find are gone (unless it
    /// stopped at the limit, when they may just not have been reached).
    fn checked(&mut self) {
        let seen = std::mem::take(&mut self.seen);
        self.seed.clear();
        if self.walked >= self.max || seen.iter().all(|s| *s) {
            self.matched_query = None;
            return self.refresh();
        }
        let paths = std::mem::take(&mut self.paths);
        self.paths = paths.into_iter().enumerate().filter(|(i, _)| seen.get(*i).is_none_or(|s| *s)).map(|(_, it)| it).collect();
        // indices changed: everything keyed by them starts over
        self.ranked.clear();
        self.hits.clear();
        self.positions.clear();
        self.mtimes.clear();
        self.grep_hits.clear();
        self.grep_for = Default::default();
        self.matched_query = None;
        self.refresh();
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
                item.0 = slashed(rel);
            }
        }
        self.positions.clear();
        self.matched_query = None;
        self.refresh();
    }

    /// An operation finished: rows gone to the trash whose item is back (undone) show
    /// again.
    pub fn unremoved(&mut self) {
        let before = self.gone.len();
        let (root, paths) = (&self.root, &self.paths);
        self.gone.retain(|&i| paths.get(i).is_some_and(|p| !root.join(&p.0).exists()));
        if self.gone.len() != before {
            self.apply_filters();
        }
    }

    /// Items went to the trash (folders: with all inside): their rows go at once.
    pub fn removed(&mut self, gone: &[PathBuf]) {
        for (i, item) in self.paths.iter().enumerate() {
            let full = self.root.join(&item.0);
            if gone.iter().any(|g| full.starts_with(g)) {
                self.gone.insert(i);
            }
        }
        self.apply_filters();
    }

    pub fn refresh(&mut self) {
        let q = self.input.text();
        let key = (q.clone(), self.paths.len(), self.fuzzy, self.regex);
        // a pass under way for this query goes on (over what the listing added, too)
        if let Some(m) = &mut self.matching {
            if (&m.key.0, m.key.2, m.key.3) == (&q, self.fuzzy, self.regex) && self.paths.len() >= m.key.1 {
                m.key.1 = self.paths.len();
                return self.work();
            }
            self.matching = None;
        }
        if self.matched_query.as_ref() == Some(&key) {
            return;
        }
        let same_query = self.matched_query.as_ref().is_some_and(|(old, _, f, r)| *old == q && *f == self.fuzzy && *r == self.regex);
        if same_query && !self.done && self.matched_at.elapsed() < Duration::from_millis(300) {
            return;
        }
        self.matched_query = Some(key.clone());
        self.matched_at = Instant::now();
        self.bad_regex = false;
        // after `|`: what to hide (not in regex mode, where `|` means "or")
        let (q, hide) = if self.regex { (q.as_str(), Vec::new()) } else { split_query(&q) };
        let scorer = if self.fuzzy {
            Scorer::fuzzy(q)
        } else {
            match patterns(q, self.regex) {
                Some(Ok(res)) => Scorer::Patterns(res),
                Some(Err(_)) => {
                    self.bad_regex = true;
                    self.ranked = Vec::new();
                    self.positions.clear();
                    self.hidden.clear();
                    self.apply_filters();
                    return;
                }
                None => Scorer::text(q),
            }
        };
        // the config's first (not in regex mode either: its hits stay as typed)
        let mut entries: Vec<(String, String, bool)> = if self.regex { Vec::new() } else { self.standing.iter().map(|(w, p)| (w.clone(), p.clone(), true)).collect() };
        entries.extend(hide.iter().map(|w| (w.to_string(), w.to_string(), false)));
        let hide: Vec<regex::Regex> = entries.iter().map(|e| regex::RegexBuilder::new(&exclude_regex(&e.1)).case_insensitive(true).build().expect("escaped")).collect();
        let counts = vec![0; hide.len()];
        self.matching = Some(Matching { key, scorer, hide, entries, counts, hits: Vec::new(), next: 0, same_query });
        self.work();
    }

    /// Matching is under way (the hits shown are the last query's until it's done).
    pub fn matching(&self) -> bool {
        self.matching.is_some()
    }

    /// The next slice of the pass, a few milliseconds: keys aren't held up by a big
    /// list. Done: the hits are the new ones.
    fn work(&mut self) {
        let Some(m) = &mut self.matching else { return };
        let budget = self.slice;
        let t = Instant::now();
        while m.next < self.paths.len() {
            let end = (m.next + 4096).min(self.paths.len());
            for (i, it) in self.paths.iter().enumerate().take(end).skip(m.next) {
                let Some(sc) = m.scorer.score(i, it) else { continue };
                if !m.hide.is_empty() {
                    let s = subject(&it.0, it.1);
                    if let Some(k) = m.hide.iter().position(|r| r.is_match(&s)) {
                        m.counts[k] += 1;
                        continue;
                    }
                }
                m.hits.push(sc);
            }
            m.next = end;
            if t.elapsed() > budget {
                return;
            }
        }
        let Some(mut m) = self.matching.take() else { return };
        if !matches!(m.scorer, Scorer::All) {
            m.hits.sort_unstable();
        }
        self.ranked = m.hits.into_iter().map(|h| h.3 as usize).collect();
        self.matched_query = Some(m.key);
        self.positions.clear();
        self.hidden = m.entries.into_iter().zip(m.counts).map(|((w, _, standing), n)| (w, n, standing)).collect();
        self.apply_filters();
        if !m.same_query {
            self.cursor = 0;
            self.offset = 0;
        }
    }

    fn apply_filters(&mut self) {
        // with a content query: only files whose content matched
        let base: Vec<usize> = self.ranked.iter().copied().filter(|i| !self.gone.contains(i) && (!self.grepping() || self.grep_hits.contains_key(i))).collect();
        (self.hits, self.summary) = facet(&self.paths, &base, self.ext_filter.as_deref(), self.size_filter);
        self.sort_hits();
        self.cursor = self.cursor.min(self.hits.len().saturating_sub(1));
    }

    /// Shift+S: best match → name → date → size → extension → best match.
    pub fn next_sort(&mut self) {
        use crate::listing::SortKey;
        self.sort = match self.sort {
            None => Some(SortKey::Name),
            Some(SortKey::Extension) => None,
            Some(k) => Some(k.next()),
        };
        self.apply_filters();
        self.cursor = 0;
        self.offset = 0;
    }

    pub fn sort_label(&self) -> &'static str {
        self.sort.map_or("best match", |k| k.label())
    }

    fn sort_hits(&mut self) {
        use crate::listing::SortKey;
        let Some(key) = self.sort else { return };
        let paths = &self.paths;
        let name = |i: usize| {
            let p = &paths[i].0;
            p[p.rfind('/').map_or(0, |x| x + 1)..].to_lowercase()
        };
        match key {
            SortKey::Name => self.hits.sort_by_cached_key(|&i| (name(i), paths[i].0.clone())),
            SortKey::Size => self.hits.sort_by_key(|&i| (std::cmp::Reverse(paths[i].2), paths[i].0.clone())),
            SortKey::Extension => self.hits.sort_by_cached_key(|&i| {
                let n = name(i);
                let ext = n.rfind('.').filter(|&d| d > 0).map(|d| n[d + 1..].to_string()).unwrap_or_default();
                (ext, n)
            }),
            SortKey::Modified => {
                // read once per hit, newest first
                for &i in &self.hits {
                    if !self.mtimes.contains_key(&i)
                        && let Ok(t) = std::fs::symlink_metadata(self.root.join(&paths[i].0)).and_then(|m| m.modified())
                    {
                        self.mtimes.insert(i, t);
                    }
                }
                let m = &self.mtimes;
                self.hits.sort_by_key(|i| std::cmp::Reverse(m.get(i).copied()));
            }
        }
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

    /// The config's `search_hide` for this search (see [`standing_pattern`]).
    pub fn set_standing(&mut self, list: &[String], home: Option<&Path>) {
        self.standing = list.iter().filter_map(|w| standing_pattern(w, &self.root, home).map(|p| (w.clone(), p))).collect();
        self.matched_query = None;
        self.refresh();
    }

    /// The names of `search_skip` this search came across (never read), in the config's
    /// order.
    pub fn skipped(&self) -> Vec<String> {
        let seen = self.skipped.lock().expect("not poisoned");
        self.skip.iter().filter(|w| seen.contains(w)).cloned().collect()
    }

    /// The names never read (to list again with the same).
    pub fn skip(&self) -> &[String] {
        &self.skip
    }

    /// How many hits are hidden in all.
    pub fn hidden_total(&self) -> usize {
        self.hidden.iter().map(|h| h.1).sum()
    }

    /// Shows again what the `k`-th word after `|` hid: the word leaves the query (and
    /// the `|` with the last one).
    pub fn unhide(&mut self, k: usize) {
        // one of the config's: shown for this search only
        if k < self.standing.len() {
            self.standing.remove(k);
            self.matched_query = None;
            self.refresh();
            return;
        }
        let k = k - self.standing.len();
        let text = self.input.text();
        let (inc, hide) = split_query(&text);
        let rest: Vec<&str> = hide.iter().enumerate().filter(|(i, _)| *i != k).map(|(_, w)| *w).collect();
        let q = if rest.is_empty() { inc.trim_end().to_string() } else { format!("{} | {}", inc.trim_end(), rest.join(" ")).trim_start().to_string() };
        self.input.set(&q);
        self.refresh();
    }

    pub fn focused(&self) -> Option<PathBuf> {
        self.hits.get(self.cursor).map(|i| self.root.join(&self.paths[*i].0))
    }

    /// The matched character positions in path `i` (for underlining).
    pub fn positions(&mut self, i: usize) -> &[u32] {
        let q = self.input.text();
        let (fuzzy, regex) = (self.fuzzy, self.regex);
        let (path, is_dir) = (&self.paths[i].0, self.paths[i].1);
        let q = if regex { q } else { split_query(&q).0.to_string() };
        self.positions.entry(i).or_insert_with(|| {
            if fuzzy {
                return fuzzy_positions(path, &q);
            }
            match patterns(&q, regex) {
                Some(Ok(res)) => pattern_positions(&subject(path, is_dir), &res),
                Some(Err(_)) => Vec::new(),
                None => text_positions(path, &q),
            }
        })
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
/// How well a path matches, as a key that sorts best first: (fewer words in the name
/// last, depth, length, index).
type Score = (u32, u32, u32, u32);

/// A query made ready for scoring paths one by one (so a big list can be gone through
/// in slices).
pub enum Scorer {
    All,
    Text { words: Vec<String>, ascii: bool, wchars: Vec<Vec<char>> },
    Patterns(Vec<regex::Regex>),
    Fuzzy { m: Box<Matcher>, pat: Pattern, buf: Vec<char> },
}

impl Scorer {
    pub fn text(query: &str) -> Scorer {
        let words: Vec<String> = query.split_whitespace().map(|w| w.to_lowercase()).collect();
        if words.is_empty() {
            return Scorer::All;
        }
        let ascii = words.iter().all(|w| w.is_ascii());
        let wchars = words.iter().map(|w| w.chars().collect()).collect();
        Scorer::Text { words, ascii, wchars }
    }

    pub fn fuzzy(query: &str) -> Scorer {
        if query.trim().is_empty() {
            return Scorer::All;
        }
        let mut cfg = Config::DEFAULT;
        cfg.set_match_paths();
        Scorer::Fuzzy { m: Box::new(Matcher::new(cfg)), pat: Pattern::parse(query, CaseMatching::Ignore, Normalization::Smart), buf: Vec::new() }
    }

    pub fn score(&mut self, i: usize, item: &Item) -> Option<Score> {
        let (p, is_dir, _) = item;
        match self {
            Scorer::All => Some((0, 0, 0, i as u32)),
            Scorer::Text { words, ascii, wchars } => text_score(p, words, *ascii, wchars).map(|in_name| {
                let depth = p.bytes().filter(|&c| c == b'/').count() as u32;
                (u32::MAX - in_name, depth, p.len() as u32, i as u32)
            }),
            Scorer::Patterns(res) => {
                let name_start = p.rfind('/').map_or(0, |x| x + 1);
                let s = subject(p, *is_dir);
                let mut in_name = 0;
                for re in res.iter() {
                    // the last match counts (the file name is at the end)
                    in_name += u32::from(match_start(re, &s)? >= name_start);
                }
                let depth = p.bytes().filter(|&c| c == b'/').count() as u32;
                Some((u32::MAX - in_name, depth, p.len() as u32, i as u32))
            }
            // best score first; shorter paths win ties
            Scorer::Fuzzy { m, pat, buf } => pat.score(Utf32Str::new(p, buf), m).map(|sc| (u32::MAX - sc, p.len() as u32, 0, i as u32)),
        }
    }
}

/// Every path scored and sorted best first.
#[cfg(test)]
fn rank_all(paths: &[Item], mut sc: Scorer) -> Vec<usize> {
    if matches!(sc, Scorer::All) {
        return (0..paths.len()).collect();
    }
    let mut hits: Vec<Score> = paths.iter().enumerate().filter_map(|(i, it)| sc.score(i, it)).collect();
    hits.sort_unstable();
    hits.into_iter().map(|h| h.3 as usize).collect()
}

#[cfg(test)]
pub fn rank_text(paths: &[Item], query: &str) -> Vec<usize> {
    rank_all(paths, Scorer::text(query))
}

/// How many of the words are in the file name; None when one is missing.
fn text_score(p: &str, words: &[String], ascii: bool, wchars: &[Vec<char>]) -> Option<u32> {
    {
        let in_name = if ascii {
            // fast path: bytes, no allocation
            let b = p.as_bytes();
            let name_start = b.iter().rposition(|&c| c == b'/').map(|x| x + 1).unwrap_or(0);
            let mut n = 0;
            let mut ok = true;
            for w in words {
                match rfind_ascii(b, w.as_bytes()) {
                    Some(s) => n += u32::from(s >= name_start),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                return None;
            }
            n
        } else {
            let lower = lower_chars(p);
            let name_start = lower.iter().rposition(|&c| c == '/').map(|x| x + 1).unwrap_or(0);
            text_match(&lower, wchars)?.iter().filter(|&&s| s >= name_start).count() as u32
        };
        Some(in_name)
    }
}

/// A word that is a pattern (gitignore style), not plain text.
fn is_pattern(w: &str) -> bool {
    w.contains(['*', '?']) || w.starts_with('/') || w.ends_with('/')
}

/// What patterns are matched against: the path, with a `/` at the end for a folder
/// (so `build/` matches folders only, as in gitignore).
pub fn subject(path: &str, is_dir: bool) -> std::borrow::Cow<'_, str> {
    if is_dir { format!("{path}/").into() } else { path.into() }
}

/// The query, and the words after its first `|`: what to hide (Total Commander's
/// `*.obj | bin/ obj/`).
pub fn split_query(q: &str) -> (&str, Vec<&str>) {
    match q.split_once('|') {
        Some((inc, hide)) => (inc.trim_end(), hide.split_whitespace().collect()),
        None => (q, Vec::new()),
    }
}

/// An entry of the config's `search_hide` as a pattern for a search below `root`: a
/// name pattern (`obj/`) as it is; a place on disk (`~/.claude/`, `/mnt/x/`, `C:\x\`) as a path
/// from `root`, anchored. None when the place isn't below `root` (nothing to hide), or is
/// `root` itself or holds it (searching in there is on purpose).
pub fn standing_pattern(w: &str, root: &Path, home: Option<&Path>) -> Option<String> {
    let abs = if let Some(rest) = w.strip_prefix("~/") {
        home?.join(rest)
    } else if w.starts_with('/') || Path::new(w).is_absolute() {
        // (on Windows also C:\… and C:/…)
        PathBuf::from(w)
    } else {
        return Some(w.to_string());
    };
    let rel = abs.strip_prefix(root).ok()?;
    if rel.as_os_str().is_empty() {
        return None;
    }
    let folder = w.ends_with('/') || (cfg!(windows) && w.ends_with('\\'));
    Some(format!("/{}{}", slashed(rel), if folder { "/" } else { "" }))
}

/// What a word after `|` hides, as a regex on [`subject`]: a gitignore pattern (here a
/// plain word is one too: `build` is anything named build) matching the path or a folder
/// it is in, so a hidden folder takes everything below it.
pub fn exclude_regex(w: &str) -> String {
    let (start, body) = glob_body(w);
    // `build/` ends at a folder already; otherwise the name ends there
    let end = if w.ends_with('/') { "" } else { "(?:/|$)" };
    format!("{start}(?:{body}){end}")
}

/// A pattern's start anchor and its body as regex (see [`glob_regex`]).
fn glob_body(w: &str) -> (&'static str, String) {
    let (anchored, body) = match w.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, w),
    };
    let mut p = String::new();
    let mut rest = body;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("**/") {
            p.push_str("(?:.*/)?");
            rest = r;
        } else if let Some(r) = rest.strip_prefix("**") {
            p.push_str(".*");
            rest = r;
        } else {
            let c = rest.chars().next().expect("not empty");
            match c {
                '*' => p.push_str("[^/]*"),
                '?' => p.push_str("[^/]"),
                c => p.push_str(&regex::escape(&c.to_string())),
            }
            rest = &rest[c.len_utf8()..];
        }
    }
    (if anchored { "^" } else { "(?:^|/)" }, p)
}

/// A gitignore-style pattern as a regex (the part to mark in the group `m`):
/// - no `/`: a whole name at any depth (`*.obj`, `pro*t`);
/// - a trailing `/`: folders only (`build/`);
/// - a leading `/`: right below the search folder (`/src/*.rs`);
/// - a `/` inside: the end of the path, name by name, at any depth (`assets*/*.obj`;
///   gitignore would anchor it at the top, a search looks anywhere below);
/// - `*`: any characters within a name, `?`: one, `**`: any number of folders.
pub fn glob_regex(w: &str) -> String {
    let (start, body) = glob_body(w);
    format!("{start}(?P<m>{body})$")
}

/// The query as regular expressions, when it needs them: in regex mode the whole query
/// is one; otherwise words with `*` or `?`, or starting or ending with `/`, are
/// patterns ([`glob_regex`]) and the other words plain text (anywhere in the path).
/// None: plain text only (the fast path).
pub fn patterns(query: &str, regex: bool) -> Option<Result<Vec<regex::Regex>, regex::Error>> {
    let build = |p: &str| regex::RegexBuilder::new(p).case_insensitive(true).build();
    if regex {
        let q = query.trim();
        return if q.is_empty() { None } else { Some(build(q).map(|r| vec![r])) };
    }
    if !query.split_whitespace().any(is_pattern) {
        return None;
    }
    let words = query.split_whitespace().map(|w| if is_pattern(w) { build(&glob_regex(w)) } else { build(&format!("(?P<m>{})", regex::escape(w))) });
    Some(words.collect())
}

/// Where a pattern matched last in `s`, fast (no groups): a pattern's match may begin
/// with the `/` before the name, which isn't part of what it marks.
fn match_start(re: &regex::Regex, s: &str) -> Option<usize> {
    let m = re.find_iter(s).last()?;
    let slash = m.as_str().starts_with('/') && re.capture_names().any(|n| n == Some("m"));
    Some(m.start() + usize::from(slash))
}

/// Where a pattern matched last in `s`: its marked part (group `m`), else all of it.
fn last_match(re: &regex::Regex, s: &str) -> Option<std::ops::Range<usize>> {
    let caps = re.captures_iter(s).last()?;
    let m = caps.name("m").or_else(|| caps.get(0))?;
    Some(m.range())
}

/// Paths every pattern matches; hits in the file name first, then shallower and shorter.
#[cfg(test)]
pub fn rank_patterns(paths: &[Item], res: &[regex::Regex]) -> Vec<usize> {
    rank_all(paths, Scorer::Patterns(res.to_vec()))
}

/// The characters of `path` the patterns matched (the last match of each).
pub fn pattern_positions(path: &str, res: &[regex::Regex]) -> Vec<u32> {
    let mut idx: Vec<u32> = Vec::new();
    // a folder's trailing `/` (see `subject`) isn't shown
    let shown = path.trim_end_matches('/').chars().count() as u32;
    for re in res {
        if let Some(m) = last_match(re, path) {
            let start = path[..m.start].chars().count();
            idx.extend((start..start + path[m].chars().count()).map(|x| x as u32).filter(|&x| x < shown));
        }
    }
    idx.sort_unstable();
    idx.dedup();
    idx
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
#[cfg(test)]
pub fn rank(paths: &[Item], query: &str) -> Vec<usize> {
    rank_all(paths, Scorer::fuzzy(query))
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

#[allow(clippy::too_many_arguments)]
fn walk(root: &Path, show_hidden: bool, max: usize, skip: &[String], skipped: &std::sync::Mutex<Vec<String>>, generation: u64, stop: &AtomicBool, out: impl Fn(u64, Vec<Item>, bool)) {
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
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            if skip.contains(&name) {
                let mut s = skipped.lock().expect("not poisoned");
                if !s.contains(&name) {
                    s.push(name);
                }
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
            batch.push((slashed(&child), is_dir, size));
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

/// Look for `text` (any case) inside `files`, on all cores; report matches in batches.
fn grep_files(files: Vec<(usize, PathBuf)>, text: &str, generation: u64, stop: &AtomicBool, out: impl Fn(u64, Vec<GrepHit>, bool) + Send) {
    let Ok(re) = regex::bytes::RegexBuilder::new(&regex::escape(text)).case_insensitive(true).build() else {
        out(generation, Vec::new(), true);
        return;
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(16);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<GrepHit>();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            let (tx, re, next, files) = (tx.clone(), &re, &next, &files);
            sc.spawn(move || {
                loop {
                    let k = next.fetch_add(1, Ordering::Relaxed);
                    if k >= files.len() || stop.load(Ordering::Relaxed) {
                        break;
                    }
                    let (i, path) = &files[k];
                    if let Some((line, text)) = grep_file(path, re) {
                        let _ = tx.send((*i, line, text));
                    }
                }
            });
        }
        drop(tx);
        // batches every 100 ms, so the list fills while it runs
        let mut batch = Vec::new();
        let mut sent = Instant::now();
        while let Ok(h) = rx.recv() {
            batch.push(h);
            if sent.elapsed() > Duration::from_millis(100) {
                out(generation, std::mem::take(&mut batch), false);
                sent = Instant::now();
            }
        }
        if !stop.load(Ordering::Relaxed) {
            out(generation, batch, true);
        }
    });
}

/// The first line of a text file that matches: (line number, the line, trimmed).
fn grep_file(path: &Path, re: &regex::bytes::Regex) -> Option<(u32, String)> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > GREP_MAX_BYTES {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    // binary files: skipped
    if data[..data.len().min(8192)].contains(&0) {
        return None;
    }
    let m = re.find(&data)?;
    let start = data[..m.start()].iter().rposition(|&b| b == b'\n').map_or(0, |p| p + 1);
    let end = data[m.start()..].iter().position(|&b| b == b'\n').map_or(data.len(), |p| m.start() + p);
    let line = data[..m.start()].iter().filter(|&&b| b == b'\n').count() as u32 + 1;
    let text: String = String::from_utf8_lossy(&data[start..end]).trim().chars().take(300).collect();
    Some((line, text))
}

#[cfg(test)]
mod tests {
    fn skip_default() -> Vec<String> {
        super::SKIP.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn wildcards_and_regex() {
        let paths: Vec<super::Item> = ["Editor/ProjectXml.cs", "Editor/Project.cs", "Core/readme.md", "Editor/project/notes.txt"].iter().map(|p| (p.to_string(), false, 0)).collect();
        let names = |v: Vec<usize>| v.into_iter().map(|i| paths[i].0.clone()).collect::<Vec<_>>();
        // wildcards in text mode: a whole name
        let res = super::patterns("project*.cs", false).unwrap().unwrap();
        assert_eq!(names(super::rank_patterns(&paths, &res)), vec!["Editor/Project.cs", "Editor/ProjectXml.cs"]);
        let res = super::patterns("proj?ct.cs", false).unwrap().unwrap();
        assert_eq!(names(super::rank_patterns(&paths, &res)), vec!["Editor/Project.cs"]);
        assert!(names(super::rank_patterns(&paths, &super::patterns("pro*t", false).unwrap().unwrap())).is_empty(), "a name starting with pro, ending in t: none");
        // no wildcard: the plain text path
        assert!(super::patterns("project", false).is_none());
        // regex mode
        let res = super::patterns(r"project.*\.cs$", true).unwrap().unwrap();
        assert_eq!(names(super::rank_patterns(&paths, &res)).len(), 2);
        assert!(super::patterns("(", true).unwrap().is_err());
        assert_eq!(super::pattern_positions("Editor/Project.cs", &super::patterns("pro*.cs", false).unwrap().unwrap()), (7..17).collect::<Vec<u32>>());
    }

    #[test]
    fn config_entries_for_a_search() {
        use std::path::Path;
        let home = Path::new("/home/me");
        let root = Path::new("/home/me");
        assert_eq!(super::standing_pattern("obj/", root, Some(home)).as_deref(), Some("obj/"));
        assert_eq!(super::standing_pattern("~/.claude/", root, Some(home)).as_deref(), Some("/.claude/"));
        assert_eq!(super::standing_pattern("~/.claude/", Path::new("/home/me/Documents"), Some(home)), None, "not below the search");
        assert_eq!(super::standing_pattern("~/.claude/", Path::new("/home/me/.claude/projects"), Some(home)), None, "searching in there");
        assert_eq!(super::standing_pattern("/mnt/data/cache/", Path::new("/mnt"), Some(home)).as_deref(), Some("/data/cache/"));
        #[cfg(windows)]
        {
            assert_eq!(super::standing_pattern("C:\\data\\cache\\", Path::new("C:\\data"), None).as_deref(), Some("/cache/"));
            assert_eq!(super::standing_pattern("C:/data/cache/", Path::new("C:\\data"), None).as_deref(), Some("/cache/"));
        }
    }

    #[test]
    fn what_words_after_the_bar_hide() {
        assert_eq!(super::split_query("*.obj | build/ bin"), ("*.obj", vec!["build/", "bin"]));
        assert_eq!(super::split_query("no bar"), ("no bar", vec![]));
        let hides = |w: &str, p: &str, d: bool| regex::RegexBuilder::new(&super::exclude_regex(w)).case_insensitive(true).build().unwrap().is_match(&super::subject(p, d));
        // a folder and all below it
        assert!(hides("build/", "src/build", true) && hides("build/", "src/build/x/out.obj", false));
        assert!(!hides("build/", "src/build", false), "build/ is folders only");
        assert!(!hides("build/", "src/builder/x.obj", false));
        // a plain word is a name, as in gitignore: files and folders called so
        assert!(hides("bin", "a/bin", false) && hides("bin", "a/bin/x.dll", false) && !hides("bin", "a/binary.txt", false));
        // anchored, and wildcards
        assert!(hides("/out/", "out/x", false) && !hides("/out/", "src/out/x", false));
        assert!(hides("*.tmp", "a/b/c.TMP", false));
    }

    #[test]
    fn commander_and_gitignore_patterns() {
        let paths: Vec<super::Item> = [
            ("model.obj", false),
            ("assets/tree.obj", false),
            ("assets2/deep/rock.obj", false),
            ("textures.obj.bak/notes.txt", false),
            ("src/build", true),
            ("build", true),
            ("build/out.obj", false),
            ("docs/build.md", false),
        ]
        .iter()
        .map(|(p, d)| (p.to_string(), *d, 0))
        .collect();
        let find = |q: &str| -> Vec<String> {
            let res = super::patterns(q, false).unwrap().unwrap();
            let mut v: Vec<String> = super::rank_patterns(&paths, &res).into_iter().map(|i| paths[i].0.clone()).collect();
            v.sort();
            v
        };
        // a name at any depth, not "contains"
        assert_eq!(find("*.obj"), ["assets/tree.obj", "assets2/deep/rock.obj", "build/out.obj", "model.obj"]);
        // a file in a folder, at any depth
        assert_eq!(find("assets*/*.obj"), ["assets/tree.obj"]);
        // ** crosses folders (none too)
        assert_eq!(find("assets*/**/*.obj"), ["assets/tree.obj", "assets2/deep/rock.obj"]);
        // a leading / anchors at the search folder
        assert_eq!(find("/*.obj"), ["model.obj"]);
        // a trailing / is folders only
        assert_eq!(find("build/"), ["build", "src/build"]);
        assert_eq!(find("/build/"), ["build"]);
        // plain words beside a pattern stay "contains"
        assert_eq!(find("*.obj tree"), ["assets/tree.obj"]);
        // marks: the name, not the anchoring slash; a folder's trailing / isn't marked
        let res = super::patterns("*.obj", false).unwrap().unwrap();
        assert_eq!(super::pattern_positions("assets/tree.obj", &res), (7..15).collect::<Vec<u32>>());
        let res = super::patterns("build/", false).unwrap().unwrap();
        assert_eq!(super::pattern_positions(&super::subject("src/build", true), &res), (4..9).collect::<Vec<u32>>());
    }

    #[test]
    fn grep_finds_lines() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "one\ntwo Needle here\nthree").unwrap();
        std::fs::write(d.path().join("b.bin"), b"needle\0binary").unwrap();
        std::fs::write(d.path().join("c.txt"), "nothing").unwrap();
        let files = vec![(0, d.path().join("a.txt")), (1, d.path().join("b.bin")), (2, d.path().join("c.txt"))];
        let found = std::sync::Mutex::new(Vec::new());
        super::grep_files(files, "needle", 1, &std::sync::atomic::AtomicBool::new(false), |_, b, _| found.lock().unwrap().extend(b));
        let found = found.into_inner().unwrap();
        assert_eq!(found, vec![(0, 2, "two Needle here".to_string())], "text files only, any case");
    }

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
        let mut s = Search::start(d.path().to_path_buf(), true, 1000, &skip_default(), Vec::new(), move |g, b, done| {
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
    fn a_big_list_is_matched_in_slices_and_keys_go_on() {
        let d = tempfile::tempdir().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        // a list from the index alone: 20 000 paths, no listing needed for the test
        let seed: Vec<Item> = (0..20_000).map(|i| (format!("dir{}/photo-{i:05}.jpg", i % 50), false, i as u64)).collect();
        let mut s = Search::start(d.path().to_path_buf(), true, 100_000, &skip_default(), seed.clone(), move |g, b, done| {
            let _ = tx.send((g, b, done));
        });
        s.slice = Duration::ZERO;
        s.input.set("photo-1");
        s.refresh();
        assert!(s.matching(), "one slice, not all of it");
        // a key meanwhile: the pass starts again for the new query
        s.input.set("photo-12");
        let mut rounds = 0;
        while {
            s.refresh();
            s.matching()
        } {
            rounds += 1;
        }
        assert!(rounds >= 3, "{rounds} slices");
        assert_eq!(s.ranked, rank_text(&s.paths, "photo-12"), "the same as all at once");
        drop(rx);
    }

    #[test]
    fn a_search_from_the_index_shows_at_once_and_is_corrected() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("a")).unwrap();
        std::fs::write(d.path().join("a/kept.jpg"), "1234").unwrap();
        std::fs::write(d.path().join("new.jpg"), "").unwrap();
        // the index knows a/kept.jpg (with an old size) and a file deleted since
        let seed: Vec<Item> = vec![("a".into(), true, 0), ("a/kept.jpg".into(), false, 1), ("gone.jpg".into(), false, 9)];
        let (tx, rx) = std::sync::mpsc::channel();
        let mut s = Search::start(d.path().to_path_buf(), true, 1000, &skip_default(), seed, move |g, b, done| {
            tx.send((g, b, done)).unwrap();
        });
        // before the listing reports: the index's paths, searchable
        assert!(s.checking());
        s.input.set("gone");
        s.refresh();
        assert_eq!(s.focused().unwrap(), d.path().join("gone.jpg"));
        while !s.done {
            let (_, b, done) = rx.recv().unwrap();
            s.add(b, done);
        }
        assert!(!s.checking());
        let mut names: Vec<(&str, u64)> = s.paths.iter().map(|(p, _, b)| (p.as_str(), *b)).collect();
        names.sort();
        assert_eq!(names, vec![("a", 0), ("a/kept.jpg", 4), ("new.jpg", 0)], "gone left, new came, kept once with its size");
        assert!(s.focused().is_none(), "the gone file no longer matches");
    }

    #[test]
    fn summary_of_matches() {
        assert_eq!(size_bucket(0), 0);
        assert_eq!(size_bucket(99), 0);
        assert_eq!(size_bucket(100), 1);
        assert_eq!(size_bucket(12_345), 3);
        assert_eq!(size_bucket(5_000_000_000), SIZE_BUCKETS - 1);
        // four steps per bucket: ×1, ×1.78, ×3.16, ×5.62 of its lower bound
        assert_eq!([size_fine(5), size_fine(20), size_fine(40), size_fine(99)], [0, 1, 2, 3]);
        assert_eq!([size_fine(1000), size_fine(1780), size_fine(3160), size_fine(5620), size_fine(9999)], [8, 9, 10, 11, 11]);
        assert_eq!(size_fine(u64::MAX), SIZE_FINE - 1);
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
        let mut s = Search::start(d.path().to_path_buf(), true, 5, &skip_default(), Vec::new(), move |g, b, done| {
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
        for q in ["*.txt", "sub3*/*-19??.txt", "/dir1/**/*.txt name", "*-1999.txt"] {
            let res = patterns(q, false).unwrap().unwrap();
            let t = Instant::now();
            let n = rank_patterns(&paths, &res).len();
            println!("pattern {q:>18}: {n:>8} hits in {:?}", t.elapsed());
        }
    }
}
