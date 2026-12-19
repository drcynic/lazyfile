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

/// Where a command is listed in the command panel (`agentic/plans/commands.md`), in this
/// order after the commands that fit the moment.
#[cfg_attr(not(test), expect(dead_code, reason = "Reading and Mouse hold only notes, shown by the command panel (stage 2)"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Area {
    Moving,
    Places,
    Selection,
    Files,
    Archives,
    TwoPanels,
    Drives,
    View,
    Reading,
    Mouse,
    App,
}

impl Area {
    /// Its heading.
    #[cfg_attr(not(test), expect(dead_code, reason = "shown by the command panel (commands.md stage 2)"))]
    pub fn title(self) -> &'static str {
        match self {
            Area::Moving => "Moving",
            Area::Places => "Places",
            Area::Selection => "Selection (kept across folders)",
            Area::Files => "Files (selection, else the focused item)",
            Area::Archives => "Archives",
            Area::TwoPanels => "Two panels",
            Area::Drives => "Drives",
            Area::View => "View",
            Area::Reading => "Reading a file",
            Area::Mouse => "Mouse",
            Area::App => "lazyfile",
        }
    }
}

/// When a command is worth suggesting: the "Here" section of the command panel lists
/// the commands one of whose conditions holds. Context only ranks and shows: a key does
/// the same everywhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    /// The focused item is a folder.
    OnFolder,
    /// The focused item is a file.
    OnFile,
    /// The focused item, or a selected one, is an archive.
    OnArchive,
    /// Something is selected.
    Selected,
    /// Selected items are in more than one folder, or not here.
    SelectedElsewhere,
    /// Two panels are open.
    TwoPanels,
    /// The shown folder is inside an archive.
    InArchive,
    /// A file is being read.
    Reading,
}

/// The facts [`When`] conditions are checked against.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Context {
    pub on_folder: bool,
    pub on_file: bool,
    pub on_archive: bool,
    pub selected: usize,
    pub selected_elsewhere: bool,
    pub two_panels: bool,
    pub in_archive: bool,
    pub reading: bool,
}

impl When {
    pub fn holds(self, c: &Context) -> bool {
        match self {
            When::OnFolder => c.on_folder,
            When::OnFile => c.on_file,
            When::OnArchive => c.on_archive,
            When::Selected => c.selected > 0,
            When::SelectedElsewhere => c.selected_elsewhere,
            When::TwoPanels => c.two_panels,
            When::InArchive => c.in_archive,
            When::Reading => c.reading,
        }
    }
}

impl Action {
    /// Where it is listed.
    pub fn area(&self) -> Area {
        area_of(self.name).unwrap_or(Area::App)
    }

    /// When it is suggested (none: never, it is always available).
    pub fn when(&self) -> &'static [When] {
        when_of(self.name)
    }

    /// It fits the moment (one of its conditions holds).
    pub fn fits(&self, c: &Context) -> bool {
        self.when().iter().any(|w| w.holds(c))
    }

    /// Other built-in keys for it (Total Commander's F keys, …), as the help shows them.
    pub fn extra_keys(&self) -> &'static [&'static str] {
        match self.name {
            "move" => &["F6"],
            "copy" => &["F5"],
            "rename" => &["F2"],
            "new_folder" => &["F7"],
            "trash" => &["del", "F8"],
            "undo" => &["ctrl-z"],
            "redo" => &["ctrl-y"],
            "quit" => &["ctrl-q", "F10"],
            "select" => &["ins"],
            "parent" => &["backspace"],
            "help" => &["F1"],
            "search" => &["/"],
            "filter" => &["type"],
            "jump" => &["`"],
            n if n.starts_with("bookmark_") => &["shift-1…9"],
            _ => &[],
        }
    }
}

/// Where each action is listed (None: an action this list forgot; a test catches it).
fn area_of(name: &str) -> Option<Area> {
    use Area::*;
    Some(match name {
        "up" | "down" | "parent" | "enter" | "open" | "top" | "bottom" | "page_up" | "page_down" | "half_page_up" | "half_page_down" | "filter" | "search" => Moving,
        "home_folder" | "back" | "forward" | "jump" | "goto" | "bookmark" => Places,
        n if n.starts_with("bookmark_") => Places,
        "select" | "select_all" => Selection,
        "move" | "copy" | "rename" | "duplicate" | "new_folder" | "new_file" | "trash" | "delete" | "undo" | "redo" | "edit" | "open_external" | "copy_paths" | "clipboard_copy" | "clipboard_paste" | "drag" | "chmod" | "snapshot" => Files,
        "zip" | "extract" | "unzip" => Archives,
        "two_panels" | "panel" | "swap_panel" | "swap_sides" | "compare" => TwoPanels,
        "index_drive" => Drives,
        "hidden" | "sort" | "invert" | "reload" | "wrap" => View,
        "command_line" | "help" | "config" | "config_reset" | "quit" => App,
        _ => return None,
    })
}

/// When each action is suggested.
fn when_of(name: &str) -> &'static [When] {
    use When::*;
    match name {
        "enter" | "open" => &[OnFolder, OnArchive],
        "move" | "copy" => &[SelectedElsewhere, TwoPanels],
        "rename" | "trash" | "copy_paths" | "clipboard_copy" | "drag" => &[Selected],
        "duplicate" | "edit" | "open_external" => &[OnFile],
        "select_all" => &[Selected],
        "zip" => &[OnFolder],
        "extract" | "unzip" => &[OnArchive, InArchive],
        "swap_sides" | "compare" => &[TwoPanels],
        "snapshot" => &[OnFolder],
        "wrap" => &[Reading],
        _ => &[],
    }
}

#[cfg_attr(not(test), expect(dead_code, reason = "shown by the command panel (commands.md stage 2)"))]
/// A row of help that isn't a command: a key that does something only in one place, or a
/// fact worth knowing. Shown with the commands of its area.
pub struct Note {
    /// As the commander scheme writes it.
    pub key: &'static str,
    pub what: &'static str,
    pub area: Area,
}

#[cfg_attr(not(test), expect(dead_code, reason = "shown by the command panel (commands.md stage 2)"))]
const fn n(key: &'static str, what: &'static str, area: Area) -> Note {
    Note { key, what, area }
}

#[cfg_attr(not(test), expect(dead_code, reason = "shown by the command panel (commands.md stage 2)"))]
pub const NOTES: &[Note] = &[
    n("esc", "Clear the filter, then the selection, then back to one panel", Area::Moving),
    n("backspace", "With a filter: deletes from it first (commander: up a folder when empty)", Area::Moving),
    n("-", "The folder before, and again back (cd -); vim keys only", Area::Places),
    n("shift-↑↓", "Extend the selection", Area::Selection),
    n("ctrl-c", "While copying: cancel", Area::Files),
    n("~1.2G", "A folder size from earlier, being counted again", Area::View),
    n("del", "In the jump list, on a drive: eject it", Area::Drives),
    n("↑↓ PgUp PgDn", "Scroll", Area::Reading),
    n("⇧↑↓", "Previous / next file, still reading", Area::Reading),
    n("→", "Quick edit (ctrl-s saves, esc done)", Area::Reading),
    n("← esc", "Back to the list", Area::Reading),
    n("click", "Focus (double: open); narrow list: switch", Area::Mouse),
    n("ctrl-click", "Toggle selection (also right click)", Area::Mouse),
    n("shift-click", "Select range", Area::Mouse),
    n("keys = …", "Config: \"commander\" (default) or \"vim\"", Area::App),
];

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

#[cfg(test)]
mod command_list {
    use super::*;

    #[test]
    fn every_action_is_explained_and_listed_somewhere() {
        for a in ACTIONS {
            assert!(a.what.len() > 3, "{}: no explanation", a.name);
            assert!(area_of(a.name).is_some(), "{}: no area", a.name);
            assert!(!a.what.ends_with('.'), "{}: rows have no full stop", a.name);
        }
        for n in NOTES {
            assert!(!n.key.is_empty() && n.what.len() > 3, "{}", n.key);
        }
    }

    /// The help window's keys, as written there ("alt-← →", "D  del  F8"), as single keys
    /// in the spelling of the action list.
    fn keys_of(written: &str) -> Vec<String> {
        let mut out = Vec::new();
        for part in written.split("  ") {
            let mut prefix = String::new();
            for tok in part.split(' ').filter(|t| !t.is_empty() && *t != "(vim)") {
                let (pre, rest) = match tok.rfind('-') {
                    Some(i) if i > 0 && i + 1 < tok.len() => (format!("{}-", &tok[..i]), &tok[i + 1..]),
                    _ => (String::new(), tok),
                };
                if !pre.is_empty() {
                    prefix = pre;
                }
                // "↑↓": two keys
                let names: Vec<&str> = match rest {
                    "↑↓" => vec!["up", "down"],
                    "←" => vec!["left"],
                    "→" => vec!["right"],
                    "PgUp" => vec!["pgup"],
                    "PgDn" => vec!["pgdn"],
                    "Home" => vec!["home"],
                    "End" => vec!["end"],
                    r => vec![r],
                };
                out.extend(names.into_iter().map(|n| format!("{prefix}{n}")));
            }
        }
        out
    }

    #[test]
    fn every_key_in_the_help_has_a_command_or_a_note() {
        let known = |k: &str| {
            ACTIONS.iter().any(|a| a.key == k || a.vim == k || a.extra_keys().contains(&k))
                || k.strip_prefix(':').is_some_and(|n| crate::command::find(n).is_some())
        };
        for (written, what) in crate::ui::dialogs::HELP {
            if written.is_empty() || NOTES.iter().any(|n| keys_of(n.key) == keys_of(written)) {
                continue;
            }
            for k in keys_of(written) {
                assert!(known(&k), "help row {written:?} ({what}): {k:?} is no command's key and no note");
            }
        }
        // and the other way: each note is in the help (until the panel replaces it)
        for n in NOTES {
            assert!(crate::ui::dialogs::HELP.iter().any(|(k, _)| keys_of(k) == keys_of(n.key)) || n.key == "esc", "note {:?} not in the help", n.key);
        }
    }

    #[test]
    fn what_fits_the_moment() {
        let fits = |c: &Context| -> Vec<&str> { ACTIONS.iter().filter(|a| a.fits(c)).map(|a| a.name).collect() };
        let nothing = fits(&Context::default());
        assert!(nothing.is_empty(), "{nothing:?}");
        let folder = fits(&Context { on_folder: true, ..Default::default() });
        assert!(folder.contains(&"zip") && folder.contains(&"enter") && !folder.contains(&"extract"), "{folder:?}");
        let archive = fits(&Context { on_file: true, on_archive: true, ..Default::default() });
        assert!(archive.contains(&"extract") && archive.contains(&"unzip"), "{archive:?}");
        let two = fits(&Context { two_panels: true, ..Default::default() });
        assert!(two.contains(&"compare") && two.contains(&"copy") && two.contains(&"move"), "{two:?}");
        let picked = fits(&Context { selected: 3, ..Default::default() });
        assert!(picked.contains(&"trash") && picked.contains(&"rename") && !picked.contains(&"copy"), "{picked:?}");
        let reading = fits(&Context { reading: true, ..Default::default() });
        assert_eq!(reading, ["wrap"]);
    }
}
