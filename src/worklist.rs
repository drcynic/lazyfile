//! The worklist: up to nine target folders with fixed number keys.
//!
//! Folders land here when something is created in, copied or moved into them, or when
//! they are pinned. Numbers stay stable: a new folder takes a free slot, or the slot
//! of the least recently used unpinned folder. Pinned folders are never replaced.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SLOTS: usize = 9;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub pinned: bool,
    /// Unix seconds of the last use; orders replacement.
    pub used: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Worklist {
    pub slots: Vec<Option<Item>>,
    #[serde(skip)]
    pub file: Option<PathBuf>,
    /// At most this many unpinned folders.
    #[serde(skip)]
    pub recent_limit: usize,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl Worklist {
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("worklist.json"))
    }

    pub fn load(file: Option<PathBuf>, recent_limit: usize) -> Worklist {
        let mut w: Worklist = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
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

    pub fn slot_of(&self, p: &Path) -> Option<usize> {
        self.slots.iter().position(|s| s.as_ref().is_some_and(|i| i.path == p))
    }

    pub fn get(&self, slot: usize) -> Option<&Item> {
        self.slots.get(slot).and_then(|s| s.as_ref())
    }

    /// A slot for a new folder: a free one, else the least recently used unpinned one.
    /// Unpinned folders are kept to `recent_limit` unless `pinned`.
    fn free_slot(&self, pinned: bool) -> Option<usize> {
        let unpinned: Vec<usize> = (0..SLOTS).filter(|&i| self.get(i).is_some_and(|it| !it.pinned)).collect();
        let lru = unpinned.iter().copied().min_by_key(|&i| self.get(i).map(|it| it.used).unwrap_or(0));
        if !pinned && unpinned.len() >= self.recent_limit.max(1) {
            return lru;
        }
        (0..SLOTS).find(|&i| self.slots[i].is_none()).or(lru)
    }

    /// A folder was used as a target: add it or refresh it.
    pub fn touch(&mut self, p: &Path) {
        if let Some(i) = self.slot_of(p) {
            if let Some(it) = self.slots[i].as_mut() {
                it.used = now();
            }
        } else if let Some(i) = self.free_slot(false) {
            self.slots[i] = Some(Item { path: p.to_path_buf(), pinned: false, used: now() });
        }
        self.save();
    }

    /// Not in the list → pinned; unpinned → pinned; pinned → removed. Returns the new state.
    pub fn toggle_pin(&mut self, p: &Path) -> PinState {
        let state = match self.slot_of(p) {
            Some(i) => {
                let it = self.slots[i].as_mut().expect("slot");
                if it.pinned {
                    self.slots[i] = None;
                    PinState::Removed
                } else {
                    it.pinned = true;
                    PinState::Pinned(i)
                }
            }
            None => match self.free_slot(true) {
                Some(i) => {
                    self.slots[i] = Some(Item { path: p.to_path_buf(), pinned: true, used: now() });
                    PinState::Pinned(i)
                }
                None => PinState::Full,
            },
        };
        self.save();
        state
    }

    /// Put `p` pinned into a given slot (replacing what was there).
    pub fn pin_at(&mut self, p: &Path, slot: usize) {
        if let Some(old) = self.slot_of(p) {
            self.slots[old] = None;
        }
        self.slots[slot] = Some(Item { path: p.to_path_buf(), pinned: true, used: now() });
        self.save();
    }

    /// Paths moved or renamed: follow them.
    pub fn moved(&mut self, from: &Path, to: &Path) {
        let mut changed = false;
        for it in self.slots.iter_mut().flatten() {
            if let Ok(rest) = it.path.strip_prefix(from) {
                it.path = to.join(rest);
                changed = true;
            }
        }
        if changed {
            self.save();
        }
    }
}

#[derive(Debug, PartialEq)]
pub enum PinState {
    Pinned(usize),
    Removed,
    Full,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wl(limit: usize) -> Worklist {
        Worklist::load(None, limit)
    }

    #[test]
    fn slots_stay_stable() {
        let mut w = wl(3);
        w.touch(Path::new("/a"));
        w.touch(Path::new("/b"));
        w.touch(Path::new("/c"));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        // /a is the oldest; make /b and /c newer
        w.slots[0].as_mut().unwrap().used = 1;
        w.touch(Path::new("/d"));
        assert_eq!(w.slot_of(Path::new("/d")), Some(0));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        assert_eq!(w.slot_of(Path::new("/a")), None);
    }

    #[test]
    fn pinned_never_replaced() {
        let mut w = wl(1);
        assert_eq!(w.toggle_pin(Path::new("/p")), PinState::Pinned(0));
        w.touch(Path::new("/a"));
        w.touch(Path::new("/b"));
        assert_eq!(w.slot_of(Path::new("/p")), Some(0));
        assert_eq!(w.slot_of(Path::new("/b")), Some(1));
        assert_eq!(w.slot_of(Path::new("/a")), None);
        assert_eq!(w.toggle_pin(Path::new("/p")), PinState::Removed);
        assert_eq!(w.slot_of(Path::new("/p")), None);
    }

    #[test]
    fn full_of_pins() {
        let mut w = wl(3);
        for i in 0..SLOTS {
            w.toggle_pin(&PathBuf::from(format!("/p{i}")));
        }
        assert_eq!(w.toggle_pin(Path::new("/x")), PinState::Full);
        w.touch(Path::new("/y"));
        assert_eq!(w.slot_of(Path::new("/y")), None);
    }

    #[test]
    fn follows_moves() {
        let mut w = wl(3);
        w.touch(Path::new("/a/b/c"));
        w.moved(Path::new("/a/b"), Path::new("/x"));
        assert_eq!(w.slot_of(Path::new("/x/c")), Some(0));
    }

    #[test]
    fn persists() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("w.json");
        let mut w = Worklist::load(Some(f.clone()), 3);
        w.toggle_pin(Path::new("/p"));
        let w2 = Worklist::load(Some(f), 3);
        assert!(w2.get(0).unwrap().pinned);
    }
}
