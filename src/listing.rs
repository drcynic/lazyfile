//! Reading a folder: entries, sorting, sizes as text.
use crate::theme::{Kind, kind_of};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub is_symlink: bool,
    /// Symlink whose target is missing.
    pub broken: bool,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub hidden: bool,
    pub kind: Kind,
    /// A folder known to have nothing in it (checked when listing).
    pub empty: bool,
    /// What is unusual about its permissions, for the current user.
    pub perm: Perm,
    /// The permission bits and the owner (Unix; none elsewhere and inside archives).
    pub mode: Option<u32>,
    pub uid: u32,
}

/// What the file system holding a folder says about permissions there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fs {
    /// It keeps real permissions ([`real_modes`]).
    pub modes: bool,
    /// Mounted read-only: nothing there can be written, whatever the permissions say (so
    /// the items aren't marked read-only or writable by all one by one; the frame says it).
    pub read_only: bool,
}

impl Fs {
    /// A file system that can be written, with or without real permissions.
    pub fn writable(modes: bool) -> Fs {
        Fs { modes, read_only: false }
    }

    /// The file system holding `dir`.
    pub fn of(dir: &Path) -> Fs {
        Fs { modes: real_modes(dir), read_only: crate::drives::read_only(dir) }
    }
}

/// What is unusual about an item's permissions (only exceptions: a file you can read and
/// write has none). Shown in the list as `(read-only)`, `(executable)`, ….
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Perm(pub u8);

impl Perm {
    /// You can't write it.
    pub const READ_ONLY: u8 = 1;
    /// You can't read the file or enter (and list) the folder.
    pub const NO_ACCESS: u8 = 2;
    /// A file you can run.
    pub const EXEC: u8 = 4;
    pub const SETUID: u8 = 8;
    pub const SETGID: u8 = 16;
    /// Anyone can write it (not a folder with the sticky bit, such as /tmp).
    pub const ALL_WRITE: u8 = 32;

    pub fn has(self, f: u8) -> bool {
        self.0 & f != 0
    }

    /// The words for the list, and whether each deserves a second look (peach).
    pub fn words(self) -> Vec<(&'static str, bool)> {
        let mut v = Vec::new();
        if self.has(Self::NO_ACCESS) {
            v.push(("no access", false));
        } else if self.has(Self::READ_ONLY) {
            v.push(("read-only", false));
        }
        if self.has(Self::EXEC) {
            v.push(("executable", false));
        }
        if self.has(Self::SETUID) {
            v.push(("set-uid", true));
        }
        if self.has(Self::SETGID) {
            v.push(("set-gid", true));
        }
        if self.has(Self::ALL_WRITE) {
            v.push(("writable by all", true));
        }
        v
    }

    /// From an item's metadata (a link's: its target's). `modes`: the file system keeps
    /// real permissions (not FAT, exFAT, NTFS through FUSE, a phone: there everything
    /// reads as executable and writable by all, so those two aren't said).
    /// On a read-only mount, writing isn't up to the permissions: neither read-only nor
    /// writable by all is said.
    #[cfg(unix)]
    pub fn of(meta: &std::fs::Metadata, fs: Fs) -> Perm {
        use std::os::unix::fs::MetadataExt;
        let modes = fs.modes;
        let (mode, is_dir) = (meta.mode(), meta.is_dir());
        let (euid, groups) = (me().0, &me().1);
        let mut f = 0;
        if euid != 0 {
            // the owner's, the group's or everyone else's bits: whichever apply to you
            let bits = if meta.uid() == euid {
                mode >> 6
            } else if groups.contains(&meta.gid()) {
                mode >> 3
            } else {
                mode
            } & 7;
            if bits & 4 == 0 || (is_dir && bits & 1 == 0) {
                f |= Self::NO_ACCESS;
            } else if bits & 2 == 0 && !fs.read_only {
                f |= Self::READ_ONLY;
            }
            if modes && !is_dir && bits & 1 != 0 {
                f |= Self::EXEC;
            }
        } else if modes && !is_dir && mode & 0o111 != 0 {
            f |= Self::EXEC;
        }
        if !is_dir && mode & 0o4000 != 0 {
            f |= Self::SETUID;
        }
        // (set-gid folders are how shared folders work: not unusual)
        if !is_dir && mode & 0o2000 != 0 {
            f |= Self::SETGID;
        }
        if modes && !fs.read_only && mode & 0o002 != 0 && !(is_dir && mode & 0o1000 != 0) {
            f |= Self::ALL_WRITE;
        }
        Perm(f)
    }

    /// Windows: the read-only attribute, on files only (on a folder Explorer uses it to
    /// mark a customized one, Documents or Pictures; writing into it works).
    #[cfg(not(unix))]
    pub fn of(meta: &std::fs::Metadata, fs: Fs) -> Perm {
        Perm(if !meta.is_dir() && !fs.read_only && meta.permissions().readonly() { Self::READ_ONLY } else { 0 })
    }
}

#[cfg(unix)]
fn mode_of(meta: &std::fs::Metadata) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.mode() & 0o7777, meta.uid()))
}

#[cfg(not(unix))]
fn mode_of(_meta: &std::fs::Metadata) -> Option<(u32, u32)> {
    None
}

/// `rwxr-xr-x (755)`, as `ls -l` writes it (`s`, `t` for the special bits).
pub fn mode_text(mode: u32) -> String {
    let mut t = String::new();
    for (shift, special, mark) in [(6, 0o4000, 's'), (3, 0o2000, 's'), (0, 0o1000, 't')] {
        let b = (mode >> shift) & 7;
        t.push(if b & 4 != 0 { 'r' } else { '-' });
        t.push(if b & 2 != 0 { 'w' } else { '-' });
        t.push(match (b & 1 != 0, mode & special != 0) {
            (true, true) => mark,
            (false, true) => mark.to_ascii_uppercase(),
            (true, false) => 'x',
            (false, false) => '-',
        });
    }
    if mode & 0o7000 != 0 { format!("{t} ({:04o})", mode & 0o7777) } else { format!("{t} ({:03o})", mode & 0o777) }
}

/// The owner's name when it isn't you (`root`), or its number when it has none.
#[cfg(unix)]
pub fn other_owner(uid: u32) -> Option<String> {
    if uid == me().0 {
        return None;
    }
    static NAMES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<u32, String>>> = std::sync::OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap();
    Some(
        names
            .entry(uid)
            .or_insert_with(|| {
                let mut pw: libc::passwd = unsafe { std::mem::zeroed() };
                let mut buf = vec![0 as libc::c_char; 4096];
                let mut found: *mut libc::passwd = std::ptr::null_mut();
                // SAFETY: getpwuid_r writes into our struct and buffer, `found` points at
                // `pw` or is null
                let r = unsafe { libc::getpwuid_r(uid, &mut pw, buf.as_mut_ptr(), buf.len(), &mut found) };
                if r == 0 && !found.is_null() && !pw.pw_name.is_null() {
                    unsafe { std::ffi::CStr::from_ptr(pw.pw_name) }.to_string_lossy().into_owned()
                } else {
                    uid.to_string()
                }
            })
            .clone(),
    )
}

#[cfg(not(unix))]
pub fn other_owner(_uid: u32) -> Option<String> {
    None
}

/// Who you are: the effective user, and the groups you're in.
#[cfg(unix)]
fn me() -> &'static (u32, Vec<u32>) {
    static ME: std::sync::OnceLock<(u32, Vec<u32>)> = std::sync::OnceLock::new();
    ME.get_or_init(|| {
        // SAFETY: plain calls; getgroups fills at most `n` entries of the buffer
        unsafe {
            let n = libc::getgroups(0, std::ptr::null_mut());
            let mut g = vec![0 as libc::gid_t; n.max(0) as usize];
            let got = libc::getgroups(n, g.as_mut_ptr());
            g.truncate(got.max(0) as usize);
            g.push(libc::getegid());
            (libc::geteuid(), g)
        }
    })
}

/// Whether the file system holding `dir` keeps real permissions (see [`Perm::of`]).
#[cfg(target_os = "linux")]
pub fn real_modes(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return true };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the call to fill
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } != 0 {
        return true;
    }
    // FAT, exFAT, NTFS (kernel), anything through FUSE (ntfs-3g, phones, …)
    !matches!(st.f_type as i64, 0x4d44 | 0x2011_bab0 | 0x5346_544e | 0x7366_746e | 0x6573_5546)
}

#[cfg(target_os = "macos")]
pub fn real_modes(dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return true };
    let mut st: libc::statfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the call to fill
    if unsafe { libc::statfs(c.as_ptr(), &mut st) } != 0 {
        return true;
    }
    let name: String = st.f_fstypename.iter().take_while(|&&b| b != 0).map(|&b| b as u8 as char).collect();
    !matches!(name.as_str(), "msdos" | "exfat" | "ntfs" | "ufsd_NTFS")
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn real_modes(_dir: &Path) -> bool {
    true
}

impl Entry {
    pub fn from_path(path: &Path) -> Option<Entry> {
        // (asked one by one, often in the same folder: the last folder's answer kept)
        static LAST: std::sync::Mutex<Option<(PathBuf, Fs)>> = std::sync::Mutex::new(None);
        let fs = match path.parent() {
            None => Fs::writable(true),
            Some(dir) => {
                let mut last = LAST.lock().unwrap();
                match &*last {
                    Some((d, m)) if d == dir => *m,
                    _ => {
                        let m = Fs::of(dir);
                        *last = Some((dir.to_path_buf(), m));
                        m
                    }
                }
            }
        };
        Self::from_path_in(path, fs)
    }

    /// As [`from_path`](Self::from_path), knowing whether its file system keeps real
    /// permissions (asked once per folder).
    pub fn from_path_in(path: &Path, fs: Fs) -> Option<Entry> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let lmeta = std::fs::symlink_metadata(path).ok()?;
        let is_symlink = lmeta.file_type().is_symlink();
        let (meta, broken) = if is_symlink {
            match std::fs::metadata(path) {
                Ok(m) => (m, false),
                Err(_) => (lmeta, true),
            }
        } else {
            (lmeta, false)
        };
        let is_dir = meta.is_dir();
        Some(Entry {
            hidden: is_hidden(&name, &meta),
            kind: kind_of(&name, is_dir),
            name,
            path: path.to_path_buf(),
            is_dir,
            is_symlink,
            broken,
            size: if is_dir { 0 } else { meta.len() },
            modified: meta.modified().ok(),
            empty: false,
            perm: if broken { Perm::default() } else { Perm::of(&meta, fs) },
            mode: mode_of(&meta).map(|m| m.0),
            uid: mode_of(&meta).map_or(0, |m| m.1),
        })
    }
}

#[cfg(windows)]
fn is_hidden(name: &str, meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    name.starts_with('.') || meta.file_attributes() & 0x2 != 0
}

#[cfg(not(windows))]
fn is_hidden(name: &str, _meta: &std::fs::Metadata) -> bool {
    name.starts_with('.')
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SortKey {
    #[default]
    Name,
    Modified,
    Size,
    Extension,
}

impl SortKey {
    pub fn next(self) -> SortKey {
        match self {
            SortKey::Name => SortKey::Modified,
            SortKey::Modified => SortKey::Size,
            SortKey::Size => SortKey::Extension,
            SortKey::Extension => SortKey::Name,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Modified => "date",
            SortKey::Size => "size",
            SortKey::Extension => "type",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, serde::Deserialize, serde::Serialize)]
pub struct Sort {
    pub key: SortKey,
    pub reverse: bool,
}

/// All entries of `dir` (hidden ones included; the view decides).
/// Folders beyond this many in one listing aren't checked for being empty.
const EMPTY_CHECKS: usize = 2000;

/// Which folders aren't checked for being empty: see [`empty_folders`].
pub fn read_dir(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut out = Vec::new();
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        // not a folder on disk: a collection, or maybe one inside an archive
        Err(_) if crate::collection::is_collection(dir) => return crate::collection::entries(dir),
        // not a folder on disk: maybe one inside an archive
        Err(e) => {
            return match crate::archive::split(dir) {
                Some((archive, inner)) => crate::archive::read_dir(&archive, &inner, dir),
                None => Err(e),
            };
        }
    };
    let fs = Fs::of(dir);
    for e in rd {
        let Ok(e) = e else { continue };
        if let Some(entry) = Entry::from_path_in(&e.path(), fs) {
            out.push(entry);
        }
    }
    Ok(out)
}

/// The folders among `entries` that are empty (opening them yields nothing; symlinked
/// folders aren't entered), at most [`EMPTY_CHECKS`] looked at. Slow on some file
/// systems (exFAT reads a whole big folder for its first entry): run it in a worker.
/// Stops early (with what it found) once `wanted` says no: the list moved on.
pub fn empty_folders(entries: &[Entry], wanted: impl Fn() -> bool) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|e| e.is_dir && !e.is_symlink)
        .take(EMPTY_CHECKS)
        .take_while(|_| wanted())
        .filter(|e| std::fs::read_dir(&e.path).is_ok_and(|mut r| r.next().is_none()))
        .map(|e| e.path.clone())
        .collect()
}

/// Natural, case-insensitive comparison: "file2" before "file10"; punctuation and symbols
/// (`_`, `!`, `-`, …) before digits, digits before letters (as Finder and Explorer do; the
/// code points would put `_` after the digits).
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let (mut ai, mut bi) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (ai.peek().copied(), bi.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let mut na = String::new();
                while let Some(c) = ai.peek().copied().filter(|c| c.is_ascii_digit()) {
                    na.push(c);
                    ai.next();
                }
                let mut nb = String::new();
                while let Some(c) = bi.peek().copied().filter(|c| c.is_ascii_digit()) {
                    nb.push(c);
                    bi.next();
                }
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let o = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if o != Ordering::Equal {
                    return o;
                }
            }
            (Some(x), Some(y)) => {
                let (lx, ly) = (x.to_lowercase().next().unwrap_or(x), y.to_lowercase().next().unwrap_or(y));
                if lx != ly {
                    let class = |c: char| if c.is_alphanumeric() { if c.is_ascii_digit() { 1 } else { 2 } } else { 0 };
                    return class(lx).cmp(&class(ly)).then(lx.cmp(&ly));
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Folders first, then by the sort key. `size_of` gives folder sizes (if known).
pub fn sort_entries(entries: &mut [Entry], sort: Sort, size_of: &dyn Fn(&Entry) -> Option<u64>) {
    entries.sort_by(|a, b| {
        let dirs = b.is_dir.cmp(&a.is_dir);
        if dirs != std::cmp::Ordering::Equal {
            return dirs;
        }
        let o = match sort.key {
            SortKey::Name => natural_cmp(&a.name, &b.name),
            // newest first, biggest first: what one usually wants
            SortKey::Modified => b.modified.cmp(&a.modified).then_with(|| natural_cmp(&a.name, &b.name)),
            SortKey::Size => {
                let (sa, sb) = (size_of(a).unwrap_or(a.size), size_of(b).unwrap_or(b.size));
                sb.cmp(&sa).then_with(|| natural_cmp(&a.name, &b.name))
            }
            SortKey::Extension => {
                let ext = |e: &Entry| e.name.rsplit_once('.').map(|(_, x)| x.to_ascii_lowercase()).unwrap_or_default();
                ext(a).cmp(&ext(b)).then_with(|| natural_cmp(&a.name, &b.name))
            }
        };
        if sort.reverse { o.reverse() } else { o }
    });
}

/// 1234 → "1.2K", in powers of 1024, at most 4 characters.
pub fn human_size(n: u64) -> String {
    // the same as the list's size column: powers of 1000, one decimal
    const UNITS: [&str; 6] = ["", "k", "M", "G", "T", "P"];
    if n < 1000 {
        return n.to_string();
    }
    let mut v = n as f64;
    let mut u = 0;
    while v >= 1000.0 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    // 999.97k rounds to "1000.0": that is 1.0M
    if v >= 999.95 && u < UNITS.len() - 1 {
        v /= 1000.0;
        u += 1;
    }
    format!("{v:.1}{}", UNITS[u])
}

/// A size to glance at (free space): whole units from 10 on ("463G"), one decimal below
/// ("1.4G").
pub fn rough_size(n: u64) -> String {
    let s = human_size(n);
    match s.split_once('.') {
        Some((whole, rest)) if whole.len() >= 2 => {
            // round, not cut: 463.6G is 464G
            let unit: String = rest.chars().filter(|c| !c.is_ascii_digit()).collect();
            let v: f64 = s.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().unwrap_or(0.0);
            let r = v.round() as u64;
            // 999.6M rounds up to the next unit: 1.0G
            const UNITS: [&str; 6] = ["", "k", "M", "G", "T", "P"];
            match UNITS.iter().position(|u| *u == unit) {
                Some(i) if r >= 1000 && i + 1 < UNITS.len() => format!("1.0{}", UNITS[i + 1]),
                _ => format!("{r}{unit}"),
            }
        }
        _ => s,
    }
}

/// "name (2).ext" style alternatives for a name that is taken.
pub fn free_name(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if std::fs::symlink_metadata(&first).is_err() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    for i in 2.. {
        let p = dir.join(format!("{stem} ({i}){ext}"));
        if std::fs::symlink_metadata(&p).is_err() {
            return p;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_read_as_ls_writes_them() {
        assert_eq!(mode_text(0o755), "rwxr-xr-x (755)");
        assert_eq!(mode_text(0o600), "rw------- (600)");
        assert_eq!(mode_text(0o4755), "rwsr-xr-x (4755)");
        assert_eq!(mode_text(0o1777), "rwxrwxrwt (1777)");
        assert_eq!(mode_text(0o2644), "rw-r-Sr-- (2644)");
    }

    #[cfg(unix)]
    #[test]
    fn only_what_is_unusual_about_permissions_is_said() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let set = |name: &str, mode: u32, dir: bool| {
            let p = d.path().join(name);
            if dir { std::fs::create_dir(&p).unwrap() } else { std::fs::write(&p, "x").unwrap() }
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
            p
        };
        let words = |p: &Path, modes: bool| Entry::from_path_in(p, Fs::writable(modes)).unwrap().perm.words().into_iter().map(|(w, _)| w).collect::<Vec<_>>();
        let plain = set("plain.txt", 0o644, false);
        let script = set("run.sh", 0o755, false);
        let locked = set("key", 0o400, false);
        let open = set("open.txt", 0o666, false);
        // (the nix build's sandbox refuses set-uid bits: that part is then skipped)
        let suid = d.path().join("helper");
        std::fs::write(&suid, "x").unwrap();
        let suid_ok = std::fs::set_permissions(&suid, std::fs::Permissions::from_mode(0o4755)).is_ok();
        let shared = set("tmp", 0o1777, true);
        let closed = set("closed", 0o000, true);
        let as_root = me().0 == 0;
        assert!(words(&plain, true).is_empty(), "a normal file says nothing");
        assert_eq!(words(&script, true), ["executable"]);
        assert_eq!(words(&script, false), Vec::<&str>::new(), "FAT and friends: not said");
        assert_eq!(words(&open, true), ["writable by all"]);
        let on_read_only = |p: &Path| Entry::from_path_in(p, Fs { modes: true, read_only: true }).unwrap().perm.words().into_iter().map(|(w, _)| w).collect::<Vec<_>>();
        assert!(on_read_only(&open).is_empty(), "a read-only mount: nobody writes it, whatever the bits say");
        assert_eq!(on_read_only(&script), ["executable"]);
        if !as_root {
            assert!(on_read_only(&locked).is_empty(), "read-only is said once, in the frame");
        }
        if suid_ok {
            assert_eq!(words(&suid, true), ["executable", "set-uid"]);
            assert!(Entry::from_path_in(&suid, Fs::writable(true)).unwrap().perm.words()[1].1, "worth a second look");
        }
        assert!(words(&shared, true).is_empty(), "the sticky bit: writable by all on purpose");
        if !as_root {
            assert_eq!(words(&locked, true), ["read-only"]);
            assert_eq!(words(&closed, true), ["no access"]);
        }
        assert_eq!(Entry::from_path(&locked).unwrap().mode, Some(0o400));
        assert_eq!(other_owner(me().0), None, "yours: no owner shown");
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn rough_sizes_for_free_space() {
        assert_eq!(rough_size(463_200_000_000), "463G");
        assert_eq!(rough_size(463_600_000_000), "464G");
        assert_eq!(rough_size(16_100_000_000), "16G");
        assert_eq!(rough_size(1_400_000_000), "1.4G", "below 10: the decimal tells");
        assert_eq!(rough_size(999_700_000), "1.0G", "rounds up to the next unit");
        assert_eq!(rough_size(512), "512");
    }

    #[test]
    fn empty_folders_are_found() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("none")).unwrap();
        std::fs::create_dir_all(d.path().join("some/inner")).unwrap();
        std::fs::write(d.path().join("file"), "x").unwrap();
        let entries = read_dir(d.path()).unwrap();
        let found = empty_folders(&entries, || true);
        let empty = |n: &str| found.contains(&d.path().join(n));
        assert!(empty("none"));
        assert!(!empty("some"));
        assert!(!empty("file"));
    }

    #[test]
    fn natural_order() {
        let mut v = vec!["file10", "file2", "File1", "a", "B"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["a", "B", "File1", "file2", "file10"]);
        // punctuation, then digits, then letters
        let mut v = vec!["Aardbei", "3Pixels", "_img", "!Show", "__analyze", "10x", "b_c", "b1"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, vec!["!Show", "__analyze", "_img", "3Pixels", "10x", "Aardbei", "b_c", "b1"]);
    }

    #[test]
    fn sizes() {
        assert_eq!(human_size(0), "0");
        assert_eq!(human_size(999), "999");
        assert_eq!(human_size(1000), "1.0k");
        assert_eq!(human_size(1536), "1.5k");
        assert_eq!(human_size(999_970), "1.0M");
        assert_eq!(human_size(105_000_000), "105.0M");
        assert_eq!(human_size(3_000_000_000), "3.0G");
    }

    #[test]
    fn free_names() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a.txt"));
        std::fs::write(d.path().join("a.txt"), "").unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a (2).txt"));
        std::fs::write(d.path().join("a (2).txt"), "").unwrap();
        assert_eq!(free_name(d.path(), "a.txt"), d.path().join("a (3).txt"));
        std::fs::create_dir(d.path().join("dir")).unwrap();
        assert_eq!(free_name(d.path(), "dir"), d.path().join("dir (2)"));
    }

    #[test]
    fn folders_first() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "x").unwrap();
        std::fs::create_dir(d.path().join("z")).unwrap();
        let mut e = read_dir(d.path()).unwrap();
        sort_entries(&mut e, Sort::default(), &|_| None);
        assert_eq!(e[0].name, "z");
        assert!(e[0].is_dir);
        assert_eq!(e[1].name, "a.txt");
    }
}
