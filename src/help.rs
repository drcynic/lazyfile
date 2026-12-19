//! Help topics: short pages for what needs a paragraph rather than a row, shown in the
//! command panel (a row each under "help"; `→` opens one, `←` goes back). The text is in
//! `docs/help/*.md`, built in, so the pages on GitHub and in the app are the same.

pub struct Topic {
    /// What finds it when typed, and its row's name.
    pub name: &'static str,
    /// The page, Markdown; its first line is the heading.
    pub text: &'static str,
}

impl Topic {
    /// The heading (the first line, without its `#`).
    pub fn title(&self) -> &'static str {
        self.text.lines().next().unwrap_or("").trim_start_matches('#').trim()
    }

    /// The page without its heading (the panel shows that in its frame).
    pub fn body(&self) -> &'static str {
        self.text.split_once('\n').map_or("", |(_, b)| b).trim_start_matches(['\r', '\n'])
    }
}

pub const TOPICS: &[Topic] = &[
    Topic { name: "two-panels", text: include_str!("../docs/help/two-panels.md") },
    Topic { name: "jump-list", text: include_str!("../docs/help/jump-list.md") },
    Topic { name: "archives", text: include_str!("../docs/help/archives.md") },
    Topic { name: "renaming", text: include_str!("../docs/help/renaming.md") },
    Topic { name: "compare", text: include_str!("../docs/help/compare.md") },
    Topic { name: "snapshots", text: include_str!("../docs/help/snapshots.md") },
];

/// The topics matching what's typed: in the name or the heading, or (from three letters)
/// anywhere in the page.
pub fn matching(typed: &str) -> Vec<&'static Topic> {
    let t = typed.to_lowercase();
    if t.is_empty() {
        return Vec::new();
    }
    TOPICS
        .iter()
        .filter(|tp| tp.name.contains(&t) || tp.title().to_lowercase().contains(&t) || (t.chars().count() > 2 && tp.body().to_lowercase().contains(&t)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_topic_has_a_heading_a_page_and_renders() {
        for t in TOPICS {
            assert!(t.text.starts_with("# "), "{}", t.name);
            assert!(!t.title().is_empty() && t.body().len() > 100, "{}", t.name);
            let (lines, _) = crate::markdown::render(t.body(), 1000);
            assert!(lines.len() > 3, "{}", t.name);
        }
        assert_eq!(matching("arch").first().map(|t| t.name), Some("archives"));
        assert!(matching("ncdu").iter().any(|t| t.name == "snapshots"), "found by what the page says");
        assert!(matching("").is_empty());
    }
}
