//! Spaces: up to nine folders you are working in, with fixed number keys.
//!
//! A space is a folder (its root) plus the place inside it where you were last, like a
//! tab. Spaces come from use: a folder becomes one when something is moved or copied
//! into it or when it is created; `W` adds the shown folder. Being inside a space keeps
//! its place up to date. Numbers stay stable: a new space takes a free slot, or the slot
//! of the least recently used unpinned space; pinned spaces are never replaced.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SLOTS: usize = 9;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Space {
    /// The space's folder.
    #[serde(alias = "path")]
    pub root: PathBuf,
    /// Where you were last inside it.
    #[serde(default)]
    pub at: Option<PathBuf>,
    pub pinned: bool,
    /// Unix seconds of the last use; orders replacement.
    pub used: i64,
}

impl Space {
    fn new(root: &Path, pinned: bool) -> Space {
        Space { root: root.to_path_buf(), at: None, pinned, used: now() }
    }

    /// Where activating the space goes: the last place if it still exists, else the root.
    pub fn target(&self) -> PathBuf {
        match &self.at {
            Some(p) if p.starts_with(&self.root) && p.is_dir() => p.clone(),
            _ => self.root.clone(),
        }
    }

    pub fn name(&self) -> String {
        self.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| self.root.display().to_string())
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Spaces {
    #[serde(alias = "slots")]
    pub slots: Vec<Option<Space>>,
    /// Empty slots the user made (removing a space, moving one away): kept free, so a
    /// space coming from use doesn't fill them. `W` or moving a space there does.
    #[serde(default)]
    pub gaps: Vec<usize>,
    #[serde(skip)]
    pub file: Option<PathBuf>,
    /// At most this many unpinned spaces.
    #[serde(skip)]
    pub recent_limit: usize,
    /// Spaces removed this session, newest last (for undo).
    #[serde(skip)]
    removed: Vec<(usize, Space)>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

#[derive(Debug, PartialEq)]
pub enum PinState {
    Added(usize),
    Pinned(usize),
    Unpinned(usize),
    Full,
}

impl Spaces {
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("spaces.json"))
    }

    pub fn load(file: Option<PathBuf>, recent_limit: usize) -> Spaces {
        let read = |f: &Path| std::fs::read_to_string(f).ok().and_then(|s| serde_json::from_str::<Spaces>(&s).ok());
        // the former worklist file is read once if there is no spaces file yet
        let old = file.as_ref().map(|f| f.with_file_name("worklist.json"));
        let mut w = file.as_deref().and_then(read).or_else(|| old.as_deref().and_then(read)).unwrap_or_default();
        w.slots.resize(SLOTS, None);
        w.file = file;
        w.recent_limit = recent_limit.min(SLOTS);
        w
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

    pub fn slot_of(&self, root: &Path) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|i| i.root == root))
    }

    pub fn get(&self, slot: usize) -> Option<&Space> {
        self.slots.get(slot).and_then(|s| s.as_ref())
    }

    pub fn used(&self) -> Vec<usize> {
        (0..SLOTS).filter(|&i| self.get(i).is_some()).collect()
    }

    /// The space `p` is in (the deepest root containing it).
    pub fn containing(&self, p: &Path) -> Option<usize> {
        (0..SLOTS).filter(|&i| self.get(i).is_some_and(|s| p.starts_with(&s.root))).max_by_key(|&i| self.get(i).map(|s| s.root.as_os_str().len()).unwrap_or(0))
    }

    /// A slot for a new space: a free one (not a gap), else the least recently used
    /// unpinned one. Added on purpose (`W`, `pinned`): a gap too, before replacing.
    fn free_slot(&self, pinned: bool) -> Option<usize> {
        let unpinned: Vec<usize> = (0..SLOTS).filter(|&i| self.get(i).is_some_and(|it| !it.pinned)).collect();
        let lru = unpinned.iter().copied().min_by_key(|&i| self.get(i).map(|it| it.used).unwrap_or(0));
        if !pinned && unpinned.len() >= self.recent_limit.max(1) {
            return lru;
        }
        let free = |gap: bool| (0..SLOTS).find(|&i| self.slots[i].is_none() && self.gaps.contains(&i) == gap);
        free(false).or_else(|| if pinned { free(true) } else { None }).or(lru)
    }

    /// Slot `i` holds a space now: it is no gap any more.
    fn filled(&mut self, i: usize) {
        self.gaps.retain(|&g| g != i);
    }

    /// A folder was used as a target: add it as a space or refresh it.
    pub fn touch(&mut self, root: &Path) {
        if let Some(i) = self.slot_of(root) {
            if let Some(it) = self.slots[i].as_mut() {
                it.used = now();
            }
        } else if let Some(i) = self.free_slot(false) {
            self.slots[i] = Some(Space::new(root, false));
            self.filled(i);
        }
        self.save();
    }

    /// Being at `p`: the space containing it remembers the place.
    pub fn visit(&mut self, p: &Path) {
        if let Some(i) = self.containing(p)
            && let Some(s) = self.slots[i].as_mut()
            && s.at.as_deref() != Some(p)
        {
            s.at = Some(p.to_path_buf());
            s.used = now();
            self.save();
        }
    }

    /// `W`: not a space → added (pinned); a space → pin / unpin.
    pub fn toggle_pin(&mut self, root: &Path) -> PinState {
        let state = match self.slot_of(root) {
            Some(i) => {
                let it = self.slots[i].as_mut().expect("slot");
                it.pinned = !it.pinned;
                if it.pinned { PinState::Pinned(i) } else { PinState::Unpinned(i) }
            }
            None => match self.free_slot(true) {
                Some(i) => {
                    self.slots[i] = Some(Space::new(root, true));
                    self.filled(i);
                    PinState::Added(i)
                }
                None => PinState::Full,
            },
        };
        self.save();
        state
    }

    /// Remove the space in `slot`; [`Spaces::undo_remove`] brings it back.
    pub fn remove(&mut self, slot: usize) {
        if let Some(sp) = self.slots.get_mut(slot).and_then(|s| s.take()) {
            self.removed.push((slot, sp));
            self.gaps.push(slot);
            self.save();
        }
    }

    /// Bring the last removed space back, in its slot if free (else the first free one).
    /// Returns the slot.
    pub fn undo_remove(&mut self) -> Option<usize> {
        let (slot, sp) = self.removed.pop()?;
        if self.slot_of(&sp.root).is_some() {
            return self.undo_remove();
        }
        let slot = if self.slots[slot].is_none() { slot } else { (0..SLOTS).find(|&i| self.slots[i].is_none())? };
        self.slots[slot] = Some(sp);
        self.filled(slot);
        self.save();
        Some(slot)
    }

    /// Move the space in `slot` one slot up (`-1`) or down (`1`), swapping with what is
    /// there (also an empty slot): its number changes. Returns the new slot. Moving
    /// into an empty slot leaves a gap behind.
    pub fn shift(&mut self, slot: usize, dir: isize) -> Option<usize> {
        let to = slot.checked_add_signed(dir).filter(|&t| t < SLOTS)?;
        self.slots.get(slot)?.as_ref()?;
        if self.slots[to].is_none() {
            self.filled(to);
            self.gaps.push(slot);
        }
        self.slots.swap(slot, to);
        self.save();
        Some(to)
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
        for it in self.slots.iter_mut().flatten() {
            changed |= follow(&mut it.root);
            if let Some(at) = it.at.as_mut() {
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

    fn sp(limit: usize) -> Spaces {
        Spaces::load(None, limit)
    }

    #[test]
    fn slots_stay_stable() {
        let mut w = sp(3);
        w.touch(Path::new("/a"));
        w.touch(Path::new("/b"));
        w.touch(Path::new("/c"));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        w.slots[0].as_mut().unwrap().used = 1;
        w.touch(Path::new("/d"));
        assert_eq!(w.slot_of(Path::new("/d")), Some(0));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        assert_eq!(w.slot_of(Path::new("/a")), None);
    }

    #[test]
    fn pinned_never_replaced() {
        let mut w = sp(1);
        assert_eq!(w.toggle_pin(Path::new("/p")), PinState::Added(0));
        w.touch(Path::new("/a"));
        w.touch(Path::new("/b"));
        assert_eq!(w.slot_of(Path::new("/p")), Some(0));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        assert_eq!(w.slot_of(Path::new("/a")), None);
        assert_eq!(w.toggle_pin(Path::new("/p")), PinState::Unpinned(0));
        assert_eq!(w.slot_of(Path::new("/p")), Some(0), "unpinning keeps the space");
    }

    #[test]
    fn full_of_pins() {
        let mut w = sp(3);
        for i in 0..SLOTS {
            w.toggle_pin(&PathBuf::from(format!("/p{i}")));
        }
        assert_eq!(w.toggle_pin(Path::new("/x")), PinState::Full);
        w.touch(Path::new("/y"));
        assert_eq!(w.slot_of(Path::new("/y")), None);
    }

    #[test]
    fn remembers_place_deepest_space() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("photos");
        std::fs::create_dir_all(root.join("2024/raw")).unwrap();
        let mut w = sp(3);
        w.touch(&root);
        w.touch(d.path());
        w.visit(&root.join("2024/raw"));
        let i = w.slot_of(&root).unwrap();
        assert_eq!(w.containing(&root.join("2024")), Some(i));
        assert_eq!(w.get(i).unwrap().target(), root.join("2024/raw"));
        // the outer space didn't change
        assert_eq!(w.get(w.slot_of(d.path()).unwrap()).unwrap().at, None);
        std::fs::remove_dir(root.join("2024/raw")).unwrap();
        assert_eq!(w.get(i).unwrap().target(), root, "a gone place falls back to the root");
    }

    #[test]
    fn reorder_and_undo_remove() {
        let mut w = sp(5);
        w.touch(Path::new("/a"));
        w.touch(Path::new("/b"));
        assert_eq!(w.shift(0, 1), Some(1));
        assert_eq!(w.slot_of(Path::new("/a")), Some(1));
        assert_eq!(w.slot_of(Path::new("/b")), Some(0));
        // into an empty slot
        assert_eq!(w.shift(1, 1), Some(2));
        assert!(w.get(1).is_none());
        assert_eq!(w.shift(0, -1), None, "nothing above slot 1");
        w.remove(2);
        assert_eq!(w.slot_of(Path::new("/a")), None);
        assert_eq!(w.undo_remove(), Some(2));
        assert_eq!(w.slot_of(Path::new("/a")), Some(2));
        assert_eq!(w.undo_remove(), None);
    }

    #[test]
    fn follows_moves() {
        let mut w = sp(3);
        w.touch(Path::new("/a/b/c"));
        w.moved(Path::new("/a/b"), Path::new("/x"));
        assert_eq!(w.slot_of(Path::new("/x/c")), Some(0));
    }

    #[test]
    fn gaps_made_by_hand_stay_free() {
        let mut w = Spaces { slots: vec![None; SLOTS], recent_limit: SLOTS, ..Default::default() };
        let p = |n: &str| PathBuf::from(format!("/x/{n}"));
        w.touch(&p("a"));
        w.touch(&p("b"));
        assert_eq!(w.used(), [0, 1]);
        // b moves down two: slots 1 and 2 behind it are gaps
        w.shift(1, 1);
        w.shift(2, 1);
        assert_eq!(w.slot_of(&p("b")), Some(3));
        // a space from use skips the gaps
        w.touch(&p("c"));
        assert_eq!(w.slot_of(&p("c")), Some(4));
        // removing leaves a gap too
        w.remove(0);
        w.touch(&p("d"));
        assert_eq!(w.slot_of(&p("d")), Some(5));
        // W (added on purpose) takes a free slot first, then a gap
        for n in ["e", "f", "g", "h"] {
            w.toggle_pin(&p(n));
        }
        assert_eq!(w.slot_of(&p("h")), Some(0), "slots 6-8 first, then the first gap");
        // moving a space into a gap fills it
        assert!(!w.gaps.contains(&3) && w.gaps.contains(&1));
    }

    #[test]
    fn reads_old_worklist() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("worklist.json"), r#"{"slots":[{"path":"/old","pinned":true,"used":5}]}"#).unwrap();
        let w = Spaces::load(Some(d.path().join("spaces.json")), 3);
        assert_eq!(w.get(0).unwrap().root, PathBuf::from("/old"));
        assert!(w.get(0).unwrap().pinned);
    }
}
