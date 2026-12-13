//! Renaming many files at once (Figma style).
//!
//! *Match* (optional) picks the text to replace; empty means the whole name.
//! *Rename to* may contain tokens: `$&` the current name, `$n` a number counting up,
//! `$N` counting down; `$nnn` / `$NNN` pad the number to three digits; with regex,
//! `$1`, `$2`… the match's groups. A new name comes out in pieces ([`Seg`]) so the
//! dialog can color where each part came from.
//! With "keep extension" (the default) all of this applies to the name without its
//! extension, and the extension is put back.
use crate::input::TextInput;
use std::collections::HashSet;
use std::path::PathBuf;

pub struct Dialog {
    pub items: Vec<PathBuf>,
    pub find: TextInput,
    pub to: TextInput,
    pub start: TextInput,
    /// 0 match, 1 rename to, 2 start from.
    pub field: usize,
    pub regex: bool,
    pub keep_ext: bool,
    /// First preview row shown.
    pub scroll: usize,
}

impl Dialog {
    pub fn new(items: Vec<PathBuf>) -> Dialog {
        Dialog { items, find: TextInput::default(), to: TextInput::new("$&"), start: TextInput::new("1"), field: 1, regex: false, keep_ext: true, scroll: 0 }
    }

    pub fn input(&mut self) -> &mut TextInput {
        match self.field {
            0 => &mut self.find,
            1 => &mut self.to,
            _ => &mut self.start,
        }
    }

    pub fn rule(&self) -> Rule {
        Rule {
            find: self.find.text(),
            to: self.to.text(),
            start: self.start.text().trim().parse().unwrap_or(1),
            regex: self.regex,
            keep_ext: self.keep_ext,
        }
    }

    /// (old path, new name, problem) for every item.
    pub fn preview(&self) -> Vec<(PathBuf, String, Option<String>)> {
        self.preview_parts().into_iter().map(|(p, a, pr)| (p, a.name(), pr)).collect()
    }

    /// Like [`Dialog::preview`], with the new names in pieces.
    pub fn preview_parts(&self) -> Vec<(PathBuf, Applied, Option<String>)> {
        let rule = self.rule();
        let n = self.items.len();
        let names: Vec<Result<Applied, String>> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, p)| rule.apply_parts(&p.file_name().unwrap_or_default().to_string_lossy(), i, n))
            .collect();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let sources: HashSet<&PathBuf> = self.items.iter().collect();
        self.items
            .iter()
            .zip(names)
            .map(|(p, r)| match r {
                Err(e) => (p.clone(), Applied::default(), Some(e)),
                Ok(applied) => {
                    let name = applied.name();
                    let target = p.with_file_name(&name);
                    let problem = if name.is_empty() {
                        Some("empty name".to_string())
                    } else if name.contains('/') || name.contains('\0') {
                        Some("contains /".to_string())
                    } else if !seen.insert(target.clone()) {
                        Some("same name twice".to_string())
                    } else if target != *p && crate::ops::exists(&target) && !sources.contains(&target) {
                        Some("exists".to_string())
                    } else {
                        None
                    };
                    (p.clone(), applied, problem)
                }
            })
            .collect()
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub find: String,
    pub to: String,
    pub start: i64,
    pub regex: bool,
    pub keep_ext: bool,
}

/// Where a piece of a new name comes from (the dialog colors them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seg {
    /// Unchanged text of the old name.
    Kept,
    /// `$&`: the current name.
    Name,
    /// `$n`, `$N`: a number.
    Number,
    /// Typed text.
    Literal,
    /// `$1`, `$2`…: a regex group.
    Group,
    /// The extension, put back.
    Ext,
}

/// A rule applied to one name: the matched ranges of the old name (byte ranges) and
/// the new name in pieces.
#[derive(Debug, Default)]
pub struct Applied {
    pub matched: Vec<std::ops::Range<usize>>,
    pub parts: Vec<(String, Seg)>,
}

impl Applied {
    pub fn name(&self) -> String {
        self.parts.iter().map(|p| p.0.as_str()).collect()
    }

    fn push(&mut self, text: &str, seg: Seg) {
        if text.is_empty() {
            return;
        }
        match self.parts.last_mut() {
            Some((t, s)) if *s == seg => t.push_str(text),
            _ => self.parts.push((text.to_string(), seg)),
        }
    }
}

impl Rule {
    /// The new name of item `index` of `count`.
    #[cfg(test)]
    pub fn apply(&self, name: &str, index: usize, count: usize) -> Result<String, String> {
        self.apply_parts(name, index, count).map(|a| a.name())
    }

    /// The new name of item `index` of `count`, in pieces, and what matched.
    pub fn apply_parts(&self, name: &str, index: usize, count: usize) -> Result<Applied, String> {
        let (stem, ext) = match name.rfind('.') {
            Some(i) if self.keep_ext && i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        let up = self.start + index as i64;
        let down = self.start + (count - 1 - index) as i64;
        let mut out = Applied::default();
        if self.find.is_empty() {
            expand_into(&mut out, &self.to, stem, up, down, &[]);
        } else if self.regex {
            let re = regex::Regex::new(&self.find).map_err(|e| format!("regex: {}", e.to_string().lines().last().unwrap_or("")))?;
            let mut last = 0;
            for caps in re.captures_iter(stem) {
                let m = caps.get(0).expect("group 0");
                out.push(&stem[last..m.start()], Seg::Kept);
                let groups: Vec<&str> = caps.iter().map(|g| g.map_or("", |g| g.as_str())).collect();
                expand_into(&mut out, &self.to, stem, up, down, &groups);
                out.matched.push(m.range());
                last = m.end();
            }
            out.push(&stem[last..], Seg::Kept);
        } else {
            let mut last = 0;
            for (i, m) in stem.match_indices(self.find.as_str()) {
                out.push(&stem[last..i], Seg::Kept);
                expand_into(&mut out, &self.to, stem, up, down, &[]);
                out.matched.push(i..i + m.len());
                last = i + m.len();
            }
            out.push(&stem[last..], Seg::Kept);
        }
        out.push(ext, Seg::Ext);
        Ok(out)
    }
}

/// The tokens of a "Rename to" pattern, for coloring the input: (char range, kind).
/// `regex` also marks `$1`, `$2`….
pub fn tokens(pattern: &str, regex: bool) -> Vec<(std::ops::Range<usize>, Seg)> {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            let c = chars[i + 1];
            let mut j = i + 1;
            let seg = match c {
                '&' => {
                    j += 1;
                    Some(Seg::Name)
                }
                'n' | 'N' => {
                    while j < chars.len() && chars[j] == c {
                        j += 1;
                    }
                    Some(Seg::Number)
                }
                '0'..='9' if regex => {
                    while j < chars.len() && chars[j].is_ascii_digit() {
                        j += 1;
                    }
                    Some(Seg::Group)
                }
                _ => None,
            };
            if let Some(seg) = seg {
                out.push((i..j, seg));
                i = j;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Expand a pattern: `$&` → name, `$n…` / `$N…` → numbers padded to the count of n's,
/// `$1`… → regex groups (when given).
fn expand_into(out: &mut Applied, pattern: &str, name: &str, up: i64, down: i64, groups: &[&str]) {
    let chars: Vec<char> = pattern.chars().collect();
    let mut last = 0;
    for (r, seg) in tokens(pattern, !groups.is_empty()) {
        out.push(&chars[last..r.start].iter().collect::<String>(), Seg::Literal);
        let tok: String = chars[r.clone()].iter().collect();
        match seg {
            Seg::Name => out.push(name, Seg::Name),
            Seg::Number => {
                let width = tok.len() - 1;
                let v = if tok.as_bytes()[1] == b'n' { up } else { down };
                out.push(&format!("{v:0width$}"), Seg::Number);
            }
            Seg::Group => {
                let k: usize = tok[1..].parse().unwrap_or(usize::MAX);
                out.push(groups.get(k).copied().unwrap_or(""), Seg::Group);
            }
            _ => {}
        }
        last = r.end;
    }
    out.push(&chars[last..].iter().collect::<String>(), Seg::Literal);
}

/// Names edited in $EDITOR, one per line → (old, new) pairs.
pub fn from_editor(items: &[PathBuf], text: &str) -> Result<Vec<(PathBuf, PathBuf)>, String> {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.len() != items.len() {
        return Err(format!("{} names for {} items: lines can't be added or removed", lines.len(), items.len()));
    }
    let mut pairs = Vec::new();
    for (p, l) in items.iter().zip(lines) {
        let name = l.trim_end_matches('\r');
        if name.contains('/') {
            return Err(format!("\"{name}\" contains /"));
        }
        pairs.push((p.clone(), p.with_file_name(name)));
    }
    Ok(pairs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(find: &str, to: &str) -> Rule {
        Rule { find: find.into(), to: to.into(), start: 1, regex: false, keep_ext: true }
    }

    #[test]
    fn numbering() {
        let r = rule("", "Frame $nn");
        assert_eq!(r.apply("t3-SplashScreen.png", 0, 3).unwrap(), "Frame 01.png");
        assert_eq!(r.apply("x.png", 2, 3).unwrap(), "Frame 03.png");
        let r = rule("", "$& $N");
        assert_eq!(r.apply("a.jpg", 0, 3).unwrap(), "a 3.jpg");
        let mut r = rule("", "img_$nnn");
        r.start = 7;
        assert_eq!(r.apply("q.jpg", 1, 5).unwrap(), "img_008.jpg");
    }

    #[test]
    fn match_replaces() {
        let r = rule("Splash", "Boot");
        assert_eq!(r.apply("t3-SplashScreen.png", 0, 1).unwrap(), "t3-BootScreen.png");
        let r = rule("-", "");
        assert_eq!(r.apply("a-b-c.txt", 0, 1).unwrap(), "abc.txt");
    }

    #[test]
    fn regex_groups() {
        let mut r = rule(r"(\d+)-(\w+)", "$2-$1");
        r.regex = true;
        assert_eq!(r.apply("12-photo.jpg", 0, 1).unwrap(), "photo-12.jpg");
        r.find = "(".into();
        assert!(r.apply("x", 0, 1).is_err());
    }

    #[test]
    fn extension_optional() {
        let mut r = rule("", "$&.bak");
        assert_eq!(r.apply("a.txt", 0, 1).unwrap(), "a.bak.txt");
        r.keep_ext = false;
        assert_eq!(r.apply("a.txt", 0, 1).unwrap(), "a.txt.bak");
        // dotfiles keep their whole name as the stem
        r.keep_ext = true;
        r.to = "$& 2".into();
        assert_eq!(r.apply(".env", 0, 1).unwrap(), ".env 2");
    }

    #[test]
    fn dialog_finds_problems() {
        let d = tempfile::tempdir().unwrap();
        for f in ["a.txt", "b.txt", "taken.txt"] {
            std::fs::write(d.path().join(f), "").unwrap();
        }
        let mut dlg = Dialog::new(vec![d.path().join("a.txt"), d.path().join("b.txt")]);
        dlg.to.set("same");
        let p = dlg.preview();
        assert!(p[0].2.is_none());
        assert_eq!(p[1].2.as_deref(), Some("same name twice"));
        dlg.to.set("taken");
        assert_eq!(dlg.preview()[0].2.as_deref(), Some("exists"));
        // swapping names among the items is fine
        dlg.find.set("a");
        dlg.to.set("b");
        let mut dlg2 = Dialog::new(vec![d.path().join("a.txt")]);
        dlg2.to.set("b");
        assert_eq!(dlg2.preview()[0].2.as_deref(), Some("exists"));
    }

    #[test]
    fn pieces_and_matches() {
        let r = rule("06", "x$nn");
        let a = r.apply_parts("female_06ya.jpg", 0, 1).unwrap();
        assert_eq!(a.matched, vec![7..9]);
        let segs: Vec<Seg> = a.parts.iter().map(|p| p.1).collect();
        assert_eq!(segs, vec![Seg::Kept, Seg::Literal, Seg::Number, Seg::Kept, Seg::Ext]);
        assert_eq!(a.name(), "female_x01ya.jpg");
        let mut r = rule(r"_(\d+)", "-$1");
        r.regex = true;
        let a = r.apply_parts("female_06ya.jpg", 0, 1).unwrap();
        assert_eq!(a.name(), "female-06ya.jpg");
        assert!(a.parts.iter().any(|p| p == &("06".to_string(), Seg::Group)));
        assert_eq!(tokens("$& $nnn $1", true).iter().map(|t| t.1).collect::<Vec<_>>(), vec![Seg::Name, Seg::Number, Seg::Group]);
        assert_eq!(tokens("$1", false).len(), 0);
    }

    #[test]
    fn editor_lines() {
        let items = vec![PathBuf::from("/x/a"), PathBuf::from("/x/b")];
        let pairs = from_editor(&items, "one\ntwo\n").unwrap();
        assert_eq!(pairs[1].1, PathBuf::from("/x/two"));
        assert!(from_editor(&items, "one\n").is_err());
        assert!(from_editor(&items, "a/b\nc").is_err());
    }
}
