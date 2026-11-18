//! File operations run on the user's behalf. They block on the file system,
//! so callers run them off the UI thread.

use std::{
    fmt, io,
    path::{Path, PathBuf},
};

use crate::recycle::{self, NotBinned};

/// Where a delete sends files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delete {
    /// To the Recycle Bin (the trash on other systems), where they can be restored.
    ToTrash,
    /// Gone for good; folders go with everything inside them.
    Permanently,
}

/// The paths a delete left behind: those it failed on, with the first reason
/// the OS gave, and those that can't go to the Recycle Bin.
#[derive(Debug)]
pub struct DeleteFailed {
    pub paths: Vec<PathBuf>,
    pub reason: String,
    /// Items left as they were because they can't go to the Recycle Bin (see
    /// [`NotBinned::CantGo`]); they aren't among `paths`.
    pub no_bin: Vec<PathBuf>,
}

impl fmt::Display for DeleteFailed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.paths.len();
        let items = if count == 1 { "item" } else { "items" };
        write!(f, "Couldn't delete {count} {items}: {}", self.reason)
    }
}

/// Deletes `paths` the way `how` says. None of them may be inside another.
///
/// Every path is attempted even when some fail; the error lists the paths
/// still present afterwards. An item that can't go to the Recycle Bin is
/// never deleted for good in its place. Links are deleted themselves, never
/// followed.
pub fn delete(paths: &[PathBuf], how: Delete) -> Result<(), DeleteFailed> {
    let mut reason = None;
    let mut no_bin = Vec::new();
    match how {
        Delete::ToTrash => {
            for (path, why) in recycle::to_bin(paths) {
                match why {
                    NotBinned::CantGo => no_bin.push(path),
                    NotBinned::Failed(e) => {
                        reason.get_or_insert(e);
                    }
                }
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
        .filter(|p| p.symlink_metadata().is_ok() && !no_bin.contains(p))
        .cloned()
        .collect();
    if left.is_empty() && no_bin.is_empty() {
        Ok(())
    } else {
        Err(DeleteFailed {
            paths: left,
            reason: reason.unwrap_or_else(|| "the files are still there".into()),
            no_bin,
        })
    }
}

/// Why `path` can't be renamed to `name`, or `None` if it can. An item never
/// clashes with itself, so a change of case alone is allowed.
pub fn rename_problem(path: &Path, name: &str) -> Option<String> {
    invalid_name(name).or_else(|| {
        let target = path.with_file_name(name);
        (target.symlink_metadata().is_ok() && !same_item(path, &target))
            .then(|| format!("\"{name}\" already exists"))
    })
}

/// Renames `path` to `name` within its folder and returns the new path.
/// Fails without touching anything when [`rename_problem`] finds a problem;
/// it never replaces an existing item.
pub fn rename(path: &Path, name: &str) -> io::Result<PathBuf> {
    if let Some(problem) = rename_problem(path, name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    let target = path.with_file_name(name);
    // shortcut: an item created between the check and the rename gets replaced; switch to
    // MoveFileExW without MOVEFILE_REPLACE_EXISTING / renameat2(RENAME_NOREPLACE) if that bites.
    std::fs::rename(path, &target)?;
    Ok(target)
}

/// Why `folders` can't be created in `dir`, or `None` if it can. `folders` is
/// one name or several separated by `/` (or `\` on Windows), each inside the
/// one before; empty parts are skipped.
pub fn new_folder_problem(dir: &Path, folders: &str) -> Option<String> {
    let mut path = dir.to_path_buf();
    for name in folder_names(folders) {
        if let Some(problem) = invalid_name(name) {
            return Some(problem);
        }
        path.push(name);
    }
    if path == dir {
        return Some("Name is empty".into());
    }
    path.symlink_metadata()
        .is_ok()
        .then(|| format!("\"{folders}\" already exists"))
}

/// Creates `folders` in `dir`, including any missing folders on the way (see
/// [`new_folder_problem`]). Returns the path of the first one, the one listed
/// in `dir`, and the folders it created, each inside the one before; folders
/// on the way that already existed aren't among them.
pub fn new_folder(dir: &Path, folders: &str) -> io::Result<(PathBuf, Vec<PathBuf>)> {
    if let Some(problem) = new_folder_problem(dir, folders) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, problem));
    }
    let path: PathBuf = folder_names(folders).fold(dir.to_path_buf(), |p, n| p.join(n));
    let mut made: Vec<PathBuf> = path
        .ancestors()
        .take_while(|a| a.symlink_metadata().is_err())
        .map(Path::to_path_buf)
        .collect();
    made.reverse();
    std::fs::create_dir_all(&path)?;
    let first = folder_names(folders).next().expect("checked non-empty");
    Ok((dir.join(first), made))
}

fn folder_names(folders: &str) -> impl Iterator<Item = &str> {
    let separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    folders.split(separator).filter(|name| !name.is_empty())
}

/// Why the file system can't store `name` as one item's name, ignoring
/// whether something already has it.
pub(crate) fn invalid_name(name: &str) -> Option<String> {
    if name.is_empty() {
        return Some("Name is empty".into());
    }
    if name == "." || name == ".." {
        return Some(format!("\"{name}\" is reserved"));
    }
    let forbidden = |c: char| match c {
        '/' | '\0' => true,
        '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => cfg!(windows),
        _ => cfg!(windows) && c.is_control(),
    };
    if let Some(c) = name.chars().find(|&c| forbidden(c)) {
        return Some(format!("Can't contain {c:?}"));
    }
    if cfg!(windows) {
        if name.ends_with([' ', '.']) {
            return Some("Can't end with a space or a dot".into());
        }
        // Windows keeps these device names even with an extension added, as in "con.txt".
        let stem = name.split('.').next().unwrap_or(name).trim_end();
        let device = ["CON", "PRN", "AUX", "NUL"]
            .iter()
            .any(|d| stem.eq_ignore_ascii_case(d))
            || (stem.len() == 4
                && matches!(stem.as_bytes()[3], b'1'..=b'9')
                && ["COM", "LPT"]
                    .iter()
                    .any(|d| stem[..3].eq_ignore_ascii_case(d)));
        if device {
            return Some(format!("\"{stem}\" is reserved by Windows"));
        }
    }
    None
}

/// Whether `a` and `b` are one item, such as two spellings of a name on a
/// case-insensitive file system. Links are compared themselves, not followed.
#[cfg(unix)]
fn same_item(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (a.symlink_metadata(), b.symlink_metadata()) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

/// Whether `a` and `b` are one item, such as two spellings of a name on a
/// case-insensitive file system.
#[cfg(windows)]
fn same_item(a: &Path, b: &Path) -> bool {
    // shortcut: canonicalize follows links, so two links to one target count as one item;
    // compare file IDs once std's MetadataExt::file_index is stable.
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// Removes one path without following links: a folder with its contents, a
/// file, or the link itself.
pub(crate) fn remove(path: &Path) -> io::Result<()> {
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
