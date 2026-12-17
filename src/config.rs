//! `~/.config/lazyfile/config.toml`. Every setting has a default; no file is fine.
use crate::theme::IconStyle;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Deserialize, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// "nerd" (Nerd Font glyphs), "emoji" or "ascii".
    pub icons: IconStyle,
    /// Show dotfiles at start.
    pub show_hidden: bool,
    /// Which characters Shift+1…9 send: "us", "de", "fr", "uk", or nine characters.
    pub keyboard_layout: String,
    /// Folder size scanner on/off.
    pub folder_sizes: bool,
    /// Also scan network and FUSE mounts (slow).
    pub scan_network: bool,
    /// Read and ignored: the spaces are gone (a config from before still loads).
    #[serde(alias = "worklist_recent", skip_serializing)]
    #[allow(dead_code)]
    pub spaces_recent: usize,
    /// Text previews read at most this many bytes.
    pub preview_max_bytes: u64,
    /// Small pictures are enlarged to fill the preview, at most this many times;
    /// 1: never, 0: as far as the preview goes.
    pub preview_enlarge: u32,
    /// "auto", "kitty-direct" (Konsole), "kitty", "sixel", "iterm2", "halfblocks" or "none".
    pub image_protocol: String,
    /// Underline the first digit of each group of three in sizes (format "bytes").
    pub size_underline: bool,
    /// A bar left of each size: its share of the biggest item in the folder.
    pub size_bars: bool,
    /// In a git repository: marks for changed files, ignored ones dimmed, the branch.
    pub git: bool,
    /// After a name: what's unusual about its permissions (`read-only`, `executable`, …).
    pub permission_marks: bool,
    /// Two different weighty commands (trash, move, copy, undo, redo) this close (ms):
    /// the second is held back. 0 turns that off.
    pub keyboard_guard_ms: u64,
    /// Into and out of folders, the new list slides in and the old one fades out; panels ease
    /// into place when the layout changes.
    pub transitions: bool,
    /// How long going into a folder takes (ms); a layout change takes half again as long.
    pub transition_ms: u64,
    /// "magnitude" (12.3k, three significant digits, colored by unit) or "bytes".
    pub size_format: String,
    /// The search (`/`) lists at most this many paths below the folder.
    pub search_max_entries: usize,
    /// Folders where removable drives get mounted; empty: /run/media/$USER, /media/$USER,
    /// /media, /mnt.
    pub drive_roots: Vec<PathBuf>,
    /// Mount iPhones and iPads plugged in over USB (with ifuse) and list them as drives.
    pub mount_phones: bool,
    /// Started without a folder: "last" (where lazyfile was left last time) or "here"
    /// (the shell's current folder).
    pub start_in: String,
    /// Free space on a drive is drawn as low (peach) below this share, critical (red)
    /// below a third of it.
    pub drive_low_free: f64,
    /// Drives that get an index (folder sizes and stats at once on slow drives): patterns
    /// with `/` match where a drive is mounted, others its name; `*` is anything.
    pub index: Vec<String>,
    /// Hidden in every search, shown in its hidden row with counts: gitignore patterns
    /// (`obj/` everywhere) or places (`~/.claude/`).
    pub search_hide: Vec<String>,
    /// Folders the search never reads (by name): fast, but nothing is known of them.
    pub search_skip: Vec<String>,
    /// Folders `:compare` leaves out (by name, `*` for anything), besides `search_skip`:
    /// what the system keeps on a drive (the trash, the search index).
    pub compare_skip: Vec<String>,
    /// The jump list finds folders by name from an index of home and the bookmarks
    /// (`folders.rs`), walked in the background.
    pub folder_index: bool,
    /// Folder names the folder index never walks into (hidden folders never either).
    pub folder_index_skip: Vec<String>,
    /// Say when a previewed file's content is in another folder too (`dupes.rs`): files
    /// previewed, copied or moved are hashed in the background.
    pub duplicates: bool,
    /// When the trash asks first: "folders" (a folder, several items or items not in
    /// view), "multiple" (several or not in view), "always".
    pub confirm_trash: String,
    /// Quick edit opens text files up to this size.
    pub edit_max_bytes: u64,
    /// Long lines wrap in the preview and in quick edit (Alt+Z toggles).
    pub wrap: bool,
    /// "vim" (h j k l move, gg G, `/` filters, commands without Shift, but what changes
    /// files on Shift: D M C R N T), "vim-direct" (those on plain letters too) or
    /// "commander" (typing filters, commands on Shift, as in Total Commander).
    pub keys: String,
    /// What → on a file being read does: "quick" (quick edit in the preview) or
    /// "external" (the editor below).
    pub editor: String,
    /// The editor for `E` (and → with editor = "external"); empty: $VISUAL, $EDITOR, vi.
    pub editor_command: String,
    /// Keys taken away from their built-in actions (`["d", "D"]`).
    pub unbind: Vec<String>,
    /// Outside programs that preview files, before the built-in previews.
    pub previewers: Vec<crate::previewers::Previewer>,
    /// Action name → key or keys (`trash = "x"`, `rename = ["F2", "ctrl-e"]`).
    pub bindings: std::collections::BTreeMap<String, crate::keymap::Keys>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            icons: IconStyle::Nerd,
            show_hidden: true,
            keyboard_layout: "us".into(),
            folder_sizes: true,
            scan_network: false,
            spaces_recent: 6,
            preview_max_bytes: 256 * 1024,
            preview_enlarge: 4,
            image_protocol: "auto".into(),
            size_underline: true,
            size_bars: true,
            git: true,
            permission_marks: true,
            // the tests press keys faster than anyone: off there (on where tested)
            keyboard_guard_ms: if cfg!(test) { 0 } else { 500 },
            // the tests draw right after a change of folder: off there (on where tested)
            transitions: !cfg!(test),
            transition_ms: 100,
            size_format: "magnitude".into(),
            search_max_entries: 2_000_000,
            drive_roots: Vec::new(),
            mount_phones: true,
            start_in: "last".into(),
            drive_low_free: 0.15,
            index: Vec::new(),
            search_hide: Vec::new(),
            search_skip: crate::search::SKIP.iter().map(|s| s.to_string()).collect(),
            compare_skip: crate::compare::SKIP.iter().map(|s| s.to_string()).collect(),
            folder_index: true,
            folder_index_skip: crate::folders::SKIP.iter().map(|s| s.to_string()).collect(),
            duplicates: true,
            confirm_trash: "folders".into(),
            edit_max_bytes: 1024 * 1024,
            wrap: true,
            keys: "commander".into(),
            editor: "quick".into(),
            editor_command: String::new(),
            unbind: Vec::new(),
            bindings: Default::default(),
            previewers: Vec::new(),
        }
    }
}

pub fn path() -> PathBuf {
    dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("lazyfile").join("config.toml")
}

/// The config, and a warning if the file exists but can't be read.
impl Config {
    pub fn magnitude_sizes(&self) -> bool {
        self.size_format != "bytes"
    }

    /// Whether moving `n` items to the trash asks first (`elsewhere`: some not in view;
    /// `folder`: a folder among them).
    pub fn ask_trash(&self, n: usize, elsewhere: bool, folder: bool) -> bool {
        match self.confirm_trash.to_ascii_lowercase().as_str() {
            "always" => true,
            "multiple" => n > 1 || elsewhere,
            _ => n > 1 || elsewhere || folder,
        }
    }

    /// h j k l move, `/` filters ("vim" and "vim-direct").
    pub fn vim_keys(&self) -> bool {
        self.keys.eq_ignore_ascii_case("vim") || self.direct_keys()
    }

    /// keys = "vim-direct": the vim keys, and what changes files on a plain letter too
    /// (`d` trashes, `m` moves, …), without Shift.
    pub fn direct_keys(&self) -> bool {
        self.keys.eq_ignore_ascii_case("vim-direct")
    }

    /// How long panels take to ease into place when the layout changes: a bit longer than
    /// going into a folder (`transition_ms`); zero with `transitions = false`.
    pub fn layout_transition(&self) -> std::time::Duration {
        if self.transitions { std::time::Duration::from_millis(self.transition_ms * 3 / 2) } else { std::time::Duration::ZERO }
    }

    /// → on a file being read opens the external editor, not quick edit.
    pub fn external_editor(&self) -> bool {
        self.editor.eq_ignore_ascii_case("external")
    }

    /// The editor command: the config's, else $VISUAL, $EDITOR, vi (notepad on Windows).
    pub fn editor_cmd(&self) -> String {
        Some(self.editor_command.trim().to_string())
            .filter(|s| !s.is_empty())
            .or_else(|| std::env::var("VISUAL").ok().filter(|s| !s.is_empty()))
            .or_else(|| std::env::var("EDITOR").ok().filter(|s| !s.is_empty()))
            .unwrap_or_else(|| if cfg!(windows) { "notepad".into() } else { "vi".into() })
    }
}

/// Set `key = value` (value as TOML) in the config file at `p`: the line that sets it
/// before any `[section]` is replaced, else the line goes first. Nothing else changes
/// (comments and order stay); the file is made if missing.
pub fn set_line(p: &std::path::Path, key: &str, value: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(p).unwrap_or_default();
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let top = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
    let sets = |l: &str| l.trim_start().strip_prefix(key).is_some_and(|rest| rest.trim_start().starts_with('='));
    let line = format!("{key} = {value}");
    match lines[..top].iter().position(|l| sets(l)) {
        Some(i) => lines[i] = line,
        None => lines.insert(0, line),
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, lines.join("\n") + "\n")?;
    std::fs::rename(&tmp, p)
}

/// The config with every setting at its default, commented: what `:config` starts
/// from and `:config_reset` writes (the README shows it, a test keeps them alike).
pub const DEFAULT: &str = include_str!("default_config.toml");

pub fn load() -> (Config, Option<String>) {
    let p = path();
    match std::fs::read_to_string(&p) {
        Err(_) => (Config::default(), None),
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(c) => {
                let problems = crate::previewers::problems(&c.previewers);
                let warning = (!problems.is_empty()).then(|| format!("{}: {}", p.display(), problems.join("; ")));
                (c, warning)
            }
            Err(e) => (Config::default(), Some(format!("{}: {}", p.display(), e.message()))),
        },
    }
}

impl Config {
    /// The characters Shift+1 … Shift+9 produce on the configured layout.
    pub fn shift_digits(&self) -> Vec<char> {
        let layout = self.keyboard_layout.to_ascii_lowercase();
        let s = match layout.as_str() {
            "us" => "!@#$%^&*(",
            "uk" => "!\"£$%^&*(",
            "de" | "ch" | "at" => "!\"§$%&/()",
            "fr" => "1234567890",
            other if other.chars().count() == 9 => other,
            _ => "!@#$%^&*(",
        };
        s.chars().collect()
    }

    /// The jump list's key: what the key above Tab types on the layout (`` ` ``, `^` on a
    /// German one, `§` on a Swiss one, `²` on a French one).
    pub fn jump_key(&self) -> char {
        match self.keyboard_layout.to_ascii_lowercase().as_str() {
            "de" | "at" => '^',
            "ch" => '§',
            "fr" => '²',
            _ => '`',
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_file_holds_the_defaults_and_the_docs_show_it() {
        let read: Config = toml::from_str(DEFAULT).expect("reads");
        // (off in the tests only)
        let want = Config { keyboard_guard_ms: 500, transitions: true, ..Config::default() };
        assert_eq!(format!("{read:?}"), format!("{want:?}"));
        let page = include_str!("../docs/config.md");
        assert!(page.contains(&format!("```toml\n{DEFAULT}```")), "docs/config.md shows src/default_config.toml");
    }

    #[test]
    fn one_line_is_set_and_nothing_else_changes() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("lazyfile/config.toml");
        // no file yet: made
        super::set_line(&p, "confirm_trash", "\"multiple\"").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "confirm_trash = \"multiple\"\n");
        // there already: replaced in place; the same name in a section is not it
        std::fs::write(&p, "# top\nconfirm_trash = \"always\"  \nwrap = true\n[bindings]\nconfirm_trash = \"x\"\n").unwrap();
        super::set_line(&p, "confirm_trash", "\"folders\"").unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "# top\nconfirm_trash = \"folders\"\nwrap = true\n[bindings]\nconfirm_trash = \"x\"\n");
        // a key that only starts the same is another key
        std::fs::write(&p, "confirm_trash_x = 1\n").unwrap();
        super::set_line(&p, "confirm_trash", "\"multiple\"").unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().starts_with("confirm_trash = \"multiple\"\nconfirm_trash_x = 1"));
    }

    #[test]
    fn parses_and_rejects_unknown() {
        let c: Config = toml::from_str("icons = \"emoji\"\nshow_hidden = true").unwrap();
        assert_eq!(c.icons, IconStyle::Emoji);
        assert!(c.show_hidden);
        assert!(toml::from_str::<Config>("nope = 1").is_err());
    }

    #[test]
    fn layouts() {
        let mut c = Config::default();
        assert_eq!(c.shift_digits()[0], '!');
        assert_eq!(c.shift_digits()[1], '@');
        c.keyboard_layout = "de".into();
        assert_eq!(c.shift_digits()[1], '"');
        assert_eq!(c.shift_digits()[6], '/');
    }
}
