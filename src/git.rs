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

/// A git command in the repository at `root`, made safe to run in a repository from
/// anywhere (a download, a stick): nothing the repository's own config names is run.
/// `git status` would otherwise run its `core.fsmonitor` command and the clean filters
/// its config defines (for files that look changed); those are switched off. Hooks,
/// pagers, diff and textconv programs aren't run by status; trace settings are read
/// from the user's own config only.
fn git(root: &Path) -> Command {
    let mut c = Command::new("git");
    c.arg("--no-pager").arg("-C").arg(root);
    c.env("GIT_TERMINAL_PROMPT", "0").env("GIT_OPTIONAL_LOCKS", "0");
    c.stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c
}

/// The filters the repository's own config defines (local, worktree, and files those
/// include): the user's own (global, system: Git LFS) are left alone.
fn repo_filters(root: &Path) -> Vec<String> {
    // reading config runs nothing
    let Ok(out) = git(root).args(["config", "--includes", "--show-scope", "-z", "--get-regexp", r"^filter\."]).output() else { return Vec::new() };
    filters_in(&out.stdout)
}

/// The filter names in `git config --show-scope -z` output (scope, then key and value)
/// set in the repository's own scopes.
fn filters_in(out: &[u8]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let mut it = out.split(|&b| b == 0);
    while let (Some(scope), Some(kv)) = (it.next(), it.next()) {
        if !matches!(scope, b"local" | b"worktree") {
            continue;
        }
        let key = String::from_utf8_lossy(kv.split(|&b| b == b'\n').next().unwrap_or_default()).into_owned();
        // filter.<name>.<what>; the name may hold dots
        if let Some(name) = key.strip_prefix("filter.").and_then(|k| k.rsplit_once('.')).map(|(n, _)| n.to_string())
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

/// `git status` of the repository at `root`; None without git or on an error.
pub fn status(root: &Path) -> Option<Status> {
    let mut cmd = git(root);
    // nothing the repository names runs: no fsmonitor, its filters emptied
    cmd.args(["-c", "core.fsmonitor=false"]);
    for f in repo_filters(root) {
        for what in ["clean", "smudge", "process"] {
            cmd.arg("-c").arg(format!("filter.{f}.{what}="));
        }
        cmd.arg("-c").arg(format!("filter.{f}.required=false"));
    }
    let out = cmd
        // a background look: never take git's lock or rewrite its index; submodules not
        // entered (each has a config of its own)
        .args(["--no-optional-locks", "status", "--porcelain=v1", "-z", "--branch", "--ignored", "--ignore-submodules=all"])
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
    fn the_repositorys_own_filters_found() {
        let out = b"global\0filter.lfs.clean\ngit-lfs clean -- %f\0local\0filter.evil.clean\nsh -c x\0local\0filter.evil.required\ntrue\0worktree\0filter.a.b.process\ny\0";
        assert_eq!(filters_in(out), ["evil", "a.b"]);
    }

    #[test]
    fn a_hostile_repository_runs_nothing() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path().join("repo");
        std::fs::create_dir(&r).unwrap();
        let g = |args: &[&str]| Command::new("git").arg("-C").arg(&r).args(args).output().is_ok_and(|o| o.status.success());
        if !g(&["init", "-q"]) {
            return; // no git here
        }
        std::fs::write(r.join("f.txt"), "a").unwrap();
        g(&["add", "f.txt"]);
        g(&["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qm", "x"]);
        // its config names programs: fsmonitor, a clean filter, a process filter
        let mark = |n: &str| d.path().join(n);
        let touch = |n: &str| format!("touch '{}'", mark(n).display());
        g(&["config", "core.fsmonitor", &touch("fsmonitor")]);
        g(&["config", "filter.evil.clean", &format!("sh -c \"{}; cat\"", touch("clean"))]);
        g(&["config", "filter.evil.required", "true"]);
        g(&["config", "filter.ev.il.process", &touch("process")]);
        std::fs::write(r.join(".gitattributes"), "*.txt filter=evil\n*.md filter=ev.il\n").unwrap();
        std::fs::write(r.join("f.txt"), "changed").unwrap();
        std::fs::write(r.join("n.md"), "new").unwrap();
        let s = status(&r).expect("status still works");
        assert!(s.mark(&r.join("f.txt"), false).is_some(), "the change is seen");
        for n in ["fsmonitor", "clean", "process"] {
            assert!(!mark(n).exists(), "{n} ran");
        }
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
