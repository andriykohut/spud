//! File operations run on the user's behalf. They block on the file system,
//! so callers run them off the UI thread.

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

/// Where a delete sends files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delete {
    /// To the Recycle Bin (the trash on other systems), where they can be restored.
    ToTrash,
    /// Gone for good; folders go with everything inside them.
    Permanently,
}

/// The paths a delete left behind, with the first reason the OS gave.
#[derive(Debug)]
pub struct DeleteFailed {
    pub paths: Vec<PathBuf>,
    pub reason: String,
}

impl fmt::Display for DeleteFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.paths.len();
        let items = if count == 1 { "item" } else { "items" };
        write!(f, "Couldn't delete {count} {items}: {}", self.reason)
    }
}

/// Deletes `paths` the way `how` says.
///
/// Every path is attempted even when some fail; the error lists the paths
/// still present afterwards. Links are deleted themselves, never followed.
pub fn delete(paths: &[PathBuf], how: Delete) -> Result<(), DeleteFailed> {
    let mut reason = None;
    match how {
        Delete::ToTrash => {
            if let Err(e) = trash::delete_all(paths) {
                reason = Some(e.to_string());
            }
        }
        Delete::Permanently => {
            for path in paths {
                if let Err(e) = remove(path) {
                    reason.get_or_insert_with(|| e.to_string());
                }
            }
        }
    }
    let left: Vec<PathBuf> = paths
        .iter()
        .filter(|p| p.symlink_metadata().is_ok())
        .cloned()
        .collect();
    if left.is_empty() {
        Ok(())
    } else {
        Err(DeleteFailed {
            paths: left,
            reason: reason.unwrap_or_else(|| "the files are still there".into()),
        })
    }
}

/// Removes one path without following links: a folder with its contents, a
/// file, or the link itself.
fn remove(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if meta.is_dir() {
        std::fs::remove_dir_all(path)
    } else if meta.is_symlink() {
        // On Windows a directory symlink or junction needs remove_dir; other links need remove_file.
        std::fs::remove_file(path).or_else(|_| std::fs::remove_dir(path))
    } else {
        std::fs::remove_file(path)
    }
}
