//! Renaming many files at once (Figma style).
//!
//! *Match* (optional) picks the text to replace; empty means the whole name.
//! *Rename to* may contain tokens: `$&` the current name, `$n` a number counting up,
//! `$N` counting down; `$nnn` / `$NNN` pad the number to three digits.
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
}

impl Dialog {
    pub fn new(items: Vec<PathBuf>) -> Dialog {
        Dialog { items, find: TextInput::default(), to: TextInput::new("$&"), start: TextInput::new("1"), field: 1, regex: false, keep_ext: true }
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
        let rule = self.rule();
        let n = self.items.len();
        let names: Vec<Result<String, String>> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, p)| rule.apply(&p.file_name().unwrap_or_default().to_string_lossy(), i, n))
            .collect();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let sources: HashSet<&PathBuf> = self.items.iter().collect();
        self.items
            .iter()
            .zip(names)
            .map(|(p, r)| match r {
                Err(e) => (p.clone(), String::new(), Some(e)),
                Ok(name) => {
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
                    (p.clone(), name, problem)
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

impl Rule {
    /// The new name of item `index` of `count`.
    pub fn apply(&self, name: &str, index: usize, count: usize) -> Result<String, String> {
        let (stem, ext) = match name.rfind('.') {
            Some(i) if self.keep_ext && i > 0 => (&name[..i], &name[i..]),
            _ => (name, ""),
        };
        let up = self.start + index as i64;
        let down = self.start + (count - 1 - index) as i64;
        let to = expand(&self.to, stem, up, down);
        let new_stem = if self.find.is_empty() {
            to
        } else if self.regex {
            let re = regex::Regex::new(&self.find).map_err(|e| format!("regex: {}", e.to_string().lines().last().unwrap_or("")))?;
            // $1… from the regex; our own tokens are already expanded
            re.replace_all(stem, to.replace("$&", "$0").as_str()).into_owned()
        } else {
            stem.replace(&self.find, &to)
        };
        Ok(format!("{new_stem}{ext}"))
    }
}

/// `$&` → name, `$n…` / `$N…` → numbers padded to the count of n's.
fn expand(pattern: &str, name: &str, up: i64, down: i64) -> String {
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            let c = chars[i + 1];
            if c == '&' {
                out.push_str(name);
                i += 2;
                continue;
            }
            if c == 'n' || c == 'N' {
                let mut j = i + 1;
                while j < chars.len() && chars[j] == c {
                    j += 1;
                }
                let width = j - i - 1;
                let v = if c == 'n' { up } else { down };
                out.push_str(&format!("{v:0width$}"));
                i = j;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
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
    fn editor_lines() {
        let items = vec![PathBuf::from("/x/a"), PathBuf::from("/x/b")];
        let pairs = from_editor(&items, "one\ntwo\n").unwrap();
        assert_eq!(pairs[1].1, PathBuf::from("/x/two"));
        assert!(from_editor(&items, "one\n").is_err());
        assert!(from_editor(&items, "a/b\nc").is_err());
    }
}
