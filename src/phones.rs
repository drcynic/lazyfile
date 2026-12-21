//! iPhones and iPads over USB: mounted with `ifuse` (libimobiledevice) so they show up
//! as drives, with the same folders a desktop file manager shows (DCIM, Downloads, …).
//! Each app's own documents are not part of it. Without `idevice_id` and `ifuse`
//! nothing here happens.
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

/// The file system type of an ifuse mount in the mount table.
pub const FS: &str = "fuse.ifuse";

/// Where lazyfile mounts phones: a folder of its own in the runtime dir.
pub fn base() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_default();
    crate::private::dir("phones").unwrap_or_else(|_| std::env::temp_dir().join(format!("lazyfile-{user}")).join("phones"))
}

fn have(tool: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(tool).is_file()))
}

/// An Apple device on the USB bus (cheap: no command runs without one).
fn apple_on_usb() -> bool {
    std::fs::read_dir("/sys/bus/usb/devices").is_ok_and(|rd| rd.flatten().any(|e| std::fs::read_to_string(e.path().join("idVendor")).is_ok_and(|v| v.trim() == "05ac")))
}

/// The phones connected over USB: (device id, its name).
fn connected() -> Vec<(String, String)> {
    if !apple_on_usb() || !have("idevice_id") {
        return Vec::new();
    }
    let Ok(o) = Command::new("idevice_id").arg("-l").output() else { return Vec::new() };
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .map(|u| {
            let name = Command::new("idevicename").args(["-u", u]).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
            (u.to_string(), name.filter(|n| !n.is_empty()).unwrap_or_else(|| "iPhone".to_string()))
        })
        .collect()
}

/// The folder a phone is mounted on: its name, made safe for a folder name.
pub fn mount_point(base: &Path, name: &str) -> PathBuf {
    let safe: String = name.chars().map(|c| if c == '/' || c.is_control() { '-' } else { c }).collect();
    let safe = safe.trim_matches('.').trim();
    base.join(if safe.is_empty() { "iPhone" } else { safe })
}

/// What to mount: connected phones not mounted yet, not ejected and not failed lately.
pub fn to_mount(connected: &[(String, String)], mounted: &[PathBuf], skip: &HashSet<String>, base: &Path) -> Vec<(String, PathBuf)> {
    connected.iter().filter(|(u, _)| !skip.contains(u)).map(|(u, n)| (u.clone(), mount_point(base, n))).filter(|(_, p)| !mounted.contains(p)).collect()
}

/// Phones (by device id) lazyfile mounted, on which folder.
static MOUNTED: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());
/// Phones ejected: not mounted again until they're plugged in again.
static EJECTED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// A phone was ejected: leave it until it's plugged in again.
pub fn ejected(root: &Path) {
    let Ok(m) = MOUNTED.lock() else { return };
    if let Some((u, _)) = m.iter().find(|(_, p)| p == root)
        && let Ok(mut e) = EJECTED.lock()
    {
        e.get_or_insert_with(HashSet::new).insert(u.clone());
    }
}

/// Our mounts that no longer answer (the phone was unplugged while no lazyfile was
/// running, or ifuse died): they block mounting the phone again, and show as no drive.
pub fn stale(mounted: &[PathBuf], base: &Path, answers: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    mounted.iter().filter(|p| p.starts_with(base) && !answers(p)).cloned().collect()
}

/// One round of the drive watcher: mount phones that came, unmount the folders of
/// phones that went. `mounted`: the ifuse mounts in the mount table. Returns what to tell
/// the user (a phone that couldn't be mounted, e.g. not trusted yet).
pub fn tend(mounted: &[PathBuf], failed: &mut Vec<(String, std::time::Instant)>) -> Option<String> {
    let base = base();
    // dead mounts of ours first: unmounted, so the phone can be mounted again
    let dead = stale(mounted, &base, |p| std::fs::read_dir(p).is_ok());
    for p in &dead {
        unmount(p);
        if let Ok(mut m) = MOUNTED.lock() {
            m.retain(|(_, q)| q != p);
        }
    }
    let mounted: Vec<PathBuf> = mounted.iter().filter(|p| !dead.contains(p)).cloned().collect();
    let mounted = &mounted[..];
    let now = connected();
    let ids: HashSet<&str> = now.iter().map(|(u, _)| u.as_str()).collect();
    // gone: unplugged phones leave a dead mount behind
    if let Ok(mut m) = MOUNTED.lock() {
        m.retain(|(u, p)| {
            if ids.contains(u.as_str()) {
                return true;
            }
            unmount(p);
            false
        });
    }
    if let Ok(mut e) = EJECTED.lock() {
        e.get_or_insert_with(HashSet::new).retain(|u| ids.contains(u.as_str()));
    }
    failed.retain(|(u, t)| ids.contains(u.as_str()) && t.elapsed() < std::time::Duration::from_secs(10));
    if now.is_empty() || !have("ifuse") {
        return None;
    }
    let mut skip: HashSet<String> = EJECTED.lock().ok().and_then(|e| e.clone()).unwrap_or_default();
    skip.extend(failed.iter().map(|(u, _)| u.clone()));
    let mut note = None;
    for (udid, dir) in to_mount(&now, mounted, &skip, &base) {
        // only into an empty folder of our own
        if std::fs::create_dir_all(&dir).is_err() || std::fs::read_dir(&dir).map_or(true, |mut d| d.next().is_some()) {
            continue;
        }
        // -s: one request at a time. ifuse seeks and reads in two steps, so the kernel's
        // parallel read-ahead gets blocks from the wrong place: damaged copies, no error
        // (libimobiledevice/ifuse#107, in 1.2.1 too)
        match Command::new("ifuse").arg("-s").arg("-u").arg(&udid).arg(&dir).output() {
            Ok(o) if o.status.success() => {
                if let Ok(mut m) = MOUNTED.lock() {
                    m.push((udid, dir));
                }
            }
            res => {
                let _ = std::fs::remove_dir(&dir);
                let first = failed.iter().all(|(u, _)| *u != udid);
                failed.push((udid, std::time::Instant::now()));
                let why = match res {
                    Ok(o) => String::from_utf8_lossy(&o.stderr).trim().lines().last().unwrap_or("failed").to_string(),
                    Err(e) => e.to_string(),
                };
                if first {
                    let name = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    note = Some(format!("Couldn't open {name}: unlock it and tap \"Trust\" ({why})"));
                }
            }
        }
    }
    note
}

/// Unmount a phone's folder and take the folder away (only an empty one, ours).
fn unmount(dir: &Path) {
    // (lazily as the last try: a dead mount may still count as busy)
    let tries: [(&str, &[&str]); 5] = [("fusermount3", &["-u"]), ("fusermount", &["-u"]), ("umount", &[]), ("fusermount3", &["-uz"]), ("fusermount", &["-uz"])];
    for (cmd, args) in tries {
        if Command::new(cmd).args(args).arg(dir).output().is_ok_and(|o| o.status.success()) {
            break;
        }
    }
    if dir.starts_with(base()) {
        let _ = std::fs::remove_dir(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phones_mount_once_under_their_name() {
        let base = PathBuf::from("/run/user/1000/lazyfile/phones");
        assert_eq!(mount_point(&base, "My Phone"), base.join("My Phone"));
        assert_eq!(mount_point(&base, "a/b"), base.join("a-b"));
        assert_eq!(mount_point(&base, ".."), base.join("iPhone"));
        let connected = vec![("u1".to_string(), "One".to_string()), ("u2".to_string(), "Two".to_string()), ("u3".to_string(), "Three".to_string())];
        let mounted = vec![base.join("One")];
        let skip: HashSet<String> = ["u3".to_string()].into();
        assert_eq!(to_mount(&connected, &mounted, &skip, &base), vec![("u2".to_string(), base.join("Two"))]);
    }

    #[test]
    fn a_dead_mount_of_ours_is_found_others_left_alone() {
        let base = PathBuf::from("/run/user/1000/lazyfile/phones");
        let mounted = vec![base.join("One"), base.join("Two"), PathBuf::from("/mnt/iphone")];
        // Two doesn't answer; /mnt/iphone neither, but it isn't ours
        let dead = stale(&mounted, &base, |p| p == base.join("One"));
        assert_eq!(dead, vec![base.join("Two")]);
    }
}
