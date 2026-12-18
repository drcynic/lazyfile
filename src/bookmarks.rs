//! Bookmarks: folders you added, in your order, some with a number key (1…9).
//!
//! Nothing comes from use and nothing is replaced: a bookmark exists because you added
//! it, and its number changes only when you change it. A bookmark remembers where you
//! were inside it, like a tab. Replaces the spaces (see `agentic/plans/jump.md`); the
//! first load reads the spaces file once: pinned spaces become bookmarks with their
//! numbers, the others are handed back as recent folders for the history.
// The popup and the keys that use most of this come in the next stages of the plan.
#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Number keys run from 1 to this.
pub const KEYS: u8 = 9;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Bookmark {
    /// The bookmarked folder.
    pub root: PathBuf,
    /// Where you were last inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<PathBuf>,
    /// Its number key (1…9), if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<u8>,
    /// A name of your own instead of the folder's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Bookmark {
    fn new(root: &Path) -> Bookmark {
        Bookmark { root: root.to_path_buf(), at: None, key: None, name: None }
    }

    /// Where jumping goes: the last place if it still exists, else the root.
    pub fn target(&self) -> PathBuf {
        match &self.at {
            Some(p) if p.starts_with(&self.root) && p.is_dir() => p.clone(),
            _ => self.root.clone(),
        }
    }

    /// The shown name: your own, else the folder's.
    pub fn name(&self) -> String {
        if let Some(n) = &self.name {
            return n.clone();
        }
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.root.display().to_string())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Bookmarks {
    pub list: Vec<Bookmark>,
    #[serde(skip)]
    file: Option<PathBuf>,
    /// Removed this session, newest last (for undo), with the place they had.
    #[serde(skip)]
    removed: Vec<(usize, Bookmark)>,
    /// From the one-time reading of the spaces file: the unpinned spaces, most recently
    /// used last, for the history to take.
    #[serde(skip)]
    pub from_spaces: Vec<PathBuf>,
}

/// The parts of a space the migration reads (the spaces file's format).
#[derive(Deserialize)]
struct OldSpace {
    #[serde(alias = "path")]
    root: PathBuf,
    #[serde(default)]
    at: Option<PathBuf>,
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    used: i64,
}

#[derive(Deserialize)]
struct OldSpaces {
    #[serde(default)]
    slots: Vec<Option<OldSpace>>,
}

impl Bookmarks {
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("bookmarks.json"))
    }

    /// Read the bookmarks file; without one, the spaces file beside it once (then the
    /// bookmarks file is written, so this happens only the first time).
    pub fn load(file: Option<PathBuf>) -> Bookmarks {
        let Some(f) = file else { return Bookmarks::default() };
        if let Ok(s) = std::fs::read_to_string(&f) {
            let mut b: Bookmarks = serde_json::from_str(&s).unwrap_or_default();
            b.file = Some(f);
            b.tidy();
            return b;
        }
        let mut b = Bookmarks { file: Some(f.clone()), ..Default::default() };
        if let Some(old) = std::fs::read_to_string(f.with_file_name("spaces.json")).ok().and_then(|s| serde_json::from_str::<OldSpaces>(&s).ok()) {
            b.migrate(old);
            b.save();
        }
        b
    }

    fn migrate(&mut self, old: OldSpaces) {
        let mut recent: Vec<(i64, PathBuf)> = Vec::new();
        for (slot, sp) in old.slots.into_iter().enumerate() {
            let Some(sp) = sp else { continue };
            if sp.pinned {
                let key = u8::try_from(slot + 1).ok().filter(|k| *k <= KEYS);
                self.list.push(Bookmark { root: sp.root, at: sp.at, key, name: None });
            } else {
                recent.push((sp.used, sp.root));
            }
        }
        recent.sort_by_key(|(used, _)| *used);
        self.from_spaces = recent.into_iter().map(|(_, p)| p).collect();
        self.tidy();
    }

    /// A hand-edited or old file: one bookmark per folder, each number once, numbers in range.
    fn tidy(&mut self) {
        let mut seen: Vec<PathBuf> = Vec::new();
        self.list.retain(|b| {
            if seen.contains(&b.root) {
                return false;
            }
            seen.push(b.root.clone());
            true
        });
        let mut keys: Vec<u8> = Vec::new();
        for b in &mut self.list {
            if let Some(k) = b.key
                && (!(1..=KEYS).contains(&k) || keys.contains(&k))
            {
                b.key = None;
            }
            keys.extend(b.key);
        }
    }

    pub fn save(&self) {
        let Some(f) = &self.file else { return };
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(f, s);
        }
    }

    pub fn index_of(&self, root: &Path) -> Option<usize> {
        self.list.iter().position(|b| b.root == root)
    }

    pub fn get(&self, i: usize) -> Option<&Bookmark> {
        self.list.get(i)
    }

    /// The bookmark with number `key`.
    pub fn by_key(&self, key: u8) -> Option<usize> {
        self.list.iter().position(|b| b.key == Some(key))
    }

    /// The bookmark `p` is in (the deepest root containing it).
    pub fn containing(&self, p: &Path) -> Option<usize> {
        (0..self.list.len()).filter(|&i| p.starts_with(&self.list[i].root)).max_by_key(|&i| self.list[i].root.as_os_str().len())
    }

    /// Bookmark `root` (at the end, without a number). Already one: nothing changes.
    /// Returns its index.
    pub fn add(&mut self, root: &Path) -> usize {
        if let Some(i) = self.index_of(root) {
            return i;
        }
        self.list.push(Bookmark::new(root));
        self.save();
        self.list.len() - 1
    }

    /// Remove bookmark `i`; [`Bookmarks::undo_remove`] brings it back.
    pub fn remove(&mut self, i: usize) {
        if i < self.list.len() {
            let b = self.list.remove(i);
            self.removed.push((i, b));
            self.save();
        }
    }

    /// Bring the last removed bookmark back, at its place, with its number unless another
    /// has taken it since. Returns its index.
    pub fn undo_remove(&mut self) -> Option<usize> {
        let (i, mut b) = self.removed.pop()?;
        if self.index_of(&b.root).is_some() {
            return self.undo_remove();
        }
        if b.key.is_some_and(|k| self.by_key(k).is_some()) {
            b.key = None;
        }
        let i = i.min(self.list.len());
        self.list.insert(i, b);
        self.save();
        Some(i)
    }

    /// Move bookmark `i` one up (`-1`) or down (`1`) in the list; its number goes with
    /// it. Returns the new index.
    pub fn shift(&mut self, i: usize, dir: isize) -> Option<usize> {
        let to = i.checked_add_signed(dir).filter(|&t| t < self.list.len())?;
        self.list.swap(i, to);
        self.save();
        Some(to)
    }

    /// Give bookmark `i` number `key` (or none). A bookmark that had that number loses
    /// it; returns that one's index.
    pub fn set_key(&mut self, i: usize, key: Option<u8>) -> Option<usize> {
        if i >= self.list.len() || key.is_some_and(|k| !(1..=KEYS).contains(&k)) {
            return None;
        }
        let took = key.and_then(|k| self.by_key(k)).filter(|&j| j != i);
        if let Some(j) = took {
            self.list[j].key = None;
        }
        self.list[i].key = key;
        self.save();
        took
    }

    /// Name bookmark `i` (empty or `None`: the folder's name again).
    pub fn rename(&mut self, i: usize, name: Option<&str>) {
        if let Some(b) = self.list.get_mut(i) {
            b.name = name.map(str::trim).filter(|n| !n.is_empty()).map(str::to_string);
            self.save();
        }
    }

    /// Being at `p`: the bookmark containing it remembers the place.
    pub fn visit(&mut self, p: &Path) {
        if let Some(i) = self.containing(p)
            && self.list[i].at.as_deref() != Some(p)
        {
            self.list[i].at = Some(p.to_path_buf());
            self.save();
        }
    }

    /// Paths moved or renamed: follow them.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let mut changed = false;
        let follow = |p: &mut PathBuf| {
            if let Ok(rest) = p.strip_prefix(from) {
                *p = to.join(rest);
                true
            } else {
                false
            }
        };
        for b in &mut self.list {
            changed |= follow(&mut b.root);
            if let Some(at) = b.at.as_mut() {
                changed |= follow(at);
            }
        }
        if changed {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(format!("/x/{s}"))
    }

    fn bm(names: &[&str]) -> Bookmarks {
        let mut b = Bookmarks::default();
        for n in names {
            b.add(&p(n));
        }
        b
    }

    #[test]
    fn add_keeps_order_and_no_duplicates() {
        let mut b = bm(&["a", "b"]);
        assert_eq!(b.add(&p("a")), 0);
        assert_eq!(b.add(&p("c")), 2);
        assert_eq!(b.list.len(), 3);
        assert_eq!(b.get(2).unwrap().key, None, "added without a number");
    }

    #[test]
    fn numbers_are_yours_and_unique() {
        let mut b = bm(&["a", "b", "c"]);
        assert_eq!(b.set_key(0, Some(3)), None);
        assert_eq!(b.by_key(3), Some(0));
        // giving 3 to another takes it from the first
        assert_eq!(b.set_key(2, Some(3)), Some(0));
        assert_eq!(b.by_key(3), Some(2));
        assert_eq!(b.get(0).unwrap().key, None);
        // again to the same one: nothing taken
        assert_eq!(b.set_key(2, Some(3)), None);
        // out of range: refused
        b.set_key(1, Some(0));
        b.set_key(1, Some(10));
        assert_eq!(b.get(1).unwrap().key, None);
        b.set_key(2, None);
        assert_eq!(b.by_key(3), None);
    }

    #[test]
    fn reorder_carries_the_number() {
        let mut b = bm(&["a", "b"]);
        b.set_key(0, Some(1));
        assert_eq!(b.shift(0, 1), Some(1));
        assert_eq!(b.get(1).unwrap().root, p("a"));
        assert_eq!(b.by_key(1), Some(1), "the number moved with it");
        assert_eq!(b.shift(1, 1), None, "nothing below the last");
        assert_eq!(b.shift(0, -1), None, "nothing above the first");
    }

    #[test]
    fn remove_and_undo() {
        let mut b = bm(&["a", "b", "c"]);
        b.set_key(1, Some(5));
        b.remove(1);
        assert_eq!(b.index_of(&p("b")), None);
        assert_eq!(b.by_key(5), None);
        assert_eq!(b.undo_remove(), Some(1));
        assert_eq!(b.index_of(&p("b")), Some(1));
        assert_eq!(b.by_key(5), Some(1), "number back too");
        // its number was taken while it was gone: back without one
        b.remove(1);
        b.set_key(0, Some(5));
        assert_eq!(b.undo_remove(), Some(1));
        assert_eq!(b.get(1).unwrap().key, None);
        assert_eq!(b.by_key(5), Some(0));
        assert_eq!(b.undo_remove(), None);
    }

    #[test]
    fn names() {
        let mut b = bm(&["photos"]);
        assert_eq!(b.get(0).unwrap().name(), "photos");
        b.rename(0, Some(" Holiday "));
        assert_eq!(b.get(0).unwrap().name(), "Holiday");
        b.rename(0, Some(""));
        assert_eq!(b.get(0).unwrap().name(), "photos");
    }

    #[test]
    fn remembers_place_in_deepest_bookmark() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("photos");
        std::fs::create_dir_all(root.join("2024/raw")).unwrap();
        let mut b = Bookmarks::default();
        b.add(d.path());
        b.add(&root);
        b.visit(&root.join("2024/raw"));
        let i = b.index_of(&root).unwrap();
        assert_eq!(b.containing(&root.join("2024")), Some(i));
        assert_eq!(b.get(i).unwrap().target(), root.join("2024/raw"));
        assert_eq!(b.get(0).unwrap().at, None, "the outer bookmark didn't change");
        std::fs::remove_dir(root.join("2024/raw")).unwrap();
        assert_eq!(b.get(i).unwrap().target(), root, "a gone place falls back to the root");
    }

    #[test]
    fn follows_moves() {
        let mut b = bm(&["a/b/c"]);
        b.list[0].at = Some(p("a/b/c/d"));
        b.moved(&p("a/b"), &p("y"));
        assert_eq!(b.get(0).unwrap().root, p("y/c"));
        assert_eq!(b.get(0).unwrap().at, Some(p("y/c/d")));
    }

    #[test]
    fn saved_and_loaded() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("bookmarks.json");
        let mut b = Bookmarks::load(Some(f.clone()));
        b.add(&p("a"));
        b.add(&p("b"));
        b.set_key(1, Some(2));
        b.rename(0, Some("A"));
        let b = Bookmarks::load(Some(f));
        assert_eq!(b.list.len(), 2);
        assert_eq!(b.by_key(2), Some(1));
        assert_eq!(b.get(0).unwrap().name(), "A");
    }

    #[test]
    fn tidies_a_hand_edited_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("bookmarks.json");
        std::fs::write(&f, r#"{"list":[{"root":"/a","key":1},{"root":"/a"},{"root":"/b","key":1},{"root":"/c","key":12}]}"#).unwrap();
        let b = Bookmarks::load(Some(f));
        assert_eq!(b.list.len(), 3, "one bookmark per folder");
        assert_eq!(b.by_key(1), Some(0));
        assert_eq!(b.get(1).unwrap().key, None, "a number only once");
        assert_eq!(b.get(2).unwrap().key, None, "numbers only 1…9");
    }

    #[test]
    fn reads_the_spaces_file_once() {
        let d = tempfile::tempdir().unwrap();
        let spaces = r#"{"slots":[
            {"root":"/pinned1","at":"/pinned1/in","pinned":true,"used":5},
            null,
            {"root":"/recent_old","pinned":false,"used":1},
            {"root":"/pinned4","pinned":true,"used":2},
            {"root":"/recent_new","pinned":false,"used":9}
        ],"gaps":[1]}"#;
        std::fs::write(d.path().join("spaces.json"), spaces).unwrap();
        let f = d.path().join("bookmarks.json");
        let b = Bookmarks::load(Some(f.clone()));
        let roots: Vec<&Path> = b.list.iter().map(|b| b.root.as_path()).collect();
        assert_eq!(roots, [Path::new("/pinned1"), Path::new("/pinned4")]);
        assert_eq!(b.by_key(1), Some(0), "pinned spaces keep their numbers");
        assert_eq!(b.by_key(4), Some(1));
        assert_eq!(b.get(0).unwrap().at.as_deref(), Some(Path::new("/pinned1/in")), "and their place inside");
        assert_eq!(b.from_spaces, [PathBuf::from("/recent_old"), PathBuf::from("/recent_new")], "the others for the history, newest last");
        assert!(f.is_file(), "written, so it happens once");
        let again = Bookmarks::load(Some(f));
        assert!(again.from_spaces.is_empty());
        assert_eq!(again.list.len(), 2);
    }

    #[test]
    fn no_files_no_bookmarks() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("bookmarks.json");
        let b = Bookmarks::load(Some(f.clone()));
        assert!(b.list.is_empty());
        assert!(!f.exists(), "nothing written until something changes");
    }
}
