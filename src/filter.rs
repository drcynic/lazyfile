//! The quick filter: what typing in the list matches.
//!
//! Case-insensitive. The query is split at `*` (and spaces, for pasted text); all parts
//! must appear in the name in that order. So `ca` matches "Cargo.toml" and `c*toml`
//! matches it too. A leading `^` anchors the first part at the start of the name.

/// Character ranges (in chars) of the name the query matched, or None.
pub fn matches(name: &str, query: &str) -> Option<Vec<(usize, usize)>> {
    if query.is_empty() {
        return Some(Vec::new());
    }
    let (anchored, q) = match query.strip_prefix('^') {
        Some(rest) => (true, rest),
        None => (false, query),
    };
    let lower: Vec<char> = name.chars().flat_map(|c| c.to_lowercase().next()).collect();
    let mut pos = 0;
    let mut ranges = Vec::new();
    for (i, part) in q.split(['*', ' ']).filter(|p| !p.is_empty()).enumerate() {
        let p: Vec<char> = part.chars().flat_map(|c| c.to_lowercase().next()).collect();
        let found = (pos..=lower.len().saturating_sub(p.len())).find(|&s| lower.get(s..s + p.len()) == Some(&p[..]))?;
        if i == 0 && anchored && found != 0 {
            return None;
        }
        ranges.push((found, found + p.len()));
        pos = found + p.len();
    }
    Some(ranges)
}

/// Characters that go into the filter when typed in the list.
/// Space selects; uppercase letters are commands.
pub fn is_filter_char(c: char) -> bool {
    !c.is_control() && c != ' ' && !c.is_uppercase() && !"/?~!@#$%^&()\"§".contains(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn substring_any_case() {
        assert_eq!(matches("Cargo.toml", "ca"), Some(vec![(0, 2)]));
        assert_eq!(matches("Cargo.toml", "TOML"), Some(vec![(6, 10)]));
        assert_eq!(matches("Cargo.toml", "x"), None);
        assert_eq!(matches("anything", ""), Some(vec![]));
    }

    #[test]
    fn parts_in_order() {
        assert_eq!(matches("Cargo.toml", "c*ml"), Some(vec![(0, 1), (8, 10)]));
        assert_eq!(matches("Cargo.toml", "ml*c"), None);
        assert!(matches("my file.txt", "my fi").is_some());
    }

    #[test]
    fn anchored() {
        assert!(matches("src", "^s").is_some());
        assert!(matches("assets", "^s").is_none());
    }

    #[test]
    fn filter_chars() {
        assert!(is_filter_char('a'));
        assert!(is_filter_char('.'));
        assert!(is_filter_char('3'));
        assert!(!is_filter_char('A'));
        assert!(!is_filter_char(' '));
        assert!(!is_filter_char('/'));
    }
}
