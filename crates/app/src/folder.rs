//! Finds a place to keep the data: a `data` folder beside the exe.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub fn beside_exe() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default().join("data")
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
}
