//! Permission changes written as `chmod` takes them: `644`, `+x`, `g-w,o-r`, `a+rX`,
//! `u=rw`. Parsed once, then applied to each item's own mode.

/// A parsed change.
#[derive(Clone, Debug, PartialEq)]
pub enum Spec {
    /// `644`, `0755`, `4755`: the bits as given (with three digits, a folder keeps its
    /// set-uid and set-gid bits, as `chmod` does).
    Octal { mode: u32, digits: usize },
    /// `u+x,go-w`: clauses applied in order.
    Symbolic(Vec<Clause>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clause {
    /// The bits this clause may touch (`u`: 0o4700, `g`: 0o2070, `o`: 0o1007).
    who: u32,
    /// No `u`, `g`, `o` or `a` given: everyone, but not the bits the umask leaves out
    /// (`+w` is only yours with the usual umask, as with `chmod`).
    all_by_default: bool,
    ops: Vec<(char, String)>,
}

/// Read a change. The error says what's wrong, for the command line.
pub fn parse(s: &str) -> Result<Spec, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("which permissions? 644, +x, g-w, a+rX …".into());
    }
    if s.chars().all(|c| c.is_ascii_digit()) {
        if s.len() > 4 || s.chars().any(|c| c > '7') {
            return Err(format!("\"{s}\" isn't a mode: up to four digits 0 to 7 (644, 0755)"));
        }
        return Ok(Spec::Octal { mode: u32::from_str_radix(s, 8).unwrap_or(0), digits: s.len() });
    }
    let mut clauses = Vec::new();
    for part in s.split(',') {
        let who_end = part.find(['+', '-', '=']).ok_or_else(|| format!("\"{part}\": + - or = missing (u+x, go-w, a=r)"))?;
        let mut who = 0;
        for c in part[..who_end].chars() {
            who |= match c {
                'u' => 0o4700,
                'g' => 0o2070,
                'o' => 0o1007,
                'a' => 0o7777,
                _ => return Err(format!("\"{c}\" in \"{part}\": who is u, g, o or a")),
            };
        }
        let mut ops = Vec::new();
        let mut rest = &part[who_end..];
        while let Some(op) = rest.chars().next() {
            let perms_end = rest[1..].find(['+', '-', '=']).map_or(rest.len(), |i| i + 1);
            let perms = &rest[1..perms_end];
            if let Some(c) = perms.chars().find(|c| !"rwxXst".contains(*c)) {
                return Err(format!("\"{c}\" in \"{part}\": permissions are r, w, x, X, s or t"));
            }
            ops.push((op, perms.to_string()));
            rest = &rest[perms_end..];
        }
        clauses.push(Clause { who: if who == 0 { 0o7777 } else { who }, all_by_default: who == 0, ops });
    }
    Ok(Spec::Symbolic(clauses))
}

impl Spec {
    /// The mode an item gets (only the permission bits, 0o7777).
    pub fn apply(&self, old: u32, is_dir: bool) -> u32 {
        let old = old & 0o7777;
        match self {
            Spec::Octal { mode, digits } => {
                if *digits <= 3 && is_dir { mode | (old & 0o6000) } else { *mode }
            }
            Spec::Symbolic(clauses) => {
                let mut m = old;
                for c in clauses {
                    let who = if c.all_by_default { c.who & !umask() } else { c.who };
                    for (op, perms) in &c.ops {
                        let mut bits = 0;
                        for p in perms.chars() {
                            bits |= match p {
                                'r' => 0o444,
                                'w' => 0o222,
                                'x' => 0o111,
                                // execute for folders, and for files someone can run already
                                'X' if is_dir || m & 0o111 != 0 => 0o111,
                                's' => 0o6000,
                                't' => 0o1000,
                                _ => 0,
                            };
                        }
                        let bits = bits & who;
                        match op {
                            '+' => m |= bits,
                            '-' => m &= !bits,
                            // `=`: exactly these for who (a folder keeps set-gid)
                            _ => {
                                let keep = if is_dir { m & 0o2000 } else { 0 };
                                m = (m & !(c.who & 0o7777)) | bits | keep;
                            }
                        }
                    }
                }
                m
            }
        }
    }
}

/// The process's umask, read once (setting it back at once).
#[cfg(unix)]
fn umask() -> u32 {
    static MASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MASK.get_or_init(|| {
        // SAFETY: umask only swaps a number; it's set back right away
        unsafe {
            let m = libc::umask(0o022);
            libc::umask(m);
            m as u32 & 0o777
        }
    })
}

#[cfg(not(unix))]
fn umask() -> u32 {
    0o022
}

/// Set an item's permission bits (not through links: the caller skips them). On Windows
/// only the read-only flag: set when the owner can't write.
#[cfg(unix)]
pub fn set(path: &std::path::Path, mode: u32) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777))
}

#[cfg(not(unix))]
pub fn set(path: &std::path::Path, mode: u32) -> std::io::Result<()> {
    let mut p = std::fs::symlink_metadata(path)?.permissions();
    p.set_readonly(mode & 0o200 == 0);
    std::fs::set_permissions(path, p)
}

/// The bits a change can really give an item here: all of them on Unix; on Windows only
/// read-only or not, for files (folders have no such thing): None when nothing changes.
#[cfg(unix)]
pub fn effective(from: u32, to: u32, _is_dir: bool) -> Option<u32> {
    (to != from).then_some(to)
}

#[cfg(not(unix))]
pub fn effective(from: u32, to: u32, is_dir: bool) -> Option<u32> {
    let to = if to & 0o200 == 0 { 0o444 } else { 0o666 };
    (!is_dir && to != from).then_some(to)
}

/// An item's permission bits as [`set`] understands them (Windows: 0o444 read-only, else
/// 0o666).
#[cfg(unix)]
pub fn of(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & 0o7777
}

#[cfg(not(unix))]
pub fn of(meta: &std::fs::Metadata) -> u32 {
    if meta.permissions().readonly() { 0o444 } else { 0o666 }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ap(spec: &str, old: u32, dir: bool) -> u32 {
        parse(spec).unwrap().apply(old, dir)
    }

    #[test]
    fn octal_and_symbolic_as_chmod() {
        assert_eq!(ap("644", 0o755, false), 0o644);
        assert_eq!(ap("0600", 0o644, false), 0o600);
        assert_eq!(ap("755", 0o2775, true), 0o2755, "a folder keeps set-gid");
        assert_eq!(ap("0755", 0o2775, true), 0o755, "four digits: as given");
        assert_eq!(ap("u+x", 0o644, false), 0o744);
        assert_eq!(ap("go-w", 0o666, false), 0o644);
        assert_eq!(ap("a=r", 0o755, false), 0o444);
        assert_eq!(ap("u=rw,go=r", 0o777, false), 0o644);
        assert_eq!(ap("u+r-w", 0o244, false), 0o444, "several operations in one clause");
        assert_eq!(ap("a+X", 0o644, false), 0o644, "X: not for a file nobody runs");
        assert_eq!(ap("a+X", 0o744, false), 0o755);
        assert_eq!(ap("a+X", 0o644, true), 0o755, "X: always for folders");
        assert_eq!(ap("u+s", 0o755, false), 0o4755);
        assert_eq!(ap("+t", 0o777, true), 0o1777);
    }

    #[test]
    fn no_who_leaves_out_what_the_umask_does() {
        let m = umask();
        assert_eq!(ap("+w", 0o444, false), 0o444 | (0o222 & !m));
        assert_eq!(ap("+x", 0o644, false), 0o644 | (0o111 & !m));
    }

    #[test]
    fn windows_keeps_only_read_only_on_files() {
        // (on Unix everything that changes is kept)
        if cfg!(windows) {
            assert_eq!(effective(0o666, 0o777, false), None, "+x: nothing to do there");
            assert_eq!(effective(0o666, 0o444, false), Some(0o444));
            assert_eq!(effective(0o444, 0o644, false), Some(0o666));
            assert_eq!(effective(0o666, 0o444, true), None, "folders: no read-only");
        } else {
            assert_eq!(effective(0o644, 0o755, false), Some(0o755));
            assert_eq!(effective(0o644, 0o644, true), None);
        }
    }

    #[test]
    fn mistakes_say_what_is_wrong() {
        for bad in ["", "8", "75555", "u", "q+x", "u+y", "u+x,"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        assert!(parse("u+x,").unwrap_err().contains("+ - or ="));
    }
}
