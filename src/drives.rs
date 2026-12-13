//! Drives: USB sticks, SD cards and external disks the desktop mounted. Found in the
//! mount table (polled by a worker), shown in the sidebar with their free space.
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
    pub free: u64,
    pub total: u64,
    /// The space number it borrows (0-based) while plugged in: set by the app.
    pub slot: Option<usize>,
}

impl Drive {
    /// Free space as a share of the total, 0.0 … 1.0.
    pub fn free_share(&self) -> f64 {
        if self.total == 0 { 1.0 } else { self.free as f64 / self.total as f64 }
    }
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
pub fn parse(mounts: &str, roots: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    for l in mounts.lines() {
        let mut it = l.split_whitespace();
        let (Some(dev), Some(mp), Some(fs)) = (it.next(), it.next(), it.next()) else { continue };
        // local disks only: network mounts aren't drives to plug out
        if !dev.starts_with("/dev/") {
            continue;
        }
        let mp = PathBuf::from(unescape(mp));
        if roots.iter().any(|r| mp.starts_with(r) && mp != *r) && !out.iter().any(|(p, _)| *p == mp) {
            out.push((mp, fs.to_string()));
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

#[cfg(not(unix))]
pub fn same_fs(_a: &Path, _b: &Path) -> bool {
    true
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

#[cfg(not(unix))]
pub fn space(_p: &Path) -> Option<(u64, u64)> {
    None
}

/// The drives now, with their free space.
pub fn scan(roots: &[PathBuf]) -> Vec<Drive> {
    let text = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
    parse(&text, roots)
        .into_iter()
        .filter_map(|(root, fs)| {
            let (free, total) = space(&root)?;
            let label = root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| root.display().to_string());
            Some(Drive { root, label, fs, free, total, slot: None })
        })
        .collect()
}

/// Poll the drives every two seconds; `out` gets the list whenever it changed (drives
/// came or went, or their free space moved).
pub fn watch(roots: Vec<PathBuf>, out: impl Fn(Vec<Drive>) + Send + 'static) {
    std::thread::Builder::new()
        .name("drives".into())
        .spawn(move || {
            let mut last: Option<Vec<Drive>> = None;
            loop {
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
    fn finds_drives_in_the_mount_table() {
        let roots = vec![PathBuf::from("/run/media/me"), PathBuf::from("/mnt")];
        let mounts = "\
/dev/nvme0n1p2 / ext4 rw 0 0
/dev/sdb1 /run/media/me/STICK vfat rw 0 0
/dev/sdc1 /run/media/me/My\\040Card exfat rw 0 0
//server/share /mnt/share cifs rw 0 0
tmpfs /run/media/me/tmp tmpfs rw 0 0
/dev/sdd1 /mnt ext4 rw 0 0
";
        let found = parse(mounts, &roots);
        assert_eq!(
            found,
            vec![(PathBuf::from("/run/media/me/STICK"), "vfat".to_string()), (PathBuf::from("/run/media/me/My Card"), "exfat".to_string())],
            "block devices below a root only"
        );
    }

    #[test]
    fn free_space_of_a_folder() {
        let d = tempfile::tempdir().unwrap();
        let (free, total) = space(d.path()).expect("statvfs");
        assert!(total > 0 && free <= total);
    }
}
