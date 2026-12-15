//! Git status for the shown folder: a mark per changed file, folders marked when
//! something below them changed, ignored items dimmed, and the branch. One
//! `git status` per repository, run in a worker; without git, or outside a repository,
//! nothing shows.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

/// How much a change matters, for a folder's mark (the most of what's below it).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    /// In the index, ready to commit.
    Staged,
    /// Not known to git yet.
    Untracked,
    /// Changed in the working tree, not staged.
    Changed,
    /// A merge conflict.
    Conflict,
}

/// A row's mark: what changed, and the letter shown (`M`, `A`, `D`, `R`, `+`, `!`;
/// `•` on a folder with changes below).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Mark {
    pub level: Level,
    pub ch: char,
}

#[derive(Debug, Default)]
pub struct Status {
    pub root: PathBuf,
    /// The branch ("main"), or "detached".
    pub branch: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Changed files (and untracked folders), relative to the root.
    files: HashMap<PathBuf, Mark>,
    /// Every folder with a change below it: the most it matters.
    dirs: HashMap<PathBuf, Level>,
    /// Ignored files and folders, relative to the root.
    ignored: HashSet<PathBuf>,
}

impl Status {
    /// The mark for a row (a file or folder in the shown folder).
    pub fn mark(&self, path: &Path, is_dir: bool) -> Option<Mark> {
        let rel = path.strip_prefix(&self.root).ok()?;
        if let Some(m) = self.files.get(rel) {
            return Some(*m);
        }
        is_dir.then(|| self.dirs.get(rel).map(|&level| Mark { level, ch: '•' })).flatten()
    }

    /// Ignored by git: itself, or a folder it is in.
    pub fn ignored(&self, path: &Path) -> bool {
        let Ok(rel) = path.strip_prefix(&self.root) else { return false };
        rel.ancestors().any(|a| !a.as_os_str().is_empty() && self.ignored.contains(a))
    }

    /// How many files have changes (for the title).
    pub fn changed(&self) -> usize {
        self.files.len()
    }
}

/// The repository a folder is in: the nearest folder above (or itself) with a `.git`.
pub fn repo_root(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|a| a.join(".git").exists()).map(Path::to_path_buf)
}

/// `git status` of the repository at `root`; None without git or on an error.
pub fn status(root: &Path) -> Option<Status> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        // a background look: never take git's lock or rewrite its index
        .args(["--no-optional-locks", "status", "--porcelain=v1", "-z", "--branch", "--ignored"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse(root, &String::from_utf8_lossy(&out.stdout)))
}

/// The porcelain v1 output (`-z`, with `--branch`) read into a [`Status`].
fn parse(root: &Path, out: &str) -> Status {
    let mut s = Status { root: root.to_path_buf(), ..Status::default() };
    let mut records = out.split('\0');
    while let Some(r) = records.next() {
        if let Some(b) = r.strip_prefix("## ") {
            (s.branch, s.ahead, s.behind) = branch(b);
            continue;
        }
        if r.len() < 4 {
            continue;
        }
        let (xy, path) = r.split_at(3);
        let mut c = xy.chars();
        let (x, y) = (c.next().unwrap_or(' '), c.next().unwrap_or(' '));
        // a rename or copy: the old name follows
        if matches!(x, 'R' | 'C') {
            records.next();
        }
        let rel = PathBuf::from(path.trim_end_matches('/'));
        let mark = match (x, y) {
            ('!', '!') => {
                s.ignored.insert(rel);
                continue;
            }
            ('?', '?') => Mark { level: Level::Untracked, ch: '+' },
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => Mark { level: Level::Conflict, ch: '!' },
            (_, y) if y != ' ' => Mark { level: Level::Changed, ch: y },
            (x, _) => Mark { level: Level::Staged, ch: x },
        };
        for a in rel.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()) {
            let l = s.dirs.entry(a.to_path_buf()).or_insert(mark.level);
            *l = (*l).max(mark.level);
        }
        s.files.insert(rel, mark);
    }
    s
}

/// The branch line: "main...origin/main [ahead 1, behind 2]", "No commits yet on main",
/// "HEAD (no branch)".
fn branch(line: &str) -> (Option<String>, u32, u32) {
    let (head, counts) = line.split_once(" [").unwrap_or((line, ""));
    let head = head.strip_prefix("No commits yet on ").or_else(|| head.strip_prefix("Initial commit on ")).unwrap_or(head);
    let name = if head.starts_with("HEAD (no branch)") { "detached".to_string() } else { head.split("...").next().unwrap_or(head).to_string() };
    let count = |key: &str| counts.split(", ").find_map(|p| p.trim_end_matches(']').strip_prefix(key)).and_then(|n| n.trim().parse().ok()).unwrap_or(0);
    ((!name.is_empty()).then_some(name), count("ahead "), count("behind "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_read_into_marks() {
        let root = Path::new("/r");
        let out = "## main...origin/main [ahead 2, behind 1]\0 M src/app.rs\0M  README.md\0A  src/new.rs\0?? notes/\0R  docs/b.md\0docs/a.md\0UU src/merge.rs\0!! target/\0 D old.txt\0";
        let s = parse(root, out);
        assert_eq!((s.branch.as_deref(), s.ahead, s.behind), (Some("main"), 2, 1));
        let m = |p: &str, dir: bool| s.mark(&root.join(p), dir).map(|m| (m.level, m.ch));
        assert_eq!(m("src/app.rs", false), Some((Level::Changed, 'M')));
        assert_eq!(m("README.md", false), Some((Level::Staged, 'M')));
        assert_eq!(m("src/new.rs", false), Some((Level::Staged, 'A')));
        assert_eq!(m("notes", true), Some((Level::Untracked, '+')), "an untracked folder");
        assert_eq!(m("docs/b.md", false), Some((Level::Staged, 'R')));
        assert_eq!(m("docs/a.md", false), None, "a rename's old name isn't a file of its own");
        assert_eq!(m("src", true), Some((Level::Conflict, '•')), "a folder: the most of what's below");
        assert_eq!(m("docs", true), Some((Level::Staged, '•')));
        assert_eq!(m("Cargo.toml", false), None);
        assert!(s.ignored(&root.join("target")) && s.ignored(&root.join("target/debug/x")));
        assert!(!s.ignored(&root.join("src")));
        assert_eq!(s.changed(), 7);
    }

    #[test]
    fn branch_lines() {
        assert_eq!(branch("main"), (Some("main".into()), 0, 0));
        assert_eq!(branch("No commits yet on main"), (Some("main".into()), 0, 0));
        assert_eq!(branch("HEAD (no branch)"), (Some("detached".into()), 0, 0));
        assert_eq!(branch("dev...origin/dev [behind 3]"), (Some("dev".into()), 0, 3));
    }

    #[test]
    fn a_real_repository_if_git_is_there() {
        let d = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| Command::new("git").arg("-C").arg(d.path()).args(args).output();
        if git(&["init", "-q"]).is_err() {
            return;
        }
        std::fs::write(d.path().join(".gitignore"), "build/\n").unwrap();
        std::fs::create_dir(d.path().join("build")).unwrap();
        std::fs::write(d.path().join("build/out.bin"), "x").unwrap();
        std::fs::write(d.path().join("new.txt"), "x").unwrap();
        assert_eq!(repo_root(&d.path().join("build")).as_deref(), Some(d.path()));
        let s = status(d.path()).expect("status");
        assert_eq!(s.mark(&d.path().join("new.txt"), false).map(|m| m.ch), Some('+'));
        assert!(s.ignored(&d.path().join("build/out.bin")));
    }
}
