//! Drives: USB sticks, SD cards and external disks the desktop mounted (on Windows: the
//! drive letters, the built-in disks too). Found in the mount table or the drive letters
//! (polled by a worker), shown in the sidebar with their free space.
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// Where it is mounted.
    pub root: PathBuf,
    /// Its name: the mount folder's name (the desktop names it after the volume label).
    pub label: String,
    /// File system type (vfat, exfat, ext4, …).
    pub fs: String,
    /// The block device (/dev/sdb1).
    pub dev: String,
    pub free: u64,
    pub total: u64,
    /// Mounted read-only (`ro`): nothing can be written there.
    pub read_only: bool,
    /// A disk that stays (Windows' built-in drives, `C:`): listed, never ejected, and its
    /// folders can be bookmarked.
    pub internal: bool,
}

impl Drive {
    /// Free space as a share of the total, 0.0 … 1.0.
    pub fn free_share(&self) -> f64 {
        if self.total == 0 { 1.0 } else { self.free as f64 / self.total as f64 }
    }

    /// Its short name, for the path line: a drive letter alone (`C:`, not `C: Windows`),
    /// else the label.
    pub fn short_name(&self) -> String {
        match self.label.split_once(' ') {
            Some((letter, _)) if letter.len() == 2 && letter.ends_with(':') => letter.to_string(),
            _ => self.label.clone(),
        }
    }
}

/// The file system's UUID of a block device (`/dev/sdb1`), from `/dev/disk/by-uuid`:
/// the same drive keeps it wherever it is mounted.
#[cfg(not(windows))]
pub fn fs_uuid(dev: &str) -> Option<String> {
    let dev = std::fs::canonicalize(dev).ok()?;
    std::fs::read_dir("/dev/disk/by-uuid").ok()?.flatten().find_map(|e| {
        (std::fs::canonicalize(e.path()).ok()? == dev).then(|| e.file_name().to_string_lossy().into_owned())
    })
}

/// The volume's serial number (`dev` is the drive's root, `E:\`), written as Linux writes
/// a FAT file system's UUID: the same stick keeps it under any letter.
#[cfg(windows)]
pub fn fs_uuid(dev: &str) -> Option<String> {
    let s = win::volume(Path::new(dev))?.serial;
    Some(format!("{:04X}-{:04X}", s >> 16, s & 0xFFFF))
}

/// Where desktops mount removable drives (the user's own folders first).
pub fn default_roots() -> Vec<PathBuf> {
    let user = std::env::var("USER").unwrap_or_default();
    let mut v = Vec::new();
    if !user.is_empty() {
        v.push(PathBuf::from("/run/media").join(&user));
        v.push(PathBuf::from("/media").join(&user));
    }
    v.push(PathBuf::from("/media"));
    v.push(PathBuf::from("/mnt"));
    v
}

/// The drives in a mount table (the text of /proc/mounts): block devices mounted below
/// one of `roots` (not a root itself), in mount order.
/// Drives in the mount table: (mount point, file system, device, read-only).
pub fn parse(mounts: &str, roots: &[PathBuf]) -> Vec<(PathBuf, String, String, bool)> {
    let mut out: Vec<(PathBuf, String, String, bool)> = Vec::new();
    for l in mounts.lines() {
        let mut it = l.split_whitespace();
        let (Some(dev), Some(mp), Some(fs)) = (it.next(), it.next(), it.next()) else { continue };
        let ro = it.next().is_some_and(|o| o.split(',').any(|o| o == "ro"));
        // local disks only: network mounts aren't drives to plug out
        // phones (ifuse) count wherever they are mounted
        let phone = fs == crate::phones::FS;
        if !dev.starts_with("/dev/") && !phone {
            continue;
        }
        let mp = PathBuf::from(unescape(mp));
        if (phone || roots.iter().any(|r| mp.starts_with(r) && mp != *r)) && !out.iter().any(|(p, ..)| *p == mp) {
            out.push((mp, fs.to_string(), dev.to_string(), ro));
        }
    }
    out
}

/// /proc/mounts writes spaces and the like as octal escapes (`\040`).
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c)) {
            out.push((b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0'));
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `a` and `b` are on the same file system (a move there is a rename).
#[cfg(unix)]
pub fn same_fs(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev(),
        _ => true,
    }
}

#[cfg(windows)]
pub fn same_fs(a: &Path, b: &Path) -> bool {
    match (win::volume_root(a), win::volume_root(b)) {
        (Some(x), Some(y)) => x.as_os_str().eq_ignore_ascii_case(y.as_os_str()),
        _ => true,
    }
}

#[cfg(not(any(unix, windows)))]
pub fn same_fs(_a: &Path, _b: &Path) -> bool {
    true
}

/// The file system type holding `p`, lowercase: "ntfs", "fat32", "exfat".
#[cfg(windows)]
pub fn fs_type(p: &Path) -> Option<String> {
    Some(win::volume(&win::volume_root(p)?)?.fs.to_lowercase())
}

/// The file system type holding `p` (from the mount table), e.g. "vfat".
#[cfg(not(windows))]
pub fn fs_type(p: &Path) -> Option<String> {
    #[cfg(test)]
    if let Some(fs) = TEST_FS.with(|t| t.borrow().clone()) {
        return Some(fs);
    }
    let p = std::fs::canonicalize(p).ok()?;
    let text = std::fs::read_to_string("/proc/mounts").ok()?;
    text.lines()
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let _dev = it.next()?;
            let mp = PathBuf::from(unescape(it.next()?));
            Some((mp, it.next()?.to_string()))
        })
        .filter(|(mp, _)| p.starts_with(mp))
        .max_by_key(|(mp, _)| mp.as_os_str().len())
        .map(|(_, fs)| fs)
}

#[cfg(test)]
thread_local! {
    /// Tests: the file system every path is on (a FAT drive, without one).
    pub static TEST_FS: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// Tests: folders taken as on a read-only mount (and everything below them).
    pub static TEST_RO: std::cell::RefCell<Vec<PathBuf>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// FAT32 holds no file of 4 GiB or more.
pub const FAT_MAX_FILE: u64 = 4 * 1024 * 1024 * 1024 - 1;

/// What would go wrong copying `items` (name, size, is folder) onto a file system of type
/// `fs` with `free` bytes: a message naming the problem and the first items, or None.
pub fn check_fit(items: &[(String, u64, bool)], fs: &str, free: Option<u64>, target: &str) -> Option<String> {
    let needed: u64 = items.iter().filter(|i| !i.2).map(|i| i.1).sum();
    let human = crate::listing::human_size;
    if let Some(free) = free
        && needed > free
    {
        return Some(format!("Not enough room on {target}: needs {}, {} free", human(needed), human(free)));
    }
    let first = |v: &[&String]| {
        let mut s = v.iter().take(3).map(|n| visible_name(n)).collect::<Vec<_>>().join(", ");
        if v.len() > 3 {
            s.push_str(", …");
        }
        s
    };
    let fat32 = matches!(fs, "vfat" | "msdos" | "fat" | "fat32");
    if fat32 {
        let big: Vec<&String> = items.iter().filter(|i| !i.2 && i.1 > FAT_MAX_FILE).map(|i| &i.0).collect();
        if !big.is_empty() {
            return Some(format!("{target} is FAT32, which holds no file over 4 GB: {} ({})", first(&big), big.len()));
        }
    }
    if fat32 || fs == "exfat" {
        let bad: Vec<&String> = items.iter().filter(|i| !fat_name_ok(&i.0)).map(|i| &i.0).collect();
        if !bad.is_empty() {
            return Some(format!("{target} ({fs}) can't hold these names (no : ? * \" < > | \\, no trailing dot or space): {} ({})", first(&bad), bad.len()));
        }
    }
    None
}

/// Whether a file system has FAT's rules for names (FAT, exFAT).
pub fn fat_names(fs: &str) -> bool {
    matches!(fs, "vfat" | "msdos" | "fat" | "fat32" | "exfat")
}

/// A name FAT and exFAT accept: each character they can't hold as `_` (a trailing dot or
/// space too).
pub fn fat_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c < ' ' || "\"*/:<>?\\|".contains(c) { '_' } else { c }).collect();
    // (dots and spaces are one byte each)
    let keep = s.trim_end_matches(['.', ' ']).len();
    let n = s.len() - keep;
    s.truncate(keep);
    s.push_str(&"_".repeat(n));
    s
}

/// A name with what can't be seen made visible (`Icon\r`: the carriage return a Mac
/// folder's custom icon file ends in), a trailing space as `␠`.
pub fn visible_name(name: &str) -> String {
    let mut s: String = name.chars().map(|c| if c < ' ' || c == '\u{7f}' { c.escape_default().to_string() } else { c.to_string() }).collect();
    if s.ends_with(' ') {
        s.pop();
        s.push('␠');
    }
    s
}

/// A name FAT and exFAT accept.
pub fn fat_name_ok(name: &str) -> bool {
    !name.chars().any(|c| c < ' ' || "\"*/:<>?\\|".contains(c)) && !name.ends_with('.') && !name.ends_with(' ')
}

/// The commands that eject a drive, tried in order until one unmounts it: udisks
/// (unmount, then power off the stick, as the desktop does), gio, plain umount. The
/// second command of a pair (power off) may fail: unmounted is safe to pull.
pub fn eject_commands(d: &Drive, have: impl Fn(&str) -> bool) -> Vec<Vec<String>> {
    let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
    let root = d.root.to_string_lossy().into_owned();
    let mut out = Vec::new();
    // a phone: a FUSE mount
    if d.fs == crate::phones::FS {
        for t in ["fusermount3", "fusermount"] {
            if have(t) {
                out.push(s(&[t, "-u", &root]));
            }
        }
        out.push(s(&["umount", &root]));
        return out;
    }
    if have("udisksctl") {
        out.push(s(&["udisksctl", "unmount", "--no-user-interaction", "-b", &d.dev]));
    }
    if have("gio") {
        out.push(s(&["gio", "mount", "-u", &root]));
    }
    out.push(s(&["umount", &root]));
    out
}

/// Why drive `d` can't be ejected, if it can't.
pub fn cant_eject(d: &Drive) -> Option<String> {
    d.internal.then(|| format!("{} is a built-in disk: nothing to eject", d.label))
}

/// Unmount (flushing what's still being written), then power the stick off when udisks is
/// there. Ok(powered off) or the last error.
pub fn eject(d: &Drive) -> Result<bool, String> {
    if cfg!(windows) {
        return Err("lazyfile can't eject on Windows yet: use Safely Remove Hardware".into());
    }
    if d.fs == crate::phones::FS {
        crate::phones::ejected(&d.root);
    }
    let have = |t: &str| std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(t).is_file()));
    // the first way's error says most (udisks: "target is busy"); the fallbacks' are
    // about themselves (gio on btrfs: "Error finding object for block device 0:68")
    let mut first: Option<String> = None;
    for cmd in eject_commands(d, have) {
        match std::process::Command::new(&cmd[0]).args(&cmd[1..]).output() {
            Ok(o) if o.status.success() => {
                let off = cmd[0] == "udisksctl"
                    && std::process::Command::new("udisksctl").args(["power-off", "--no-user-interaction", "-b", &d.dev]).output().is_ok_and(|o| o.status.success());
                return Ok(off);
            }
            Ok(o) => {
                let e = String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("failed").to_string();
                first.get_or_insert(e);
            }
            Err(e) => {
                first.get_or_insert(e.to_string());
            }
        }
    }
    let why = first.unwrap_or_else(|| "no way to unmount".into());
    // in use: by whom (a program with a folder open there, or a file)
    let users = users_of(&d.root);
    if !users.is_empty() {
        return Err(format!("in use by {}: close it there, then eject again", users.join(", ")));
    }
    Err(why)
}

/// The programs (their names) with a folder or file open below `root`; not lazyfile
/// itself. Linux only (from /proc); elsewhere none.
pub fn users_of(root: &Path) -> Vec<String> {
    let me = std::process::id().to_string();
    let mut out: Vec<String> = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else { return out };
    for e in rd.flatten() {
        let pid = e.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) || pid == me {
            continue;
        }
        let p = e.path();
        let below = |l: &Path| std::fs::read_link(l).is_ok_and(|t| t.starts_with(root));
        let holds = below(&p.join("cwd")) || std::fs::read_dir(p.join("fd")).is_ok_and(|fds| fds.flatten().any(|f| below(&f.path())));
        if holds && let Ok(name) = std::fs::read_to_string(p.join("comm")) {
            let name = name.trim().to_string();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

/// Free and total bytes of the file system holding `p`.
#[cfg(unix)]
pub fn space(p: &Path) -> Option<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the call to fill
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 {
        return None;
    }
    let frag = st.f_frsize as u64;
    Some((st.f_bavail as u64 * frag, st.f_blocks as u64 * frag))
}

#[cfg(windows)]
pub fn space(p: &Path) -> Option<(u64, u64)> {
    win::space(p)
}

#[cfg(not(any(unix, windows)))]
pub fn space(_p: &Path) -> Option<(u64, u64)> {
    None
}

/// Whether the file system holding `p` is mounted read-only (nothing there can be
/// written, whatever the permissions say).
#[cfg(unix)]
pub fn read_only(p: &Path) -> bool {
    #[cfg(test)]
    if TEST_RO.with(|t| t.borrow().iter().any(|r| p.starts_with(r))) {
        return true;
    }
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else { return false };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid C string and a zeroed struct for the call to fill
    unsafe { libc::statvfs(c.as_ptr(), &mut st) == 0 && st.f_flag & libc::ST_RDONLY != 0 }
}

/// Why nothing can be written in the folder `p`, if so: a drive mounted read-only, or a
/// folder that isn't yours to write in (a new drive's top folder often belongs to root).
/// Asked before anything is walked or copied.
pub fn cant_write(p: &Path) -> Option<String> {
    let name = p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned());
    if read_only(p) {
        return Some(format!("{name} is on a drive mounted read-only"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        use std::os::unix::fs::MetadataExt;
        let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
        // SAFETY: a valid C string
        if unsafe { libc::access(c.as_ptr(), libc::W_OK) } != 0 {
            let owner = std::fs::metadata(p).map(|m| m.uid()).ok();
            return Some(match owner {
                Some(0) => format!("{name} belongs to root: you can't write in it (once: sudo chown $USER \"{}\")", p.display()),
                _ => format!("{name}: no permission to write in it"),
            });
        }
    }
    None
}

#[cfg(windows)]
pub fn read_only(p: &Path) -> bool {
    win::volume_root(p).and_then(|r| win::volume(&r)).is_some_and(|v| v.read_only)
}

#[cfg(not(any(unix, windows)))]
pub fn read_only(_p: &Path) -> bool {
    false
}

/// The drives now, with their free space.
#[cfg(not(windows))]
pub fn scan(roots: &[PathBuf]) -> Vec<Drive> {
    let text = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    parse(&text, roots)
        .into_iter()
        .filter_map(|(root, fs, dev, read_only)| {
            let (free, total) = space(&root)?;
            let label = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
            Some(Drive { root, label, fs, dev, free, total, read_only, internal: false })
        })
        .collect()
}

/// The drives now: the local drive letters (built-in, removable, optical; not network
/// drives, which can hang while their server is away), with their free space. A drive with
/// nothing in it (a card reader, an optical drive) is left out.
#[cfg(windows)]
pub fn scan(_roots: &[PathBuf]) -> Vec<Drive> {
    win::quiet_errors();
    win::letters()
        .into_iter()
        .filter_map(|c| {
            let root = PathBuf::from(format!("{c}:\\"));
            let internal = match win::drive_type(&root) {
                win::DRIVE_FIXED | win::DRIVE_RAMDISK => true,
                win::DRIVE_REMOVABLE | win::DRIVE_CDROM => false,
                _ => return None,
            };
            let v = win::volume(&root)?;
            let (free, total) = space(&root)?;
            let label = if v.label.is_empty() { format!("{c}:") } else { format!("{c}: {}", v.label) };
            let dev = root.display().to_string();
            Some(Drive { root, label, fs: v.fs.to_lowercase(), dev, free, total, read_only: v.read_only, internal })
        })
        .collect()
}

/// The Windows calls for drives (kernel32).
#[cfg(windows)]
mod win {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    pub const DRIVE_REMOVABLE: u32 = 2;
    pub const DRIVE_FIXED: u32 = 3;
    pub const DRIVE_CDROM: u32 = 5;
    pub const DRIVE_RAMDISK: u32 = 6;
    const FILE_READ_ONLY_VOLUME: u32 = 0x0008_0000;
    const SEM_FAILCRITICALERRORS: u32 = 0x0001;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetVolumeInformationW(root: *const u16, name: *mut u16, name_len: u32, serial: *mut u32, max_component: *mut u32, flags: *mut u32, fs: *mut u16, fs_len: u32) -> i32;
        fn GetVolumePathNameW(path: *const u16, out: *mut u16, out_len: u32) -> i32;
        fn GetDiskFreeSpaceExW(dir: *const u16, avail: *mut u64, total: *mut u64, free: *mut u64) -> i32;
        fn SetThreadErrorMode(mode: u32, old: *mut u32) -> i32;
    }

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn text(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }

    /// No "insert a disk" dialog for an empty drive on this thread: the call just fails.
    pub fn quiet_errors() {
        let mut old = 0;
        // SAFETY: sets a flag of this thread; `old` is a u32 for the call to fill
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut old) };
    }

    /// The drive letters in use, A to Z.
    pub fn letters() -> Vec<char> {
        // SAFETY: no arguments
        let mask = unsafe { GetLogicalDrives() };
        (0..26u8).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i) as char).collect()
    }

    pub fn drive_type(root: &Path) -> u32 {
        // SAFETY: a NUL-terminated wide string
        unsafe { GetDriveTypeW(wide(root).as_ptr()) }
    }

    pub struct Volume {
        pub label: String,
        pub fs: String,
        pub serial: u32,
        pub read_only: bool,
    }

    /// The volume whose root is `root` (`C:\`, with the backslash); None when the drive is
    /// empty or not ready.
    pub fn volume(root: &Path) -> Option<Volume> {
        let (mut name, mut fs) = ([0u16; 261], [0u16; 261]);
        let (mut serial, mut max, mut flags) = (0u32, 0u32, 0u32);
        // SAFETY: a NUL-terminated wide string, two buffers with their lengths and three
        // u32s for the call to fill
        let ok = unsafe { GetVolumeInformationW(wide(root).as_ptr(), name.as_mut_ptr(), name.len() as u32, &mut serial, &mut max, &mut flags, fs.as_mut_ptr(), fs.len() as u32) };
        (ok != 0).then(|| Volume { label: text(&name), fs: text(&fs), serial, read_only: flags & FILE_READ_ONLY_VOLUME != 0 })
    }

    /// The root of the volume holding `p` (`D:\`, or the folder a disk is mounted in).
    pub fn volume_root(p: &Path) -> Option<PathBuf> {
        let p = std::path::absolute(p).ok()?;
        let mut buf = [0u16; 1024];
        // SAFETY: a NUL-terminated wide string and a buffer with its length
        if unsafe { GetVolumePathNameW(wide(&p).as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } == 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buf[..end])))
    }

    /// Free (for this user) and total bytes of the file system holding `p`.
    pub fn space(p: &Path) -> Option<(u64, u64)> {
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: a NUL-terminated wide string and three u64s for the call to fill
        if unsafe { GetDiskFreeSpaceExW(wide(p).as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
            return None;
        }
        Some((avail, total))
    }
}

/// Poll the drives every two seconds; `out` gets the list whenever it changed (drives
/// came or went, or their free space moved).
pub fn watch(roots: Vec<PathBuf>, phones: bool, out: impl Fn(Vec<Drive>) + Send + 'static, note: impl Fn(String) + Send + 'static) {
    std::thread::Builder::new()
        .name("drives".into())
        .spawn(move || {
            let mut last: Option<Vec<Drive>> = None;
            let mut failed = Vec::new();
            loop {
                // phones plugged in are mounted (and unmounted when they're gone)
                if phones {
                    let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
                    let mounted: Vec<PathBuf> = parse(&mounts, &[]).into_iter().filter(|m| m.1 == crate::phones::FS).map(|m| m.0).collect();
                    if let Some(n) = crate::phones::tend(&mounted, &mut failed) {
                        note(n);
                    }
                }
                let now = scan(&roots);
                if last.as_ref() != Some(&now) {
                    out(now.clone());
                    last = Some(now);
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .expect("spawn drives watcher");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_line_names_a_drive_letter_alone() {
        let d = |label: &str| Drive { root: PathBuf::from("x"), label: label.into(), fs: String::new(), dev: String::new(), free: 1, total: 2, read_only: false, internal: false };
        assert_eq!(d("C: Windows").short_name(), "C:");
        assert_eq!(d("D:").short_name(), "D:");
        assert_eq!(d("My Card").short_name(), "My Card");
    }

    #[test]
    fn finds_drives_in_the_mount_table() {
        let roots = vec![PathBuf::from("/run/media/me"), PathBuf::from("/mnt")];
        let mounts = "\
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/sdb1 /run/media/me/STICK vfat rw 0 0
/dev/sdc1 /run/media/me/My\\040Card exfat ro,nosuid 0 0
//server/share /mnt/share cifs rw 0 0
ifuse /run/user/1000/lazyfile/phones/Phone fuse.ifuse rw,nosuid,nodev 0 0
tmpfs /run/media/me/tmp tmpfs rw 0 0
/dev/sdd1 /mnt ext4 rw 0 0
";
        let found = parse(mounts, &roots);
        assert_eq!(
            found,
            vec![
                (PathBuf::from("/run/media/me/STICK"), "vfat".to_string(), "/dev/sdb1".to_string(), false),
                (PathBuf::from("/run/media/me/My Card"), "exfat".to_string(), "/dev/sdc1".to_string(), true),
                (PathBuf::from("/run/user/1000/lazyfile/phones/Phone"), "fuse.ifuse".to_string(), "ifuse".to_string(), false)
            ],
            "block devices below a root, and phones wherever they are"
        );
        // a phone comes off with fusermount, never udisks
        let phone = Drive { root: PathBuf::from("/x/Phone"), label: "Phone".into(), fs: "fuse.ifuse".into(), dev: "ifuse".into(), free: 1, total: 2, read_only: false, internal: false };
        let cmds = eject_commands(&phone, |t| t != "fusermount");
        assert_eq!(cmds.iter().map(|c| c[0].as_str()).collect::<Vec<_>>(), ["fusermount3", "umount"]);
    }

    #[test]
    fn checks_before_copying_onto_a_drive() {
        let f = |n: &str, s: u64| (n.to_string(), s, false);
        let ok = [f("a.txt", 10), ("docs".to_string(), 0, true)];
        assert_eq!(check_fit(&ok, "vfat", Some(100), "STICK"), None);
        assert!(check_fit(&ok, "vfat", Some(5), "STICK").unwrap().starts_with("Not enough room on STICK"));
        let big = [f("movie.mkv", FAT_MAX_FILE + 1)];
        assert!(check_fit(&big, "vfat", None, "STICK").unwrap().contains("FAT32"));
        assert_eq!(check_fit(&big, "exfat", None, "STICK"), None, "exFAT holds big files");
        let names = [f("a:b.txt", 1), f("end.", 1), f("fine.txt", 1)];
        let msg = check_fit(&names, "exfat", None, "STICK").unwrap();
        assert!(msg.contains("a:b.txt, end. (2)"), "{msg}");
        assert_eq!(check_fit(&names, "ext4", None, "DISK"), None, "Linux file systems take any name");
    }

    #[test]
    fn eject_tries_udisks_then_gio_then_umount() {
        let d = Drive { root: PathBuf::from("/run/media/me/STICK"), label: "STICK".into(), fs: "vfat".into(), dev: "/dev/sdb1".into(), free: 0, total: 0, read_only: false, internal: false };
        let all = eject_commands(&d, |_| true);
        assert_eq!(all.iter().map(|c| c[0].as_str()).collect::<Vec<_>>(), ["udisksctl", "gio", "umount"]);
        assert!(all[0].contains(&"/dev/sdb1".to_string()));
        assert_eq!(eject_commands(&d, |_| false), vec![vec!["umount".to_string(), "/run/media/me/STICK".to_string()]]);
    }

    #[cfg(windows)]
    #[test]
    fn lists_the_drive_letters() {
        let d = tempfile::tempdir().unwrap();
        let root = win::volume_root(d.path()).expect("volume of the temp folder");
        let drives = scan(&[]);
        let here = drives.iter().find(|x| x.root.as_os_str().eq_ignore_ascii_case(root.as_os_str())).expect("the temp folder's drive is listed");
        assert!(here.label.starts_with(&root.to_string_lossy()[..2]), "named by its letter: {}", here.label);
        assert!(here.total > 0 && !here.fs.is_empty());
        assert!(fs_uuid(&here.dev).is_some(), "a serial number for its index");
        assert!(same_fs(d.path(), &here.root));
        assert_eq!(fs_type(d.path()).as_deref(), Some(here.fs.as_str()));
    }

    #[test]
    fn built_in_disks_are_not_ejected() {
        let d = Drive { root: PathBuf::from("/"), label: "C:".into(), fs: "ntfs".into(), dev: String::new(), free: 0, total: 0, read_only: false, internal: true };
        assert!(cant_eject(&d).unwrap().contains("built-in"));
        assert_eq!(cant_eject(&Drive { internal: false, ..d }), None);
    }

    #[test]
    fn free_space_of_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let (free, total) = space(d.path()).expect("free space");
        assert!(total > 0 && free <= total);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_program_with_a_folder_open_on_a_drive_is_named() {
        let d = tempfile::tempdir().unwrap();
        assert!(users_of(d.path()).is_empty());
        let Ok(mut child) = std::process::Command::new("sleep").arg("5").current_dir(d.path()).spawn() else { return };
        // (until the child has become sleep: before, it has the test's name)
        let mut users = Vec::new();
        for _ in 0..50 {
            users = users_of(d.path());
            if users == ["sleep"] {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(users, ["sleep"]);
    }

}
