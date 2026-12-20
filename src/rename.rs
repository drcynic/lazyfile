//! Renaming many files at once (Figma style).
//!
//! *Match* (optional) picks the text to replace; empty means the whole name.
//! *Rename to* may contain tokens: `$&` the current name, `$n` a number counting up,
//! `$N` counting down; `$nnn` / `$NNN` pad the number to three digits; `$T` when the
//! photo or video was taken, in the *Date* format (see [`crate::taken`]); with regex,
//! `$1`, `$2`… the match's groups. A new name comes out in pieces ([`Seg`]) so the
//! dialog can color where each part came from.
//! With "keep extension" (the default) all of this applies to the name without its
//! extension, and the extension is put back.
//! `$P` is where it was taken (see [`crate::places`]), in the *Place* format; without a
//! position it's left out, with the space around it.
//! With `$T` or `$P`, names that would collide get ` (2)`, ` (3)`…: photos taken in the
//! same second or place are common.
use crate::input::TextInput;
use crate::taken::Taken;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

/// A whole rename setup: what's remembered of a rename that ran, and what `↑`/`↓` in
/// "Rename to" brings back.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Setup {
    pub find: String,
    pub to: String,
    pub start: String,
    pub date: String,
    pub place: String,
    pub regex: bool,
    pub keep_ext: bool,
    /// Letters with accents written plain (`Kraków` → `Krakow`).
    pub plain: bool,
    /// Match ignores upper and lower case (`dsc` matches `DSC`).
    pub ignore_case: bool,
}

impl Default for Setup {
    fn default() -> Setup {
        Setup { find: String::new(), to: "$&".into(), start: "1".into(), date: crate::taken::DEFAULT_FORMAT.into(), place: "city".into(), regex: false, keep_ext: true, plain: false, ignore_case: true }
    }
}

/// `s` with its accented Latin letters written plain: `Kraków` → `Krakow`, `Straße` →
/// `Strasse`. Other characters stay as they are.
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match plain_char(c) {
            Some(p) => out.push_str(p),
            None => out.push(c),
        }
    }
    out
}

/// (Made from Unicode's decompositions of U+00C0–U+024F, plus the letters without one.)
fn plain_char(c: char) -> Option<&'static str> {
    if c.is_ascii() {
        return None;
    }
    Some(match c {
        'À' | 'Á' | 'Â' | 'Ã' | 'Ä' | 'Å' | 'Ā' | 'Ă' | 'Ą' | 'Ǎ' | 'Ǟ' | 'Ǡ' | 'Ǻ' | 'Ȁ' | 'Ȃ' | 'Ȧ' => "A",
        'Æ' => "AE",
        'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => "C",
        'Ď' | 'Ð' | 'Đ' => "D",
        'È' | 'É' | 'Ê' | 'Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' | 'Ȅ' | 'Ȇ' | 'Ȩ' => "E",
        'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' | 'Ǧ' | 'Ǵ' => "G",
        'Ĥ' | 'Ȟ' | 'Ħ' => "H",
        'Ì' | 'Í' | 'Î' | 'Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' | 'Ǐ' | 'Ȉ' | 'Ȋ' => "I",
        'Ĵ' => "J",
        'Ķ' | 'Ǩ' => "K",
        'Ĺ' | 'Ļ' | 'Ľ' | 'Ł' | 'Ŀ' => "L",
        'Ñ' | 'Ń' | 'Ņ' | 'Ň' | 'Ǹ' => "N",
        'Ò' | 'Ó' | 'Ô' | 'Õ' | 'Ö' | 'Ō' | 'Ŏ' | 'Ő' | 'Ơ' | 'Ǒ' | 'Ǫ' | 'Ǭ' | 'Ȍ' | 'Ȏ' | 'Ȫ' | 'Ȭ' | 'Ȯ' | 'Ȱ' | 'Ø' => "O",
        'Œ' => "OE",
        'Ŕ' | 'Ŗ' | 'Ř' | 'Ȑ' | 'Ȓ' => "R",
        'Ś' | 'Ŝ' | 'Ş' | 'Š' | 'Ș' => "S",
        'ẞ' => "SS",
        'Ţ' | 'Ť' | 'Ț' | 'Ŧ' => "T",
        'Þ' => "Th",
        'Ù' | 'Ú' | 'Û' | 'Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' | 'Ư' | 'Ǔ' | 'Ǖ' | 'Ǘ' | 'Ǚ' | 'Ǜ' | 'Ȕ' | 'Ȗ' => "U",
        'Ŵ' => "W",
        'Ý' | 'Ŷ' | 'Ÿ' | 'Ȳ' => "Y",
        'Ź' | 'Ż' | 'Ž' => "Z",
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ǟ' | 'ǡ' | 'ǻ' | 'ȁ' | 'ȃ' | 'ȧ' => "a",
        'æ' => "ae",
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
        'ď' | 'ð' | 'đ' => "d",
        'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ȅ' | 'ȇ' | 'ȩ' => "e",
        'ƒ' => "f",
        'ĝ' | 'ğ' | 'ġ' | 'ģ' | 'ǧ' | 'ǵ' => "g",
        'ĥ' | 'ȟ' | 'ħ' => "h",
        'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ǐ' | 'ȉ' | 'ȋ' | 'ı' => "i",
        'ĵ' | 'ǰ' => "j",
        'ķ' | 'ǩ' => "k",
        'ĺ' | 'ļ' | 'ľ' | 'ł' | 'ŀ' => "l",
        'ñ' | 'ń' | 'ņ' | 'ň' | 'ǹ' => "n",
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ǒ' | 'ǫ' | 'ǭ' | 'ȍ' | 'ȏ' | 'ȫ' | 'ȭ' | 'ȯ' | 'ȱ' | 'ø' => "o",
        'œ' => "oe",
        'ŕ' | 'ŗ' | 'ř' | 'ȑ' | 'ȓ' => "r",
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => "s",
        'ß' => "ss",
        'ţ' | 'ť' | 'ț' | 'ŧ' => "t",
        'þ' => "th",
        'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ǔ' | 'ǖ' | 'ǘ' | 'ǚ' | 'ǜ' | 'ȕ' | 'ȗ' => "u",
        'ŵ' => "w",
        'ý' | 'ÿ' | 'ŷ' | 'ȳ' => "y",
        'ź' | 'ż' | 'ž' => "z",
        _ => return None,
    })
}

/// Setups kept (the newest).
pub const SETUPS_KEPT: usize = 20;

/// Useful from the first rename on: offered after the ones used.
pub fn built_ins() -> Vec<Setup> {
    let d = Setup::default;
    vec![
        Setup { to: "$T".into(), ..d() },
        // the camera's number kept: names stay apart without " (2)"
        Setup { find: ".*?(\\d+)".into(), regex: true, to: "$T $P ($1)".into(), date: "YYYY-MM-DD".into(), place: "city, code".into(), ..d() },
        // a camera's name (DSC…, IMG_…): its number in brackets, what followed it kept
        Setup { find: "(DSC|IMG_)_*(\\d+)_*(.*)$".into(), regex: true, to: "$T $3 $P ($2)".into(), date: "YYYY-MM-DD".into(), place: "city, code".into(), ..d() },
        Setup { to: "$nnn $&".into(), ..d() },
        Setup { find: " ".into(), to: "_".into(), ..d() },
    ]
}

/// The field id of the list of names.
pub const LIST: usize = 5;

pub struct Dialog {
    pub items: Vec<PathBuf>,
    pub find: TextInput,
    pub to: TextInput,
    pub start: TextInput,
    /// The `$T` format (shown while "Rename to" uses `$T`).
    pub date: TextInput,
    /// 0 match, 1 rename to, 2 start from, 3 date, 4 place, 5 the list of names.
    pub field: usize,
    /// The items left out (unchecked in the list): they keep their names, and numbers
    /// count only the others.
    pub skipped: HashSet<usize>,
    /// The list's cursor (while it has the focus).
    pub row: usize,
    pub regex: bool,
    pub keep_ext: bool,
    /// Letters with accents written plain.
    pub plain: bool,
    /// Match ignores upper and lower case.
    pub ignore_case: bool,
    /// First preview row shown.
    pub scroll: usize,
    /// The `$P` format (shown while "Rename to" uses `$P`).
    pub place: TextInput,
    /// When each item was taken, once read (in the order of `items`).
    pub taken: Option<Vec<Option<Taken>>>,
    /// Where, looked up with the dates.
    pub places: Option<Vec<Option<crate::places::Place>>>,
    taken_rx: Option<Receiver<Read>>,
    /// While reading: each item's date and place once read (None: not yet).
    got: Vec<Option<(Option<Taken>, Option<crate::places::Place>)>>,
    /// The first row shown: read first.
    want: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// What `↑` in "Rename to" goes through: the setups used, newest first, then the
    /// built-in ones.
    pub recall: Vec<Setup>,
    /// Where in `recall` (None: what was typed), and what was typed.
    recall_at: Option<usize>,
    typed: Option<Box<Setup>>,
    /// The new names, for the setup (and dates) they were made for: made once per
    /// change, not every frame.
    cached: std::cell::RefCell<Option<(Setup, bool, Previewed)>>,
    /// The background pass making all the names, for this setup.
    job: std::cell::RefCell<Option<(Setup, bool, Receiver<Previewed>)>>,
    /// What's in the items' folders (listed once, in the background): names taken,
    /// without asking the disk for each (slow over a phone's mount).
    present: std::sync::Arc<std::sync::OnceLock<HashSet<PathBuf>>>,
}

/// (old path, new name in pieces, problem) for every item.
pub type Previewed = Vec<(PathBuf, Applied, Option<String>)>;

impl Dialog {
    pub fn new(items: Vec<PathBuf>) -> Dialog {
        Dialog {
            items,
            find: TextInput::default(),
            to: TextInput::new("$&"),
            start: TextInput::new("1"),
            date: TextInput::new(crate::taken::DEFAULT_FORMAT),
            place: TextInput::new("city"),
            field: 1,
            skipped: HashSet::new(),
            row: 0,
            regex: false,
            keep_ext: true,
            plain: false,
            ignore_case: true,
            scroll: 0,
            taken: None,
            places: None,
            taken_rx: None,
            got: Vec::new(),
            want: Default::default(),
            recall: Vec::new(),
            recall_at: None,
            typed: None,
            cached: Default::default(),
            job: Default::default(),
            present: Default::default(),
        }
    }

    /// The dialog's setup as it is now.
    pub fn setup(&self) -> Setup {
        Setup { find: self.find.text(), to: self.to.text(), start: self.start.text(), date: self.date.text(), place: self.place.text(), regex: self.regex, keep_ext: self.keep_ext, plain: self.plain, ignore_case: self.ignore_case }
    }

    fn apply(&mut self, s: &Setup) {
        self.find.set(&s.find);
        self.to.set(&s.to);
        self.start.set(&s.start);
        self.date.set(&s.date);
        self.place.set(&s.place);
        self.regex = s.regex;
        self.keep_ext = s.keep_ext;
        self.plain = s.plain;
        self.ignore_case = s.ignore_case;
        self.want_dates();
    }

    /// `↑` (older) or `↓` (back toward what was typed) through [`Dialog::recall`].
    pub fn step_recall(&mut self, older: bool) {
        let next = match (self.recall_at, older) {
            (None, true) if !self.recall.is_empty() => Some(0),
            (Some(i), true) if i + 1 < self.recall.len() => Some(i + 1),
            (Some(i), false) if i > 0 => Some(i - 1),
            (Some(_), false) => None,
            (at, _) => return self.recall_at = at,
        };
        if self.recall_at.is_none() {
            self.typed = Some(Box::new(self.setup()));
        }
        self.recall_at = next;
        let s = match next {
            Some(i) => self.recall[i].clone(),
            None => self.typed.take().map(|b| *b).unwrap_or_default(),
        };
        self.apply(&s);
    }

    pub fn input(&mut self) -> &mut TextInput {
        match self.field {
            0 => &mut self.find,
            1 => &mut self.to,
            3 => &mut self.date,
            4 => &mut self.place,
            _ => &mut self.start,
        }
    }

    /// "Rename to" uses `$T`.
    pub fn uses_time(&self) -> bool {
        tokens(&self.to.text(), self.regex).iter().any(|(_, s)| *s == Seg::Time)
    }

    /// "Rename to" uses `$P`.
    pub fn uses_place(&self) -> bool {
        tokens(&self.to.text(), self.regex).iter().any(|(_, s)| *s == Seg::Place)
    }

    /// The fields in the order shown: the Date and Place rows only while used.
    pub fn fields(&self) -> Vec<usize> {
        let mut f = vec![0, 1];
        if self.uses_time() {
            f.push(3);
        }
        if self.uses_place() {
            f.push(4);
        }
        f.push(2);
        // the names: rows checked off there are left out
        f.push(LIST);
        f
    }

    /// Item `i` left out, or back in.
    pub fn toggle_skip(&mut self, i: usize) {
        if i >= self.items.len() {
            return;
        }
        if !self.skipped.remove(&i) {
            self.skipped.insert(i);
        }
        // the names made for the old set don't hold any more
        *self.cached.borrow_mut() = None;
        *self.job.borrow_mut() = None;
    }

    /// The list's cursor moved by `by` rows, kept in sight (`rows` shown).
    pub fn move_row(&mut self, by: isize, rows: usize) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        self.row = (self.row as isize + by).clamp(0, n as isize - 1) as usize;
        if self.row < self.scroll {
            self.scroll = self.row;
        } else if rows > 0 && self.row >= self.scroll + rows {
            self.scroll = self.row + 1 - rows;
        }
    }

    /// `Alt+P`: `$P` into "Rename to" (in place of the plain `$&`).
    pub fn insert_place(&mut self) {
        let to = self.to.text();
        if to.trim().is_empty() || to == "$&" {
            self.to.set("$P");
        } else if !self.uses_place() {
            self.to.set(&format!("{to} $P"));
        }
        self.field = 1;
        self.want_dates();
    }

    /// Tab / Shift+Tab: the next or previous field shown.
    pub fn next_field(&mut self, back: bool) {
        let f = self.fields();
        let i = f.iter().position(|&x| x == self.field).unwrap_or(0);
        self.field = f[if back { (i + f.len() - 1) % f.len() } else { (i + 1) % f.len() }];
    }

    /// `Alt+T`: `$T` into "Rename to" (in place of the plain `$&`).
    pub fn insert_time(&mut self) {
        let to = self.to.text();
        if to.trim().is_empty() || to == "$&" {
            self.to.set("$T");
        } else if !self.uses_time() {
            self.to.set(&format!("{to} $T"));
        }
        self.field = 1;
        self.want_dates();
    }

    /// With `$T` in use, the dates are read in a worker (once).
    pub fn want_dates(&mut self) {
        if self.taken.is_some() || self.taken_rx.is_some() || !(self.uses_time() || self.uses_place()) {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let items = self.items.clone();
        let want = self.want.clone();
        self.got = vec![None; items.len()];
        // one at a time, each sent as read; the rows shown first (and wherever the list
        // is scrolled to meanwhile), then the rest in order
        std::thread::spawn(move || {
            let n = items.len();
            let mut done = vec![false; n];
            let mut next = 0;
            let mut left = n;
            while left > 0 {
                let w = want.load(std::sync::atomic::Ordering::Relaxed);
                let i = match (w..(w + 120).min(n)).find(|&i| !done[i]) {
                    Some(i) => i,
                    None => {
                        while done[next] {
                            next += 1;
                        }
                        next
                    }
                };
                done[i] = true;
                left -= 1;
                let t = crate::taken::read(&items[i]);
                let place = t.and_then(|t| t.pos).and_then(|(la, lo)| crate::places::at(la, lo));
                if tx.send((i, t, place)).is_err() {
                    return;
                }
            }
        });
        self.taken_rx = Some(rx);
    }

    /// Picks up the dates when read; true when they just came.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.taken_rx else { return false };
        let mut came = false;
        loop {
            match rx.try_recv() {
                Ok((i, t, p)) => {
                    if let Some(g) = self.got.get_mut(i) {
                        *g = Some((t, p));
                    }
                    came = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    self.taken_rx = None;
                    break;
                }
            }
        }
        // all read: the dates are final
        if came && !self.got.is_empty() && self.got.iter().all(Option::is_some) {
            let got = std::mem::take(&mut self.got);
            self.taken = Some(got.iter().map(|g| g.as_ref().and_then(|(t, _)| *t)).collect());
            self.places = Some(got.into_iter().map(|g| g.and_then(|(_, p)| p)).collect());
            self.taken_rx = None;
        }
        came
    }

    /// While reading: how many dates are read, of how many.
    pub fn dates_read(&self) -> (usize, usize) {
        (self.got.iter().filter(|g| g.is_some()).count(), self.items.len())
    }

    /// The dates are still being read (and are needed).
    pub fn reading_dates(&self) -> bool {
        (self.uses_time() || self.uses_place()) && self.taken.is_none()
    }

    pub fn rule(&self) -> Rule {
        Rule {
            find: self.find.text(),
            to: self.to.text(),
            start: self.start.text().trim().parse().unwrap_or(1),
            regex: self.regex,
            keep_ext: self.keep_ext,
            ignore_case: self.ignore_case,
        }
    }

    /// What making the names needs, apart from the dialog (for the background pass).
    fn snapshot(&self) -> Snapshot {
        // each item's place among those renamed (for the numbers), and how many those are
        let mut rank = Vec::with_capacity(self.items.len());
        let mut live = 0;
        for i in 0..self.items.len() {
            rank.push(live);
            if !self.skipped.contains(&i) {
                live += 1;
            }
        }
        Snapshot {
            skip: (0..self.items.len()).map(|i| self.skipped.contains(&i)).collect(),
            rank,
            live,
            items: self.items.clone(),
            rule: self.rule(),
            taken: self.taken.clone(),
            places: self.places.clone(),
            got: if self.taken.is_none() { self.got.clone() } else { Vec::new() },
            date: self.date.text(),
            place: self.place.text(),
            uses_time: self.uses_time(),
            uses_place: self.uses_place(),
            plain: self.plain,
        }
    }

    /// (old path, new name, problem) for every item.
    /// Asks the disk about every new name: for the rename itself (what's there now).
    pub fn preview(&self) -> Vec<(PathBuf, String, Option<String>)> {
        self.snapshot().compute(&|t: &Path| crate::ops::exists(t)).into_iter().map(|(p, a, pr)| (p, a.name(), pr)).collect()
    }

    /// All the new names in pieces, made now (tests).
    #[cfg(test)]
    pub fn preview_parts(&self) -> Previewed {
        self.snapshot().compute(&|t: &Path| crate::ops::exists(t))
    }

    /// For showing: rows `from..from + n` of the new names, how many there are, and
    /// whether they're final. Typing never waits: the shown rows are made at once
    /// (without the checks across all names), while all of them are made in the
    /// background (collisions, ` (2)`, problems; against the folders as listed once),
    /// which then takes over.
    pub fn preview_rows(&self, from: usize, n: usize) -> (Previewed, usize, bool) {
        let key = (self.setup(), self.taken.is_some());
        let total = self.items.len();
        // (the dates being read: those for these rows first)
        self.want.store(from, std::sync::atomic::Ordering::Relaxed);
        let rows = |v: &Previewed| v.iter().skip(from).take(n).map(|(p, a, pr)| (p.clone(), a.clone(), pr.clone())).collect::<Previewed>();
        if let Some((s, t, v)) = self.cached.borrow().as_ref()
            && (s, *t) == (&key.0, key.1)
        {
            return (rows(v), total, true);
        }
        // while the dates come in, the shown rows are made from those read so far (the
        // pass across all names waits for all of them)
        let reading = self.reading_dates();
        // the background pass for this setup: started, or done
        let mut job = self.job.borrow_mut();
        if !reading && job.as_ref().is_none_or(|(s, t, _)| (s, *t) != (&key.0, key.1)) {
            let (tx, rx) = std::sync::mpsc::channel();
            let snap = self.snapshot();
            let present = self.present.clone();
            std::thread::spawn(move || {
                let present = present.get_or_init(|| {
                    let dirs: HashSet<&Path> = snap.items.iter().filter_map(|p| p.parent()).collect();
                    dirs.into_iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|rd| rd.flatten().map(|e| e.path())).collect()
                });
                let _ = tx.send(snap.compute(&|t: &Path| present.contains(t)));
            });
            *job = Some((key.0.clone(), key.1, rx));
        }
        if let Some((_, _, rx)) = job.as_ref()
            && let Ok(v) = rx.try_recv()
        {
            *job = None;
            let out = rows(&v);
            *self.cached.borrow_mut() = Some((key.0, key.1, v));
            return (out, total, true);
        }
        // meanwhile: the shown rows alone
        let snap = self.snapshot();
        let quick = (from..(from + n).min(total))
            .map(|i| {
                let p = &self.items[i];
                match snap.name_of(i) {
                    Err(e) => (p.clone(), Applied::default(), Some(e)),
                    Ok(a) => (p.clone(), a, None),
                }
            })
            .collect();
        (quick, total, false)
    }
}

/// What the names are made from (it goes to the background pass).
struct Snapshot {
    items: Vec<PathBuf>,
    /// Left out: the name stays.
    skip: Vec<bool>,
    /// Place among those renamed, and how many.
    rank: Vec<usize>,
    live: usize,
    rule: Rule,
    taken: Option<Vec<Option<Taken>>>,
    places: Option<Vec<Option<crate::places::Place>>>,
    /// Before `taken`: what's read so far.
    got: Vec<Option<(Option<Taken>, Option<crate::places::Place>)>>,
    date: String,
    place: String,
    uses_time: bool,
    uses_place: bool,
    plain: bool,
}

impl Snapshot {
    /// Item `i`'s `$P` text ("" without a position), and whether it has none.
    fn place_of(&self, i: usize) -> (String, bool) {
        match &self.places {
            None => match self.got.get(i).and_then(Option::as_ref) {
                None => ("…".to_string(), false),
                Some((_, Some(p))) => (crate::places::format(p, &self.place), false),
                Some((_, None)) => (String::new(), true),
            },
            Some(v) => match v.get(i).cloned().flatten() {
                Some(p) => (crate::places::format(&p, &self.place), false),
                None => (String::new(), true),
            },
        }
    }

    /// Item `i`'s `$T` text, and whether it's only the file date.
    fn time_of(&self, i: usize) -> (String, bool) {
        let read = match &self.taken {
            Some(t) => Some(t.get(i).copied().flatten()),
            None => self.got.get(i).and_then(Option::as_ref).map(|(t, _)| *t),
        };
        match read {
            None => ("…".to_string(), false),
            Some(None) => (String::new(), true),
            Some(Some(t)) => (crate::taken::format(&t.time, &self.date), !t.exact),
        }
    }

    /// Item `i`'s new name, alone (nothing checked against the others).
    fn name_of(&self, i: usize) -> Result<Applied, String> {
        let p = &self.items[i];
        if self.skip[i] {
            return Ok(Applied { parts: vec![(p.file_name().unwrap_or_default().to_string_lossy().into_owned(), Seg::Kept)], ..Default::default() });
        }
        let (uses_time, uses_place) = (self.uses_time, self.uses_place);
        let (time, file_date) = if uses_time { self.time_of(i) } else { (String::new(), false) };
        let (place, no_place) = if uses_place { self.place_of(i) } else { (String::new(), false) };
        self.rule.apply_parts(&p.file_name().unwrap_or_default().to_string_lossy(), self.rank[i], self.live, &time, &place).map(|mut a| {
            a.file_date = uses_time && file_date;
            a.no_place = uses_place && no_place;
            if a.no_place || a.gap {
                a.tidy();
            }
            if self.plain {
                for (t, _) in a.parts.iter_mut() {
                    *t = plain(t);
                }
            }
            a
        })
    }

    /// Every item's new name, checked against the others and against what `exists`.
    fn compute(&self, exists: &dyn Fn(&Path) -> bool) -> Previewed {
        let (uses_time, uses_place) = (self.uses_time, self.uses_place);
        let names: Vec<Result<Applied, String>> = (0..self.items.len()).map(|i| self.name_of(i)).collect();
        // those left out keep their names: taken, and no source that frees its name
        let mut seen: HashSet<PathBuf> = self.items.iter().zip(&self.skip).filter(|(_, s)| **s).map(|(p, _)| p.clone()).collect();
        let sources: HashSet<&PathBuf> = self.items.iter().zip(&self.skip).filter(|(_, s)| !**s).map(|(p, _)| p).collect();
        self.items
            .iter()
            .zip(names)
            .zip(&self.skip)
            .map(|((p, r), skip)| match r {
                _ if *skip => (p.clone(), r.unwrap_or_default(), None),
                Err(e) => (p.clone(), Applied::default(), Some(e)),
                Ok(mut applied) => {
                    let taken = |t: &PathBuf, seen: &HashSet<PathBuf>| seen.contains(t) || (t != p && exists(t) && !sources.contains(t));
                    // dates repeat (burst shots): a number makes the name free
                    if (uses_time || uses_place) && !applied.name().is_empty() {
                        let base = applied.parts.clone();
                        let mut k = 2;
                        while taken(&p.with_file_name(applied.name()), &seen) && k < 10_000 {
                            applied.parts = base.clone();
                            applied.bump(k);
                            k += 1;
                        }
                    }
                    let name = applied.name();
                    let target = p.with_file_name(&name);
                    let problem = if name.is_empty() {
                        Some("empty name".to_string())
                    } else if name.contains('/') || name.contains('\0') {
                        Some("contains /".to_string())
                    } else if !seen.insert(target.clone()) {
                        Some("same name twice".to_string())
                    } else if target != *p && exists(&target) && !sources.contains(&target) && !crate::ops::same_file(p, &target) {
                        Some("exists".to_string())
                    } else {
                        None
                    };
                    (p.clone(), applied, problem)
                }
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub find: String,
    pub to: String,
    pub start: i64,
    pub regex: bool,
    pub keep_ext: bool,
    pub ignore_case: bool,
}

/// Where a piece of a new name comes from (the dialog colors them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seg {
    /// Unchanged text of the old name.
    Kept,
    /// `$&`: the current name.
    Name,
    /// `$n`, `$N`: a number.
    Number,
    /// Typed text.
    Literal,
    /// `$1`, `$2`…: a regex group.
    Group,
    /// The extension, put back.
    Ext,
    /// `$T`: when it was taken.
    Time,
    /// `$P`: where it was taken.
    Place,
}

/// Dates and places read in the worker, in the order of the items.
/// One item's date and place, as read: (its index, …).
type Read = (usize, Option<Taken>, Option<crate::places::Place>);

/// A rule applied to one name: the matched ranges of the old name (byte ranges) and
/// the new name in pieces.
#[derive(Clone, Debug, Default)]
pub struct Applied {
    pub matched: Vec<std::ops::Range<usize>>,
    pub parts: Vec<(String, Seg)>,
    /// `$T` came from the modification date (no date in the file).
    pub file_date: bool,
    /// `$P` used, but no position in the file.
    pub no_place: bool,
    /// A regex group in "Rename to" came out empty (its spaces are tidied).
    pub gap: bool,
}

impl Applied {
    pub fn name(&self) -> String {
        self.parts.iter().map(|p| p.0.as_str()).collect()
    }

    /// A code that came out empty leaves doubled or dangling spaces and dashes: tidied
    /// (`$T $P` without a place: "2026-08-27 140355", not "2026-08-27 140355 ").
    fn tidy(&mut self) {
        let mut prev_space = true; // at the start, spaces go
        for (t, seg) in self.parts.iter_mut() {
            if *seg == Seg::Ext {
                continue;
            }
            let mut out = String::new();
            for c in t.chars() {
                if c == ' ' && prev_space {
                    continue;
                }
                prev_space = c == ' ';
                out.push(c);
            }
            *t = out;
        }
        // at the end of the name (before the extension): spaces and separators go
        let end = if self.parts.last().is_some_and(|p| p.1 == Seg::Ext) { self.parts.len() - 1 } else { self.parts.len() };
        for (t, _) in self.parts[..end].iter_mut().rev() {
            let trimmed = t.trim_end_matches([' ', '-', '_', ',']).to_string();
            let done = !trimmed.is_empty();
            *t = trimmed;
            if done {
                break;
            }
        }
        for (t, _) in self.parts[..end].iter_mut() {
            let trimmed = t.trim_start_matches([' ', '-', '_', ',']).to_string();
            let done = !trimmed.is_empty();
            *t = trimmed;
            if done {
                break;
            }
        }
        self.parts.retain(|p| !p.0.is_empty());
    }

    /// ` (k)` before the extension.
    fn bump(&mut self, k: usize) {
        let at = if self.parts.last().is_some_and(|p| p.1 == Seg::Ext) { self.parts.len() - 1 } else { self.parts.len() };
        self.parts.insert(at, (format!(" ({k})"), Seg::Number));
    }

    fn push(&mut self, text: &str, seg: Seg) {
        if text.is_empty() {
            return;
        }
        match self.parts.last_mut() {
            Some((t, s)) if *s == seg => t.push_str(text),
            _ => self.parts.push((text.to_string(), seg)),
        }
    }
}

/// The pattern compiled, once for all the names (the last one is kept).
fn compiled(find: &str) -> Result<regex::Regex, String> {
    thread_local! {
        static LAST: std::cell::RefCell<Option<(String, Result<regex::Regex, String>)>> = const { std::cell::RefCell::new(None) };
    }
    LAST.with(|l| {
        let mut l = l.borrow_mut();
        if l.as_ref().is_none_or(|(f, _)| f != find) {
            let re = regex::Regex::new(find).map_err(|e| format!("regex: {}", e.to_string().lines().last().unwrap_or("")));
            *l = Some((find.to_string(), re));
        }
        l.as_ref().map(|(_, r)| r.clone()).expect("just set")
    })
}

impl Rule {
    /// The new name of item `index` of `count`.
    #[cfg(test)]
    pub fn apply(&self, name: &str, index: usize, count: usize) -> Result<String, String> {
        self.apply_parts(name, index, count, "", "").map(|a| a.name())
    }

    /// The new name of item `index` of `count`, in pieces, and what matched; `time`
    /// is what `$T` becomes, `place` what `$P` does.
    pub fn apply_parts(&self, name: &str, index: usize, count: usize, time: &str, place: &str) -> Result<Applied, String> {
        let (stem, ext) = match name.rfind('.') {
            Some(i) if self.keep_ext && i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        let up = self.start + index as i64;
        let down = self.start + (count - 1 - index) as i64;
        let mut out = Applied::default();
        if self.find.is_empty() {
            expand_into(&mut out, &self.to, stem, up, down, &[], time, place);
        } else if self.regex {
            let re = compiled(&if self.ignore_case { format!("(?i){}", self.find) } else { self.find.clone() })?;
            let mut last = 0;
            for caps in re.captures_iter(stem) {
                let m = caps.get(0).expect("group 0");
                out.push(&stem[last..m.start()], Seg::Kept);
                let groups: Vec<&str> = caps.iter().map(|g| g.map_or("", |g| g.as_str())).collect();
                expand_into(&mut out, &self.to, stem, up, down, &groups, time, place);
                out.matched.push(m.range());
                last = m.end();
            }
            out.push(&stem[last..], Seg::Kept);
        } else if self.ignore_case {
            let re = compiled(&format!("(?i){}", regex::escape(&self.find)))?;
            let mut last = 0;
            for m in re.find_iter(stem) {
                out.push(&stem[last..m.start()], Seg::Kept);
                expand_into(&mut out, &self.to, stem, up, down, &[], time, place);
                out.matched.push(m.range());
                last = m.end();
            }
            out.push(&stem[last..], Seg::Kept);
        } else {
            let mut last = 0;
            for (i, m) in stem.match_indices(self.find.as_str()) {
                out.push(&stem[last..i], Seg::Kept);
                expand_into(&mut out, &self.to, stem, up, down, &[], time, place);
                out.matched.push(i..i + m.len());
                last = i + m.len();
            }
            out.push(&stem[last..], Seg::Kept);
        }
        out.push(ext, Seg::Ext);
        Ok(out)
    }
}

/// The tokens of a "Rename to" pattern, for coloring the input: (char range, kind).
/// `regex` also marks `$1`, `$2`….
pub fn tokens(pattern: &str, regex: bool) -> Vec<(std::ops::Range<usize>, Seg)> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            let c = chars[i + 1];
            let mut j = i + 1;
            let seg = match c {
                '&' => {
                    j += 1;
                    Some(Seg::Name)
                }
                'T' => {
                    j += 1;
                    Some(Seg::Time)
                }
                'P' => {
                    j += 1;
                    Some(Seg::Place)
                }
                'n' | 'N' => {
                    while j < chars.len() && chars[j] == c {
                        j += 1;
                    }
                    Some(Seg::Number)
                }
                '0'..='9' if regex => {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    Some(Seg::Group)
                }
                _ => None,
            };
            if let Some(seg) = seg {
                out.push((i..j, seg));
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Expand a pattern: `$&` → name, `$n…` / `$N…` → numbers padded to the count of n's,
/// `$1`… → regex groups (when given).
#[allow(clippy::too_many_arguments)]
fn expand_into(out: &mut Applied, pattern: &str, name: &str, up: i64, down: i64, groups: &[&str], time: &str, place: &str) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut last = 0;
    for (r, seg) in tokens(pattern, !groups.is_empty()) {
        out.push(&chars[last..r.start].iter().collect::<String>(), Seg::Literal);
        let tok: String = chars[r.clone()].iter().collect();
        match seg {
            Seg::Name => out.push(name, Seg::Name),
            Seg::Time => out.push(time, Seg::Time),
            Seg::Place => out.push(place, Seg::Place),
            Seg::Number => {
                let width = tok.len() - 1;
                let v = if tok.as_bytes()[1] == b'n' { up } else { down };
                out.push(&format!("{v:0width$}"), Seg::Number);
            }
            Seg::Group => {
                let k: usize = tok[1..].parse().unwrap_or(usize::MAX);
                let g = groups.get(k).copied().unwrap_or("");
                // (a group that matched nothing leaves a gap: tidied)
                out.gap |= g.is_empty();
                out.push(g, Seg::Group);
            }
            _ => {}
        }
        last = r.end;
    }
    out.push(&chars[last..].iter().collect::<String>(), Seg::Literal);
}

/// Names edited in $EDITOR, one per line → (old, new) pairs.
pub fn from_editor(items: &[PathBuf], text: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() != items.len() {
        return Err(format!("{} names for {} items: lines can't be added or removed", lines.len(), items.len()));
    }
    let mut pairs = Vec::new();
    for (p, l) in items.iter().zip(lines) {
        let name = l.trim_end_matches('\r');
        if name.contains('/') {
            return Err(format!("\"{name}\" contains /"));
        }
        pairs.push((p.clone(), p.with_file_name(name)));
    }
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    #[test]
    fn plain_letters() {
        assert_eq!(plain("Kraków, PL"), "Krakow, PL");
        assert_eq!(plain("Zürich Straße Øresund Łódź"), "Zurich Strasse Oresund Lodz");
        assert_eq!(plain("São Paulo – 東京"), "Sao Paulo – 東京", "only Latin letters change");
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("café.jpg");
        std::fs::write(&f, "").unwrap();
        let mut dlg = Dialog::new(vec![f]);
        dlg.plain = true;
        assert_eq!(dlg.preview()[0].1, "cafe.jpg", "the whole new name");
    }

    #[test]
    fn the_preset_with_the_camera_number() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("IMG_0381.JPG");
        std::fs::write(&f, "").unwrap();
        let mut dlg = Dialog::new(vec![f]);
        dlg.recall = built_ins();
        dlg.step_recall(true);
        dlg.step_recall(true);
        let s = dlg.setup();
        assert!(s.regex && s.to == "$T $P ($1)");
        // (no dates read in a test: what's kept from the old name is the number)
        let r = dlg.rule().apply_parts("IMG_0381", 0, 1, "2015-08-14", "Krakow, PL").unwrap();
        assert_eq!(r.name(), "2015-08-14 Krakow, PL (0381)");
    }

    #[test]
    fn the_camera_name_preset_keeps_what_followed_the_number_and_ignores_case() {
        let mut dlg = Dialog::new(Vec::new());
        dlg.recall = built_ins();
        for _ in 0..3 {
            dlg.step_recall(true);
        }
        let s = dlg.setup();
        assert_eq!((s.find.as_str(), s.to.as_str(), s.ignore_case), ("(DSC|IMG_)_*(\\d+)_*(.*)$", "$T $3 $P ($2)", true));
        let r = dlg.rule();
        // what followed the number kept; nothing there: no double space (the dialog
        // tidies the gap)
        assert_eq!(r.apply_parts("IMG_0381_beach", 0, 1, "2015-08-14", "Krakow, PL").unwrap().name(), "2015-08-14 beach Krakow, PL (0381)");
        let mut with_file = Dialog::new(vec![std::path::PathBuf::from("/nowhere/DSC00527.JPG")]);
        with_file.recall = built_ins();
        for _ in 0..3 {
            with_file.step_recall(true);
        }
        let a = with_file.snapshot().name_of(0).unwrap();
        assert!(a.gap && !a.name().contains("  "), "{:?}", a.name());
        // lower case too (ignore case is on)
        assert!(r.apply_parts("dsc02753", 0, 1, "2005-01-01", "").unwrap().matched.len() == 1);
    }

    #[test]
    fn ignore_case_matches_either_case_in_text_and_in_regex() {
        let mut r = rule("img", "x");
        assert_eq!(r.apply("IMG_1.jpg", 0, 1).unwrap(), "IMG_1.jpg", "off: exact");
        r.ignore_case = true;
        assert_eq!(r.apply("IMG_1.jpg", 0, 1).unwrap(), "x_1.jpg");
        r.find = "i.g".into();
        assert_eq!(r.apply("IMG_1.jpg", 0, 1).unwrap(), "IMG_1.jpg", "text: the dot is a dot");
        r.regex = true;
        assert_eq!(r.apply("IMG_1.jpg", 0, 1).unwrap(), "x_1.jpg");
        // old saved setups (without the field) come back with it on
        let s: Setup = serde_json::from_str(r#"{"find":"a","to":"b"}"#).unwrap();
        assert!(s.ignore_case);
    }

    #[test]
    fn dates_come_one_by_one_the_rows_shown_first() {
        let d = tempfile::tempdir().unwrap();
        let items: Vec<PathBuf> = (0..300).map(|i| d.path().join(format!("f{i:03}.jpg"))).collect();
        for p in &items {
            std::fs::write(p, "x").unwrap();
        }
        let mut dlg = Dialog::new(items);
        // scrolled to the end before the dates are asked for
        let _ = dlg.preview_rows(280, 20);
        dlg.to.set("$T");
        dlg.want_dates();
        let t = std::time::Instant::now();
        // the first one read: one of the rows shown
        let (first, ta, pl) = dlg.taken_rx.as_ref().unwrap().recv().unwrap();
        assert!(first >= 280, "the rows shown first: {first}");
        dlg.got[first] = Some((ta, pl));
        // that row shows its date already, while the rest are read
        let (rows, _, final_) = dlg.preview_rows(first, 1);
        assert!(!final_ && !rows[0].1.name().contains('…'), "{:?}", rows[0].1.name());
        // then all: final
        while dlg.reading_dates() {
            assert!(t.elapsed().as_secs() < 20);
            dlg.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(dlg.taken.as_ref().map(Vec::len), Some(300));
    }

    #[test]
    fn the_presets_rename_as_they_say() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a b c.txt");
        std::fs::write(&f, "x").unwrap();
        let mut dlg = Dialog::new(vec![f.clone()]);
        dlg.recall = built_ins();
        for _ in 0..5 {
            dlg.step_recall(true);
        }
        assert_eq!(dlg.preview()[0].1, "a_b_c.txt", "every space");
        dlg.step_recall(false);
        assert_eq!(dlg.preview()[0].1, "001 a b c.txt");
    }

    use super::*;

    fn rule(find: &str, to: &str) -> Rule {
        Rule { find: find.into(), to: to.into(), start: 1, regex: false, keep_ext: true, ignore_case: false }
    }

    #[test]
    fn numbering() {
        let r = rule("", "Frame $nn");
        assert_eq!(r.apply("t3-SplashScreen.png", 0, 3).unwrap(), "Frame 01.png");
        assert_eq!(r.apply("x.png", 2, 3).unwrap(), "Frame 03.png");
        let r = rule("", "$& $N");
        assert_eq!(r.apply("a.jpg", 0, 3).unwrap(), "a 3.jpg");
        let mut r = rule("", "img_$nnn");
        r.start = 7;
        assert_eq!(r.apply("q.jpg", 1, 5).unwrap(), "img_008.jpg");
    }

    #[test]
    fn match_replaces() {
        let r = rule("Splash", "Boot");
        assert_eq!(r.apply("t3-SplashScreen.png", 0, 1).unwrap(), "t3-BootScreen.png");
        let r = rule("-", "");
        assert_eq!(r.apply("a-b-c.txt", 0, 1).unwrap(), "abc.txt");
    }

    #[test]
    fn regex_groups() {
        let mut r = rule(r"(\d+)-(\w+)", "$2-$1");
        r.regex = true;
        assert_eq!(r.apply("12-photo.jpg", 0, 1).unwrap(), "photo-12.jpg");
        r.find = "(".into();
        assert!(r.apply("x", 0, 1).is_err());
    }

    #[test]
    fn extension_optional() {
        let mut r = rule("", "$&.bak");
        assert_eq!(r.apply("a.txt", 0, 1).unwrap(), "a.bak.txt");
        r.keep_ext = false;
        assert_eq!(r.apply("a.txt", 0, 1).unwrap(), "a.txt.bak");
        // dotfiles keep their whole name as the stem
        r.keep_ext = true;
        r.to = "$& 2".into();
        assert_eq!(r.apply(".env", 0, 1).unwrap(), ".env 2");
    }

    #[test]
    fn changing_only_the_case_is_no_clash() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("xyz.png"), "").unwrap();
        // two files where case counts (Linux), one where it doesn't (Windows, macOS)
        let two = std::fs::write(d.path().join("Xyz.png"), "x").is_ok() && std::fs::read_dir(d.path()).unwrap().count() == 2;
        let mut dlg = Dialog::new(vec![d.path().join("xyz.png")]);
        dlg.find.set("x");
        dlg.to.set("X");
        assert_eq!(dlg.preview()[0].1, "Xyz.png");
        assert_eq!(dlg.preview()[0].2.as_deref(), if two { Some("exists") } else { None });
        assert_eq!(crate::ops::same_file(&d.path().join("xyz.png"), &d.path().join("Xyz.png")), !two);
    }

    #[test]
    fn dialog_finds_problems() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.txt", "b.txt", "taken.txt"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let mut dlg = Dialog::new(vec![d.path().join("a.txt"), d.path().join("b.txt")]);
        dlg.to.set("same");
        let p = dlg.preview();
        assert!(p[0].2.is_none());
        assert_eq!(p[1].2.as_deref(), Some("same name twice"));
        dlg.to.set("taken");
        assert_eq!(dlg.preview()[0].2.as_deref(), Some("exists"));
        // swapping names among the items is fine
        dlg.find.set("a");
        dlg.to.set("b");
        let mut dlg2 = Dialog::new(vec![d.path().join("a.txt")]);
        dlg2.to.set("b");
        assert_eq!(dlg2.preview()[0].2.as_deref(), Some("exists"));
    }

    #[test]
    fn renaming_by_date() {
        let d = tempfile::tempdir().unwrap();
        let items: Vec<PathBuf> = ["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg", "notes.txt"].iter().map(|n| d.path().join(n)).collect();
        for p in &items {
            std::fs::write(p, "").unwrap();
        }
        std::fs::write(d.path().join("2020-01-02 (2).jpg"), "").unwrap();
        let mut dlg = Dialog::new(items);
        assert_eq!(dlg.fields(), vec![0, 1, 2, LIST], "no date row without $T");
        dlg.insert_time();
        assert_eq!(dlg.to.text(), "$T");
        assert_eq!(dlg.fields(), vec![0, 1, 3, 2, LIST], "the date row below Rename to");
        assert!(dlg.reading_dates());
        // the worker finishes; then fixed dates for the test
        let t = std::time::Instant::now();
        while dlg.reading_dates() && t.elapsed() < std::time::Duration::from_secs(5) {
            dlg.poll();
        }
        assert!(!dlg.reading_dates());
        let at = |s: &str, exact| Some(Taken { time: chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap(), exact, pos: None });
        dlg.taken = Some(vec![at("2020-01-02 10:00:00", true), at("2020-01-02 11:00:00", true), at("2020-01-02 12:00:00", true), at("2021-05-06 07:08:09", false)]);
        dlg.date.set("YYYY-MM-DD");
        let p = dlg.preview_parts();
        let names: Vec<String> = p.iter().map(|(_, a, _)| a.name()).collect();
        // same date: numbered, skipping a name that exists
        assert_eq!(names, ["2020-01-02.jpg", "2020-01-02 (3).jpg", "2020-01-02 (4).jpg", "2021-05-06.txt"]);
        assert!(p.iter().all(|(_, _, pr)| pr.is_none()));
        assert!(!p[0].1.file_date && p[3].1.file_date, "the file date is marked");
        // Alt+T again keeps the pattern; added after other text
        dlg.insert_time();
        assert_eq!(dlg.to.text(), "$T");
        dlg.to.set("trip $nn");
        dlg.insert_time();
        assert_eq!(dlg.to.text(), "trip $nn $T");
    }

    #[test]
    fn renaming_by_place() {
        let d = tempfile::tempdir().unwrap();
        let items: Vec<PathBuf> = ["IMG_1.jpg", "IMG_2.jpg", "IMG_3.jpg"].iter().map(|n| d.path().join(n)).collect();
        for p in &items {
            std::fs::write(p, "").unwrap();
        }
        let mut dlg = Dialog::new(items);
        dlg.to.set("trip");
        dlg.insert_place();
        assert_eq!(dlg.to.text(), "trip $P");
        dlg.insert_time();
        assert_eq!(dlg.to.text(), "trip $P $T");
        assert_eq!(dlg.fields(), vec![0, 1, 3, 4, 2, LIST], "date and place rows below Rename to");
        let t = std::time::Instant::now();
        while !dlg.poll() && t.elapsed() < std::time::Duration::from_secs(5) {}
        let at = |s: &str| Some(Taken { time: chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap(), exact: true, pos: None });
        dlg.taken = Some(vec![at("2020-01-02 10:00:00"), at("2020-01-02 10:00:00"), at("2020-01-02 10:00:00")]);
        let berlin = crate::places::Place { city: Some("Berlin".into()), region: Some("Berlin".into()), country: Some("Germany".into()), code: Some("DE".into()) };
        dlg.places = Some(vec![Some(berlin.clone()), Some(berlin), None]);
        dlg.date.set("YYYY");
        dlg.place.set("city, country");
        dlg.to.set("$P $T");
        let p = dlg.preview_parts();
        let names: Vec<String> = p.iter().map(|(_, a, _)| a.name()).collect();
        assert_eq!(names, ["Berlin, Germany 2020.jpg", "Berlin, Germany 2020 (2).jpg", "2020.jpg"], "numbered when equal; no place: tidied");
        assert!(p[2].1.no_place && !p[0].1.no_place);
        // a place at the end, missing: no trailing space or dash
        dlg.to.set("$T - $P");
        assert_eq!(dlg.preview()[2].1, "2020.jpg");
    }

    #[test]
    fn pieces_and_matches() {
        let r = rule("06", "x$nn");
        let a = r.apply_parts("female_06ya.jpg", 0, 1, "", "").unwrap();
        assert_eq!(a.matched, vec![7..9]);
        let segs: Vec<Seg> = a.parts.iter().map(|p| p.1).collect();
        assert_eq!(segs, vec![Seg::Kept, Seg::Literal, Seg::Number, Seg::Kept, Seg::Ext]);
        assert_eq!(a.name(), "female_x01ya.jpg");
        let mut r = rule(r"_(\d+)", "-$1");
        r.regex = true;
        let a = r.apply_parts("female_06ya.jpg", 0, 1, "", "").unwrap();
        assert_eq!(a.name(), "female-06ya.jpg");
        assert!(a.parts.iter().any(|p| p == &("06".to_string(), Seg::Group)));
        assert_eq!(tokens("$& $nnn $1", true).iter().map(|t| t.1).collect::<Vec<_>>(), vec![Seg::Name, Seg::Number, Seg::Group]);
        assert_eq!(tokens("$1", false).len(), 0);
    }

    #[test]
    fn editor_lines() {
        let items = vec![PathBuf::from("/x/a"), PathBuf::from("/x/b")];
        let pairs = from_editor(&items, "one\ntwo\n").unwrap();
        assert_eq!(pairs[1].1, PathBuf::from("/x/two"));
        assert!(from_editor(&items, "one\n").is_err());
        assert!(from_editor(&items, "a/b\nc").is_err());
    }
}
