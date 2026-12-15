//! lazyfile's private folder for files of its own (entries unpacked for a look, video
//! frames, PDF pages, the list for renaming in an editor): one only this user can get
//! at. Not a shared /tmp, where another user could put a file (or a link) at a name
//! lazyfile is about to use.
use std::path::PathBuf;

/// `<private>/<sub>`, made when missing: the runtime folder ($XDG_RUNTIME_DIR), else
/// lazyfile's cache folder. Refused when it, or lazyfile's folder above it, is a link or
/// someone else's; opened up to others, it's closed again.
pub fn dir(sub: &str) -> Result<PathBuf, String> {
    // (tests: never in the user's folders)
    let base = if cfg!(test) { Some(std::env::temp_dir().join(format!("lazyfile-test-{}", std::process::id()))) } else { dirs::runtime_dir().or_else(dirs::cache_dir) };
    let top = base.ok_or("no private folder")?.join("lazyfile");
    let dir = top.join(sub);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    for d in [&top, &dir] {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let m = std::fs::symlink_metadata(d).map_err(|e| e.to_string())?;
        // SAFETY: getuid has no preconditions
        if m.file_type().is_symlink() || !m.is_dir() || m.uid() != unsafe { libc::getuid() } {
            return Err(format!("{} isn't a private folder", d.display()));
        }
        if m.mode() & 0o077 != 0 {
            std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)).map_err(|e| e.to_string())?;
        }
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    #[test]
    #[cfg(unix)]
    fn private_and_closed() {
        use std::os::unix::fs::PermissionsExt;
        let d = super::dir("check").unwrap();
        assert!(d.is_dir());
        let mode = std::fs::metadata(&d).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only this user: {mode:o}");
        // opened up: closed again
        std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o777)).unwrap();
        super::dir("check").unwrap();
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o077, 0);
    }
}
