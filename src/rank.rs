//! The shared scorer: how well a name matches what's typed, as a factor, and what else
//! makes an item more or less likely (near home, visited lately, hidden), as factors too.
//! Multiplied, as in TiXL's SymbolFilter
//! (<https://github.com/tixl3d/tixl/blob/main/Editor/UiModel/Helpers/SymbolFilter.cs>):
//! each factor can be tuned on its own. Used by the command panel and the jump list's
//! folders (`agentic/plans/navigation.md`).

/// The name is what's typed.
pub const EQUALS: f64 = 8.6;
/// The name starts with it.
pub const STARTS: f64 = 8.5;
/// A word of the name starts with it (`fold` in `new_folder`).
pub const WORD: f64 = 8.45;
/// The name holds it.
pub const CONTAINS: f64 = 8.4;
/// The initials of the name's words start with it (`pp` → `private-projects`).
pub const INITIALS: f64 = 4.0;
/// Its letters are in the name, in order (`nfd` → `new_folder`).
pub const LETTERS: f64 = 1.0;

/// How well `name` matches `typed` (ignoring case): None if it doesn't; an empty `typed`
/// matches everything alike (1).
pub fn text(name: &str, typed: &str) -> Option<f64> {
    let t = typed.to_lowercase();
    if t.is_empty() {
        return Some(1.0);
    }
    let n = name.to_lowercase();
    if n == t {
        return Some(EQUALS);
    }
    if n.starts_with(&t) {
        return Some(STARTS);
    }
    let words = words(name);
    if words.iter().any(|w| w.to_lowercase().starts_with(&t)) {
        return Some(WORD);
    }
    if n.contains(&t) {
        return Some(CONTAINS);
    }
    let initials: String = words.iter().filter_map(|w| w.chars().next()).flat_map(char::to_lowercase).collect();
    if initials.len() > 1 && initials.starts_with(&t) {
        return Some(INITIALS);
    }
    let mut cs = n.chars();
    t.chars().all(|c| cs.any(|x| x == c)).then_some(LETTERS)
}

/// The words of a name: split at `-`, `_`, `.`, spaces, and where a capital follows a
/// small letter (`MyProjects` → `My`, `Projects`).
pub fn words(name: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = None;
    let mut prev_lower = false;
    for (i, c) in name.char_indices() {
        let sep = matches!(c, '-' | '_' | '.' | ' ');
        if sep {
            if let Some(s) = start.take() {
                out.push(&name[s..i]);
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower
            && let Some(s) = start.replace(i)
        {
            out.push(&name[s..i]);
        }
        if start.is_none() {
            start = Some(i);
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
    }
    if let Some(s) = start {
        out.push(&name[s..]);
    }
    out
}

/// Hidden or set aside (`.cache`, `_old`): rarely meant.
#[cfg_attr(not(test), expect(dead_code, reason = "for the folders of the navigation panel (stage 3)"))]
pub const HIDDEN: f64 = 0.1;

#[cfg_attr(not(test), expect(dead_code, reason = "for the folders of the navigation panel (stage 3)"))]
/// A folder's weight apart from its name: `depth` folders below the nearest of home or a
/// bookmark (None: below neither), `visited` its place in the recent folders (0: the
/// newest; None: not among them), changed within the last month, hidden.
pub fn folder(depth: Option<usize>, visited: Option<(usize, usize)>, changed_lately: bool, hidden: bool) -> f64 {
    // near home or a bookmark: the closer the better; elsewhere, as if far down
    let near = 1.0 / (1.0 + 0.25 * depth.unwrap_or(12) as f64);
    // visited: strong, the newer the stronger
    let seen = visited.map_or(1.0, |(at, of)| 3.0 + 3.0 * (1.0 - at as f64 / of.max(1) as f64));
    let fresh = if changed_lately { 1.2 } else { 1.0 };
    near * seen * fresh * if hidden { HIDDEN } else { 1.0 }
}

/// A name that is hidden or set aside.
#[cfg_attr(not(test), expect(dead_code, reason = "for the folders of the navigation panel (stage 3)"))]
pub fn is_hidden(name: &str) -> bool {
    name.starts_with('.') || name.starts_with('_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_matches_best_first() {
        assert_eq!(text("new", "new"), Some(EQUALS));
        assert_eq!(text("newsletters", "new"), Some(STARTS));
        assert_eq!(text("my-new-stuff", "new"), Some(WORD));
        assert_eq!(text("renewal", "new"), Some(CONTAINS));
        assert_eq!(text("private-projects", "pp"), Some(INITIALS));
        assert_eq!(text("MyProjects", "mp"), Some(INITIALS));
        assert_eq!(text("new_folder", "nfd"), Some(LETTERS));
        assert_eq!(text("photos", "xyz"), None);
        assert_eq!(text("Photos", "PHO"), Some(STARTS), "case doesn't matter");
        assert_eq!(text("anything", ""), Some(1.0));
    }

    #[test]
    fn words_split_at_marks_and_capitals() {
        assert_eq!(words("my-new_stuff.v2"), ["my", "new", "stuff", "v2"]);
        assert_eq!(words("MyProjects2024"), ["My", "Projects2024"]);
        assert_eq!(words("HTML"), ["HTML"]);
    }

    #[test]
    fn folders_near_home_and_visited_rank_higher() {
        let deep = folder(Some(6), None, false, false);
        let near = folder(Some(1), None, false, false);
        assert!(near > deep);
        assert!(folder(Some(6), Some((0, 10)), false, false) > near, "visited lately beats near");
        assert!(folder(Some(6), Some((0, 10)), false, false) > folder(Some(6), Some((9, 10)), false, false));
        assert!(folder(Some(1), None, false, true) < deep, "hidden is rarely meant");
        assert!(folder(None, None, false, false) < deep, "elsewhere ranks low");
        // the factors multiply: a weaker name match near home can beat an exact one far off
        let exact_far = EQUALS * folder(Some(8), None, false, false);
        let contains_near = CONTAINS * folder(Some(1), None, false, false);
        assert!(contains_near > exact_far);
    }
}
