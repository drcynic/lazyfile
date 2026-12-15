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
    /// At most this many unpinned spaces (the others are replaced by newer ones).
    #[serde(alias = "worklist_recent")]
    pub spaces_recent: usize,
    /// Text previews read at most this many bytes.
    pub preview_max_bytes: u64,
    /// "auto", "kitty-direct" (Konsole), "kitty", "sixel", "iterm2", "halfblocks" or "none".
    pub image_protocol: String,
    /// Underline the first digit of each group of three in sizes (format "bytes").
    pub size_underline: bool,
    /// "magnitude" (12.3k, three significant digits, colored by unit) or "bytes".
    pub size_format: String,
    /// The search (`/`) lists at most this many paths below the folder.
    pub search_max_entries: usize,
    /// Folders where removable drives get mounted; empty: /run/media/$USER, /media/$USER,
    /// /media, /mnt.
    pub drive_roots: Vec<PathBuf>,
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
    /// Quick edit opens text files up to this size.
    pub edit_max_bytes: u64,
    /// Long lines wrap in the preview and in quick edit (Alt+Z toggles).
    pub wrap: bool,
    /// "vim" (h j k l move, gg G, `/` filters, commands without Shift) or "commander"
    /// (typing filters, commands on Shift, as in Total Commander).
    pub keys: String,
    /// What → on a file being read does: "quick" (quick edit in the preview) or
    /// "external" (the editor below).
    pub editor: String,
    /// The editor for `E` (and → with editor = "external"); empty: $VISUAL, $EDITOR, vi.
    pub editor_command: String,
    /// Keys taken away from their built-in actions (`["d", "D"]`).
    pub unbind: Vec<String>,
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
            image_protocol: "auto".into(),
            size_underline: true,
            size_format: "magnitude".into(),
            search_max_entries: 2_000_000,
            drive_roots: Vec::new(),
            drive_low_free: 0.15,
            index: Vec::new(),
            search_hide: Vec::new(),
            search_skip: crate::search::SKIP.iter().map(|s| s.to_string()).collect(),
            edit_max_bytes: 1024 * 1024,
            wrap: true,
            keys: "vim".into(),
            editor: "quick".into(),
            editor_command: String::new(),
            unbind: Vec::new(),
            bindings: Default::default(),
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

    /// h j k l move, `/` filters.
    pub fn vim_keys(&self) -> bool {
        self.keys.eq_ignore_ascii_case("vim")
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

pub fn load() -> (Config, Option<String>) {
    let p = path();
    match std::fs::read_to_string(&p) {
        Err(_) => (Config::default(), None),
        Ok(text) => match toml::from_str::<Config>(&text) {
            Ok(c) => (c, None),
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
