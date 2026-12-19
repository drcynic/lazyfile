//! Named actions and the keys the config binds to them (`[bindings]`, `unbind`).
//!
//! A binding translates the pressed key into the action's built-in key (as in the
//! commander scheme), which then goes through the normal key handling, skipping the vim
//! scheme's translation. Only in the list (and while reading a file).
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::{BTreeMap, HashMap};

/// An action: its name in the config, its key in the commander scheme, its key in the
/// vim scheme (for the docs and the conflict warnings; "" if the same or none), what it
/// does.
pub struct Action {
    pub name: &'static str,
    pub key: &'static str,
    pub vim: &'static str,
    pub what: &'static str,
}

const fn a(name: &'static str, key: &'static str, vim: &'static str, what: &'static str) -> Action {
    Action { name, key, vim, what }
}

/// Every action a key can be bound to. `filter` has no key of its own in the commander
/// scheme, `jump` (the key above Tab) and `bookmark_1`…`bookmark_9` (`Shift+1…9`) in
/// neither: they are done directly.
pub const ACTIONS: &[Action] = &[
    a("up", "up", "k", "Move up"),
    a("down", "down", "j", "Move down"),
    a("parent", "left", "h", "Parent folder"),
    a("enter", "right", "l", "Into the folder, or read the file"),
    a("open", "enter", "", "Open the folder, or the file with its app"),
    a("top", "home", "gg", "First row"),
    a("bottom", "end", "G", "Last row"),
    a("page_up", "pgup", "", "A page up"),
    a("page_down", "pgdn", "", "A page down"),
    a("half_page_up", "", "ctrl-u", "Half a page up"),
    a("half_page_down", "", "ctrl-d", "Half a page down"),
    a("home_folder", "~", "", "Home folder"),
    a("back", "alt-left", "H", "Back through the folders visited"),
    a("forward", "alt-right", "L", "Forward through the folders visited"),
    a("jump", "", "", "The jump list: bookmarks, drives, recent folders"),
    a("filter", "", "/", "Start typing into the quick filter"),
    a("search", "ctrl-f", "", "Search below this folder"),
    a("goto", "G", "ctrl-l", "Go to a path"),
    a("command_line", ":", "", "Command line"),
    a("help", "?", "", "Help"),
    a("bookmark_1", "", "", "Go to bookmark 1"),
    a("bookmark_2", "", "", "Go to bookmark 2"),
    a("bookmark_3", "", "", "Go to bookmark 3"),
    a("bookmark_4", "", "", "Go to bookmark 4"),
    a("bookmark_5", "", "", "Go to bookmark 5"),
    a("bookmark_6", "", "", "Go to bookmark 6"),
    a("bookmark_7", "", "", "Go to bookmark 7"),
    a("bookmark_8", "", "", "Go to bookmark 8"),
    a("bookmark_9", "", "", "Go to bookmark 9"),
    a("bookmark", "W", "W", "Bookmark the focused folder (on a file: this one)"),
    a("select", "space", "", "Toggle select and move down"),
    a("select_all", "A", "a", "Select all matches (again: none)"),
    a("move", "M", "", "Move the selection here (or to the other of two panels)"),
    a("copy", "C", "", "Copy the selection here (or to the other of two panels)"),
    a("rename", "R", "", "Rename"),
    a("duplicate", "", "", "A copy beside it, under a name you give"),
    a("compare", "", "", "Compare the two panels' folders"),
    a("config", "", "", "Open the config file in quick edit (made with every default, commented, if there's none)"),
    a("config_reset", "", "", "The config file back to the defaults (the old one is kept for undo)"),
    a("snapshot", "", "", "A snapshot of the focused folder (names, sizes, dates, checksums), written beside it"),
    a("new_folder", "N", "", "New folder"),
    a("new_file", "T", "", "New file"),
    a("trash", "D", "", "Move to the trash"),
    a("delete", "shift-del", "", "Delete for good (asks)"),
    a("undo", "U", "u", "Undo"),
    a("redo", "Y", "y", "Redo"),
    a("edit", "E", "e", "Edit in the external editor"),
    a("open_external", "O", "o", "Open with the default app"),
    a("copy_paths", "P", "p", "Copy the paths to the clipboard"),
    a("clipboard_copy", "ctrl-c", "", "Copy the files to the clipboard"),
    a("clipboard_paste", "ctrl-v", "", "Paste files from the clipboard here"),
    a("drag", "ctrl-g", "", "Drag the files into other apps"),
    a("hidden", "H", ".", "Show / hide hidden files"),
    a("sort", "S", "s", "Sort by name / date / size / type"),
    a("invert", "I", "i", "Invert the sort"),
    a("reload", "ctrl-r", "", "Reload"),
    a("wrap", "alt-z", "w", "Long lines wrap in the preview"),
    a("two_panels", "tab", "", "Two panels (the focused folder on the right); with two: switch lists"),
    a("panel", "ctrl-left", "", "Two panels: the other list on the left"),
    // (named when it swapped the lists; kept so configs keep working)
    a("swap_panel", "ctrl-right", "", "Two panels: the other list on the right"),
    a("swap_sides", "ctrl-x", "", "Two panels: swap their sides (the active list keeps its folder)"),
    a("quit", "Q", "q", "Quit"),
    // without a key: commands (`:index_drive`), which can be bound
    a("index_drive", "", "", "Count this drive in full and keep an index of it"),
    a("zip", "", "", "Each folder into a zip beside it (checked), the folder to the trash"),
    a("extract", "", "", "Unpack each archive beside it (zip, tar, tar.gz); the archive stays"),
    a("unzip", "", "", "Unpack each archive beside it, then the archive to the trash (the way back from zip)"),
    a("chmod", "", "", "Change permissions: 644, +x, g-w, a+rX (-R: everything inside)"),
];

impl Action {
    /// What doing this action means (for a bound key or a named command).
    pub fn target(&self) -> Option<Target> {
        Some(match self.name {
            "filter" => Target::Filter,
            "jump" => Target::Jump,
            n if n.starts_with("bookmark_") => Target::Bookmark(n[9..].parse::<u8>().unwrap_or(1)),
            n if self.key.is_empty() => Target::Named(n),
            _ => Target::Key(parse(self.key).ok()?),
        })
    }

    /// The key shown for it in the scheme in use (`direct`: keys = "vim-direct").
    pub fn shown_key(&self, vim: bool, direct: bool) -> &'static str {
        match direct_key(self.name) {
            Some(k) if vim && direct => k,
            _ if vim && !self.vim.is_empty() => self.vim,
            _ => self.key,
        }
    }
}

/// What changes files, on Shift in the vim scheme (as in the commander one): a plain
/// letter slips in too easily. keys = "vim-direct" takes the plain letter for them.
pub fn direct_key(action: &str) -> Option<&'static str> {
    Some(match action {
        "trash" => "d",
        "move" => "m",
        "copy" => "c",
        "rename" => "r",
        "new_folder" => "n",
        "new_file" => "t",
        _ => return None,
    })
}

/// What a bound key does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Target {
    /// The action's built-in key, handled as if pressed (without the vim translation).
    Key(KeyEvent),
    /// Start typing into the quick filter.
    Filter,
    /// Go to the bookmark with number n (1…9).
    Bookmark(u8),
    /// Open the jump list (its key depends on the keyboard layout).
    Jump,
    /// An action without a key (a command), by name.
    Named(&'static str),
}

/// A binding in the config: one key or several.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(untagged)]
pub enum Keys {
    One(String),
    Many(Vec<String>),
}

impl Keys {
    fn list(&self) -> Vec<&str> {
        match self {
            Keys::One(k) => vec![k.as_str()],
            Keys::Many(v) => v.iter().map(String::as_str).collect(),
        }
    }
}

/// The bindings and unbound keys of the config, and what was wrong with them.
#[derive(Default)]
pub struct Keymap {
    bound: HashMap<(KeyCode, KeyModifiers), (Target, &'static str)>,
    unbound: Vec<(KeyCode, KeyModifiers)>,
    /// Shown at start, as for a broken config.
    pub warnings: Vec<String>,
    /// (key as written, action name), for the help.
    pub shown: Vec<(String, &'static str)>,
}

impl Keymap {
    pub fn new(bindings: &BTreeMap<String, Keys>, unbind: &[String], vim: bool, direct: bool) -> Keymap {
        let mut m = Keymap::default();
        for (name, keys) in bindings {
            // (the names before bookmarks: `space_1`…, `pin`, `history`)
            let name = match name.as_str() {
                "pin" => "bookmark".to_string(),
                "history" => "jump".to_string(),
                _ => name.strip_prefix("space_").map_or_else(|| name.clone(), |n| format!("bookmark_{n}")),
            };
            let Some(action) = ACTIONS.iter().find(|a| a.name == name) else {
                m.warnings.push(format!("bindings: no action \"{name}\" (see the README for the list)"));
                continue;
            };
            let Some(target) = action.target() else { continue };
            for written in keys.list() {
                let key = match parse(written) {
                    Ok(k) => norm(k),
                    Err(e) => {
                        m.warnings.push(format!("bindings.{name}: {e}"));
                        continue;
                    }
                };
                if let Some((_, other)) = m.bound.get(&key) {
                    m.warnings.push(format!("bindings: \"{written}\" is bound to both {other} and {name} ({name} wins)"));
                } else if let Some(other) = builtin_owner(key, vim, direct).filter(|o| *o != name) {
                    m.warnings.push(format!("bindings: \"{written}\" was {other}; now it's {name}"));
                }
                m.bound.insert(key, (target, action.name));
                m.shown.push((written.to_string(), action.name));
            }
        }
        for written in unbind {
            match parse(written) {
                Ok(k) => m.unbound.push(norm(k)),
                Err(e) => m.warnings.push(format!("unbind: {e}")),
            }
        }
        m
    }

    /// What the pressed key is bound to, if anything.
    pub fn lookup(&self, k: &KeyEvent) -> Option<Target> {
        self.bound.get(&norm(*k)).map(|(t, _)| *t)
    }

    /// The pressed key was unbound (and isn't bound to something else).
    pub fn is_unbound(&self, k: &KeyEvent) -> bool {
        self.unbound.contains(&norm(*k))
    }
}

/// The action a key does without bindings, in the scheme in use.
fn builtin_owner(key: (KeyCode, KeyModifiers), vim: bool, direct: bool) -> Option<&'static str> {
    ACTIONS.iter().find_map(|a| {
        let own = a.shown_key(vim, direct);
        (parse(own).ok().map(norm) == Some(key)).then_some(a.name)
    })
}

/// A key as compared: Shift folded into the character (`R`, not Shift+r), Shift dropped
/// from other characters (`?` arrives with or without it); kept on digits (Shift+1 as
/// some terminals report it is not 1).
fn norm(k: KeyEvent) -> (KeyCode, KeyModifiers) {
    match k.code {
        KeyCode::Char(c) if c.is_ascii_digit() => (k.code, k.modifiers),
        KeyCode::Char(c) => {
            let shift = k.modifiers.contains(KeyModifiers::SHIFT);
            let c = if shift && c.is_ascii_lowercase() { c.to_ascii_uppercase() } else { c };
            (KeyCode::Char(c), k.modifiers - KeyModifiers::SHIFT)
        }
        // Shift+Tab: with or without Shift reported
        KeyCode::BackTab => (k.code, k.modifiers - KeyModifiers::SHIFT),
        _ => (k.code, k.modifiers),
    }
}

/// A key as written in the config: `x`, `X`, `ctrl-x`, `alt-x`, `shift-x`, `F2`, `enter`,
/// `esc`, `tab`, `space`, `backspace`, `del`, `ins`, `left`, `right`, `up`, `down`,
/// `home`, `end`, `pgup`, `pgdn`, `-`.
pub fn parse(s: &str) -> Result<KeyEvent, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty key".into());
    }
    let mut mods = KeyModifiers::NONE;
    let mut rest = s;
    loop {
        let lower = rest.to_ascii_lowercase();
        let (m, len) = if lower.starts_with("ctrl-") {
            (KeyModifiers::CONTROL, 5)
        } else if lower.starts_with("alt-") {
            (KeyModifiers::ALT, 4)
        } else if lower.starts_with("shift-") {
            (KeyModifiers::SHIFT, 6)
        } else {
            break;
        };
        if rest.len() == len {
            break;
        }
        mods |= m;
        rest = &rest[len..];
    }
    let mut chars = rest.chars();
    let code = match (chars.next(), chars.next()) {
        (Some(c), None) => {
            if c.is_ascii_uppercase() {
                mods |= KeyModifiers::SHIFT;
            }
            if mods.contains(KeyModifiers::SHIFT) && c.is_ascii_lowercase() {
                KeyCode::Char(c.to_ascii_uppercase())
            } else {
                KeyCode::Char(c)
            }
        }
        _ => match rest.to_ascii_lowercase().as_str() {
            "enter" | "return" => KeyCode::Enter,
            "esc" | "escape" => KeyCode::Esc,
            // Shift+Tab arrives as BackTab
            "tab" if mods.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
            "backtab" => {
                mods |= KeyModifiers::SHIFT;
                KeyCode::BackTab
            }
            "tab" => KeyCode::Tab,
            "space" => KeyCode::Char(' '),
            "backspace" | "bksp" => KeyCode::Backspace,
            "del" | "delete" => KeyCode::Delete,
            "ins" | "insert" => KeyCode::Insert,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pgup" | "pageup" => KeyCode::PageUp,
            "pgdn" | "pagedown" => KeyCode::PageDown,
            f if f.starts_with('f') && f[1..].parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) => KeyCode::F(f[1..].parse().unwrap_or(1)),
            _ => return Err(format!("don't know the key \"{s}\"")),
        },
    };
    Ok(KeyEvent::new(code, mods))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(toml: &str, vim: bool) -> Keymap {
        #[derive(serde::Deserialize)]
        struct C {
            #[serde(default)]
            bindings: BTreeMap<String, Keys>,
            #[serde(default)]
            unbind: Vec<String>,
        }
        let c: C = toml::from_str(toml).unwrap();
        Keymap::new(&c.bindings, &c.unbind, vim, false)
    }

    #[test]
    fn what_changes_files_is_on_shift_unless_vim_direct() {
        let trash = ACTIONS.iter().find(|a| a.name == "trash").unwrap();
        assert_eq!((trash.shown_key(false, false), trash.shown_key(true, false), trash.shown_key(true, true)), ("D", "D", "d"));
        let sort = ACTIONS.iter().find(|a| a.name == "sort").unwrap();
        assert_eq!((sort.shown_key(true, false), sort.shown_key(true, true)), ("s", "s"), "the rest as before");
        // binding d: free in the vim keys now, trash's in vim-direct
        let toml = "[bindings]\nsort = \"d\"\n";
        let c: std::collections::BTreeMap<String, Keys> = toml::from_str::<toml::Table>(toml).unwrap()["bindings"].clone().try_into().unwrap();
        assert!(Keymap::new(&c, &[], true, false).warnings.is_empty());
        assert!(Keymap::new(&c, &[], true, true).warnings.iter().any(|w| w.contains("was trash")));
    }

    #[test]
    fn the_readme_knows_every_action_and_its_config_example_reads() {
        let readme = include_str!("../README.md");
        for a in ACTIONS.iter().filter(|a| !a.name.starts_with("bookmark_") || a.name == "bookmark_1") {
            assert!(readme.contains(&format!("| `{}`", a.name)), "README: no row for {}", a.name);
        }
        // the config example under "Files & configuration"
        let from = readme.find("keys = \"commander\"        #").expect("config example");
        let start = readme[..from].rfind("```toml").expect("its start") + 7;
        let end = start + readme[start..].find("```").expect("its end");
        let cfg: Result<crate::config::Config, _> = toml::from_str(&readme[start..end]);
        assert!(cfg.is_ok(), "README config example: {:?}", cfg.err());
    }

    #[test]
    fn keys_are_read() {
        assert_eq!(norm(parse("ctrl-x").unwrap()), (KeyCode::Char('x'), KeyModifiers::CONTROL));
        assert_eq!(norm(parse("X").unwrap()), (KeyCode::Char('X'), KeyModifiers::NONE));
        assert_eq!(norm(parse("shift-x").unwrap()), norm(parse("X").unwrap()));
        assert_eq!(parse("F2").unwrap().code, KeyCode::F(2));
        assert_eq!(parse("alt-left").unwrap(), KeyEvent::new(KeyCode::Left, KeyModifiers::ALT));
        assert_eq!(parse("shift-del").unwrap(), KeyEvent::new(KeyCode::Delete, KeyModifiers::SHIFT));
        assert_eq!(parse("-").unwrap().code, KeyCode::Char('-'));
        assert_eq!(parse("space").unwrap().code, KeyCode::Char(' '));
        // Shift+Tab arrives as BackTab, with Shift or without
        assert_eq!(norm(parse("shift-tab").unwrap()), (KeyCode::BackTab, KeyModifiers::NONE));
        assert_eq!(norm(parse("backtab").unwrap()), norm(KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE)));
        assert!(parse("hyper-q").is_err() && parse("").is_err());
    }

    #[test]
    fn every_action_has_a_working_key() {
        for a in ACTIONS {
            // key-less actions are commands: they still do something
            assert!(a.key.is_empty() || parse(a.key).is_ok(), "{}: {}", a.name, a.key);
            assert!(a.target().is_some(), "{}: does nothing", a.name);
        }
        let mut names: Vec<_> = ACTIONS.iter().map(|a| a.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ACTIONS.len(), "names are unique");
    }

    #[test]
    fn bindings_translate_and_warn() {
        let m = map("unbind = [\"d\"]\n[bindings]\ntrash = \"x\"\nrename = [\"F2\", \"ctrl-e\"]\nfilter = \"f\"\nspace_3 = \"alt-3\"\n", true);
        assert_eq!(m.lookup(&KeyEvent::new(KeyCode::Char('x'), KeyModifiers::NONE)), Some(Target::Key(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT))));
        assert!(m.lookup(&KeyEvent::new(KeyCode::Char('e'), KeyModifiers::CONTROL)).is_some());
        assert_eq!(m.lookup(&KeyEvent::new(KeyCode::Char('f'), KeyModifiers::NONE)), Some(Target::Filter));
        assert_eq!(m.lookup(&KeyEvent::new(KeyCode::Char('3'), KeyModifiers::ALT)), Some(Target::Bookmark(3)), "the old name still works");
        assert!(m.is_unbound(&KeyEvent::new(KeyCode::Char('d'), KeyModifiers::NONE)));
        // F2 was rename already: no warning; nothing else clashes
        assert!(m.warnings.is_empty(), "{:?}", m.warnings);

        let m = map("[bindings]\ntrash = \"j\"\nnope = \"z\"\nquit = \"hyper-q\"\n", true);
        assert_eq!(m.warnings.len(), 3, "{:?}", m.warnings);
        assert!(m.warnings[0].contains("no action \"nope\""));
        assert!(m.warnings[1].contains("hyper-q"));
        assert!(m.warnings[2].contains("was down"), "j moves down in the vim keys");

        let m = map("[bindings]\ntrash = \"x\"\nquit = \"x\"\n", false);
        assert!(m.warnings.iter().any(|w| w.contains("both")));
    }
}
