//! What's kept between runs that isn't a setting: the toggles as left, the history, the
//! two panels. Written when lazyfile quits, read when it starts; a missing or broken file
//! is an empty session (the config's values then).

use crate::listing::Sort;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Session {
    /// Hidden files shown (None: never toggled, the config decides).
    pub show_hidden: Option<bool>,
    pub sort: Option<Sort>,
    /// Long lines wrap in the preview.
    pub wrap: Option<bool>,
    /// The folders visited, oldest first (the last one is where lazyfile was left).
    pub history: Vec<PathBuf>,
    /// The search's list of what's hidden was open.
    pub search_hidden_open: bool,
    /// Two panels were open: the other list.
    pub panel: Option<PanelState>,
    /// Where two panels were last (they open there again).
    pub last_panel: Option<PathBuf>,
    /// The active list was the left one when two panels were last open (they open on
    /// those sides again).
    pub last_active_left: Option<bool>,
    /// The named commands run from `:`, the last one last (the list shows them first).
    pub commands: Vec<String>,
    /// How often and when each named command ran (the command panel's recent list).
    pub command_runs: Vec<crate::command::Use>,
    /// The lines run from `:` (named and `!` shell commands), the last one last: `↑`.
    pub command_history: Vec<String>,
    /// What the compare view lists: "changed", "changed_new", "all".
    pub compare_show: Option<String>,
    /// The rename dialog's setups that ran, the last one last.
    pub rename_history: Vec<crate::rename::Setup>,
}

/// The other list of two panels.
#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct PanelState {
    pub dir: PathBuf,
    pub filter: String,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    /// The active list is the left one.
    pub active_left: bool,
}

impl Session {
    pub fn default_path() -> Option<PathBuf> {
        dirs::state_dir().or_else(dirs::data_local_dir).map(|d| d.join("lazyfile").join("session.json"))
    }

    pub fn load(file: Option<&Path>) -> Session {
        file.and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    /// Written whole (a temporary file, then renamed): never half a session.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(d) = file.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = file.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_survives_and_a_broken_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("state/session.json");
        assert_eq!(Session::load(Some(&f)), Session::default(), "no file yet");
        let s = Session { show_hidden: Some(true), history: vec![d.path().join("a")], panel: Some(PanelState { dir: d.path().join("b"), active_left: true, ..Default::default() }), ..Default::default() };
        s.save(&f).unwrap();
        assert_eq!(Session::load(Some(&f)), s);
        std::fs::write(&f, "{ not json").unwrap();
        assert_eq!(Session::load(Some(&f)), Session::default());
        // fields it doesn't know (a newer version's) are ignored
        std::fs::write(&f, r#"{"show_hidden": false, "something_new": 1}"#).unwrap();
        assert_eq!(Session::load(Some(&f)).show_hidden, Some(false));
    }
}
