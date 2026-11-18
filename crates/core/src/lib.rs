//! File manager logic that doesn't depend on a GUI toolkit: directory
//! listings and the queries panes run on them. Keeping it toolkit-free makes
//! it directly testable and lets it survive a toolkit change.

mod marks;
pub mod ops;
pub mod recycle;
pub mod transfer;
pub mod undo;

pub use marks::Marks;

use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// One directory entry as a pane shows it.
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// `name` lowercased, used for sorting and type-to-find.
    pub lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Size in bytes as the OS reports it (0 for folders on Windows).
    pub size: u64,
}

/// Lists `dir` with folders first, then by case-insensitive name.
///
/// Entries the OS fails to return are skipped; an entry whose metadata can't
/// be read is listed as a file of size 0.
pub fn list_dir(dir: &Path) -> io::Result<Vec<Entry>> {
    let mut entries: Vec<Entry> = std::fs::read_dir(dir)?
        .filter_map(Result::ok)
        .map(|e| {
            let meta = e.metadata().ok();
            let name = e.file_name().to_string_lossy().into_owned();
            Entry {
                lower: name.to_lowercase(),
                name,
                path: e.path(),
                is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                size: meta.map_or(0, |m| m.len()),
            }
        })
        .collect();
    entries.sort_by(|a, b| (!a.is_dir, &a.lower).cmp(&(!b.is_dir, &b.lower)));
    Ok(entries)
}

/// Returns the index of the first entry whose name starts with `prefix`,
/// ignoring case, or `None` if no name matches.
pub fn find_prefix(entries: &[Entry], prefix: &str) -> Option<usize> {
    let prefix = prefix.to_lowercase();
    entries.iter().position(|e| e.lower.starts_with(&prefix))
}

/// Formats a byte count for display, such as `512 B` or `1.5 KB` (1 KB = 1024 B).
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// Formats a time in the local time zone as `2026-11-17 09:12`.
pub fn format_time(time: SystemTime) -> String {
    jiff::ZonedDateTime::try_from(time)
        .map_or_else(|_| "?".into(), |t| t.strftime("%Y-%m-%d %H:%M").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spud-core-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn lists_folders_first_then_names_ignoring_case() {
        let dir = scratch_dir("sort");
        fs::write(dir.join("b.txt"), "x").unwrap();
        fs::write(dir.join("A.txt"), "").unwrap();
        fs::create_dir(dir.join("zeta")).unwrap();

        let entries = list_dir(&dir).unwrap();

        assert_eq!(names(&entries), ["zeta", "A.txt", "b.txt"]);
        assert!(entries[0].is_dir);
        assert_eq!(entries[2].size, 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listing_a_missing_folder_fails() {
        assert!(list_dir(&std::env::temp_dir().join("spud-core-does-not-exist")).is_err());
    }

    #[test]
    fn finds_first_name_with_prefix_ignoring_case() {
        let dir = scratch_dir("find");
        for name in ["Cargo.toml", "cargo.lock", "src"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let entries = list_dir(&dir).unwrap();

        assert_eq!(
            find_prefix(&entries, "CARGO.T").map(|i| entries[i].name.as_str()),
            Some("Cargo.toml")
        );
        assert_eq!(
            find_prefix(&entries, "s").map(|i| entries[i].name.as_str()),
            Some("src")
        );
        assert_eq!(find_prefix(&entries, "x"), None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_sizes_with_binary_units() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }
}
