//! Resolve platform folders once during background startup, including Linux XDG overrides.
use directories::UserDirs;
use std::path::{Path, PathBuf};

#[derive(Clone, Default)]
pub struct UserFolders {
    pub downloads: Option<PathBuf>,
    pub music: Option<PathBuf>,
}

impl UserFolders {
    pub fn discover() -> Self {
        let Some(dirs) = UserDirs::new() else {
            return Self::default();
        };
        let available = |path: &Path| available_directory(path, dirs.home_dir());
        Self {
            downloads: dirs.download_dir().and_then(available),
            music: dirs.audio_dir().and_then(available),
        }
    }
}

fn available_directory(path: &Path, home: &Path) -> Option<PathBuf> {
    // XDG can point a disabled directory at home. Never save to home implicitly.
    if !path.is_absolute() || path == home || path.to_str().is_none() {
        return None;
    }
    can_write_directory(path).then(|| path.to_owned())
}

/// Check the current process's access without writing to a user's library.
/// Run off the UI thread. Publication still handles changes after this check.
pub fn can_write_directory(path: &Path) -> bool {
    if !path.is_dir() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let Ok(path) = CString::new(path.as_os_str().as_bytes()) else {
            return false;
        };
        // SAFETY: path is NUL-terminated and remains alive for the call.
        let result = unsafe {
            libc::faccessat(
                libc::AT_FDCWD,
                path.as_ptr(),
                libc::W_OK | libc::X_OK,
                libc::AT_EACCESS,
            )
        };
        result == 0
    }
    #[cfg(not(unix))]
    {
        tempfile::tempfile_in(path).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_folder_must_be_available_and_distinct_from_home() {
        let home = tempfile::tempdir().unwrap();
        let downloads = home.path().join("Téléchargements");
        let available = |path| available_directory(path, home.path());
        assert!(available(home.path()).is_none());
        assert!(available(Path::new("Downloads")).is_none());
        assert!(available(&downloads).is_none());
        std::fs::create_dir(&downloads).unwrap();
        assert_eq!(available(&downloads), Some(downloads.clone()));
        let file = downloads.join("file");
        std::fs::write(&file, []).unwrap();
        assert!(available(&file).is_none());
    }
}
