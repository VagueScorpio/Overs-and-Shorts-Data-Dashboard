//! Finds a place to keep the data: a `data` folder beside the exe.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn app_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default()
}

pub fn beside_exe() -> PathBuf {
    app_folder().join("data")
}

/// Creates the folder if needed and proves it can be written to. Windows
/// permissions are too involved to predict, so this writes a small file.
pub fn check(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".write-test-{}", std::process::id()));
    let written = OpenOptions::new().write(true).create_new(true).open(&probe).and_then(|mut f| f.write_all(b"ok"));
    let removed = fs::remove_file(&probe);
    written.and(removed)
}

/// Claims the folder for this copy of the app. `None` means another copy has
/// it. Windows lets go by itself if the app stops for any reason.
pub fn claim(dir: &Path) -> io::Result<Option<File>> {
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(dir.join("in-use.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

/// True if OneDrive copies this folder to the cloud.
pub fn is_in_onedrive(dir: &Path) -> bool {
    let roots = ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"].into_iter().filter_map(std::env::var_os);
    is_inside(dir, roots.map(PathBuf::from))
}

/// Said about a file saved in `dir`, if it will not stay on this PC.
pub fn cloud_note(dir: &Path) -> &'static str {
    if is_in_onedrive(dir) { " This folder is inside OneDrive, so Windows may copy it to the cloud." } else { "" }
}

fn is_inside(dir: &Path, roots: impl IntoIterator<Item = PathBuf>) -> bool {
    // Windows ignores case in paths.
    let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let dir = lower(dir);
    roots.into_iter().any(|r| !r.as_os_str().is_empty() && dir.starts_with(lower(&r)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_a_missing_folder_and_leaves_it_empty() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("a").join("data");
        check(&dir).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn refuses_a_place_that_cannot_hold_files() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("data");
        fs::write(&file, "a file where the folder should be").unwrap();
        assert!(check(&file).is_err());
        assert_eq!(fs::read(&file).unwrap(), b"a file where the folder should be");
    }

    #[test]
    fn only_one_claim_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let first = claim(root.path()).unwrap();
        assert!(first.is_some());
        assert!(claim(root.path()).unwrap().is_none());
        drop(first);
        assert!(claim(root.path()).unwrap().is_some());
    }

    #[test]
    fn spots_folders_inside_onedrive() {
        let roots = || [PathBuf::from(r"C:\Users\Sam\OneDrive"), PathBuf::new()];
        assert!(is_inside(Path::new(r"c:\users\sam\onedrive\Desktop\data"), roots()));
        assert!(!is_inside(Path::new(r"C:\Users\Sam\OneDrive backup\data"), roots()));
        assert!(!is_inside(Path::new(r"D:\data"), roots()));
    }
}
