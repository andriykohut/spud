//! File manager logic that doesn't depend on a GUI toolkit: directory
//! listings and the queries panes run on them. Keeping it toolkit-free makes
//! it directly testable and lets it survive a toolkit change.

pub mod archive;
pub mod bulk;
pub mod compare;
pub mod drives;
pub mod find;
pub mod goto;
pub mod history;
pub mod i18n;
pub mod keys;
pub mod kind;
mod marks;
pub mod ops;
pub mod recycle;
pub mod scheme;
#[cfg(test)]
mod scratch;
pub mod settings;
pub mod sort;
pub mod state;
pub mod transfer;
pub mod undo;
pub mod update;
#[cfg(windows)]
pub mod watch;

pub use marks::Marks;
pub use sort::{Sort, SortBy};

use std::{
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// One directory entry as a pane shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub name: String,
    /// `name` lowercased, used for type-to-find.
    pub lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// Whether the OS hides it from a plain listing: see [`hidden_by`]. Inside
    /// an archive, whose items carry no hidden flag, whether its name starts
    /// with a dot.
    pub hidden: bool,
    /// Size in bytes as the OS reports it (0 for folders on Windows); inside
    /// an archive, the unpacked size the archive records (0 for folders).
    pub size: u64,
    /// Whether `size` is the real size; `false`, with 0 standing in, for the
    /// file inside a lone compressed file that doesn't record it: a `.gz` or
    /// `.bz2`, or a `.zst` that leaves it out.
    pub size_known: bool,
    /// When the item was last modified; `None` if the OS doesn't say.
    pub modified: Option<SystemTime>,
}

/// Lists `dir` in the order `sort`, leaving out hidden items unless
/// `show_hidden`. A folder inside an archive (see [`archive::boundary`]) is
/// listed from the archive, by [`archive::list`].
///
/// Entries the OS fails to return are skipped; an entry whose metadata can't
/// be read is listed as a file of size 0.
pub fn list_dir(dir: &Path, sort: Sort, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let read = match std::fs::read_dir(dir) {
        Ok(read) => read,
        Err(_) if archive::boundary(dir).is_some() => {
            return archive::list(dir, sort, show_hidden);
        }
        Err(e) => return Err(e),
    };
    let mut entries: Vec<Entry> = read
        .filter_map(Result::ok)
        .map(|e| {
            let meta = e.metadata().ok();
            let name = e.file_name().to_string_lossy().into_owned();
            Entry {
                lower: name.to_lowercase(),
                hidden: hidden_by(&name, meta.as_ref()),
                name,
                path: e.path(),
                is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                modified: meta.as_ref().and_then(|m| m.modified().ok()),
                size: meta.map_or(0, |m| m.len()),
                size_known: true,
            }
        })
        .filter(|e| show_hidden || !e.hidden)
        .collect();
    sort.apply(&mut entries);
    Ok(entries)
}

/// Whether the item at `path` is hidden, so that [`list_dir`] leaves it out
/// unless asked; `false` for a path without a name, such as a drive's root.
pub fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|name| {
        hidden_by(
            &name.to_string_lossy(),
            std::fs::symlink_metadata(path).ok().as_ref(),
        )
    })
}

/// Whether an item called `name`, with metadata `meta`, is hidden: its name
/// starts with a dot (on every OS), it has the hidden attribute (Windows) or
/// Finder's hidden flag (macOS).
pub(crate) fn hidden_by(name: &str, meta: Option<&std::fs::Metadata>) -> bool {
    #[cfg(windows)]
    let flagged = {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        meta.is_some_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0)
    };
    #[cfg(target_os = "macos")]
    let flagged = {
        use std::os::macos::fs::MetadataExt as _;
        meta.is_some_and(|m| m.st_flags() & libc::UF_HIDDEN != 0)
    };
    #[cfg(not(any(windows, target_os = "macos")))]
    let flagged = {
        let _ = meta;
        false
    };
    name.starts_with('.') || flagged
}

/// Whether `dir` is on a network mount (SMB, NFS, sshfs or another FUSE
/// mount, a 9p share such as WSL's `/mnt/c`), where the OS often sends no
/// notice of changes made from other machines. Always `false` on Windows,
/// where [`watch::Watcher`] turns shares down itself; `false` where it can't
/// be told.
pub fn on_network(dir: &Path) -> bool {
    #[cfg(target_os = "linux")]
    {
        const NETWORK: [u32; 6] = [
            0x6969,     // NFS
            0x517B,     // SMB
            0xFF534D42, // CIFS
            0xFE534D42, // SMB2
            0x65735546, // FUSE
            0x01021997, // 9P
        ];
        rustix::fs::statfs(dir).is_ok_and(|s| NETWORK.contains(&(s.f_type as u32)))
    }
    #[cfg(target_os = "macos")]
    {
        rustix::fs::statfs(dir).is_ok_and(|s| s.f_flags & libc::MNT_LOCAL as u32 == 0)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = dir;
        false
    }
}

/// Returns the index of the first entry whose name starts with `prefix`,
/// ignoring case, or `None` if no name matches.
pub fn find_prefix(entries: &[Entry], prefix: &str) -> Option<usize> {
    let prefix = prefix.to_lowercase();
    entries.iter().position(|e| e.lower.starts_with(&prefix))
}

/// Formats a byte count for display in as few characters as it takes, such
/// as `512 B`, `1.5k` or `5.0M` (1k = 1024 bytes), in the current language.
/// A count that would show four digits before the point takes the next unit
/// instead: 1000 bytes is `1.0k`, and 1023.9k is `1.0M`.
pub fn format_size(bytes: u64) -> String {
    format_size_in(i18n::language(), bytes)
}

/// [`format_size`] in `language`: `512 Б` and `1,5k` in Ukrainian.
pub fn format_size_in(language: i18n::Language, bytes: u64) -> String {
    const UNITS: [&str; 5] = ["", "k", "M", "G", "T"];
    let (mut value, mut unit) = (bytes as f64, 0);
    // 999.95 and up would print as 1000.0 with one decimal.
    while value >= 999.95 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        let mut args = i18n::FluentArgs::new();
        args.set("bytes", bytes);
        i18n::text(language, "size-bytes", Some(&args))
    } else {
        let separator = i18n::text(language, "decimal-separator", None);
        format!("{value:.1}{}", UNITS[unit]).replace('.', &separator)
    }
}

/// Formats a time in the local time zone as `2026-11-17 09:12`.
pub fn format_time(time: SystemTime) -> String {
    jiff::ZonedDateTime::try_from(time)
        .map_or_else(|_| "?".into(), |t| t.strftime("%Y-%m-%d %H:%M").to_string())
}

/// Formats an item's modified time for a file list, in the local time zone:
/// `11-17 09:12` for a time in the current year, `2024-03-08` for any other.
pub fn format_modified(time: SystemTime) -> String {
    let Ok(time) = jiff::ZonedDateTime::try_from(time) else {
        return "?".into();
    };
    let format = if time.year() == jiff::ZonedDateTime::now().year() {
        "%m-%d %H:%M"
    } else {
        "%Y-%m-%d"
    };
    time.strftime(format).to_string()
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

        let entries = list_dir(&dir, Sort::default(), false).unwrap();

        assert_eq!(names(&entries), ["zeta", "A.txt", "b.txt"]);
        assert!(entries[0].is_dir);
        assert_eq!(entries[2].size, 1);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn lists_in_the_order_asked_for() {
        let dir = scratch_dir("sort-by");
        // Sizes out of step with the names, which are written in name order, so
        // largest first is neither name nor creation order, forward or back
        // (Linux's tmpfs lists the newest first).
        for (name, size) in [("a", 2), ("b", 4), ("c", 0), ("d", 3), ("e", 1)] {
            fs::write(dir.join(name), "x".repeat(size)).unwrap();
        }

        let entries = list_dir(&dir, Sort::by(SortBy::Size), false).unwrap();

        assert_eq!(names(&entries), ["b", "d", "a", "e", "c"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hidden_items_are_left_out_unless_asked_for() {
        let dir = scratch_dir("hidden");
        fs::write(dir.join(".profile"), "").unwrap();
        fs::write(dir.join("notes.txt"), "").unwrap();
        fs::create_dir(dir.join(".git")).unwrap();

        let shown = list_dir(&dir, Sort::default(), false).unwrap();
        let all = list_dir(&dir, Sort::default(), true).unwrap();

        assert_eq!(names(&shown), ["notes.txt"]);
        assert!(is_hidden(&dir.join(".profile")));
        assert!(!is_hidden(&dir.join("notes.txt")));
        assert_eq!(names(&all), [".git", ".profile", "notes.txt"]);
        assert_eq!(
            all.iter().map(|e| e.hidden).collect::<Vec<_>>(),
            [true, true, false]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Finder's hidden flag, as `chflags hidden` sets it.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_item_flagged_hidden_on_a_mac_is_hidden() {
        let dir = scratch_dir("hidden-flag");
        fs::write(dir.join("Icon"), "").unwrap();
        fs::write(dir.join("shown"), "").unwrap();
        let flagged = std::process::Command::new("chflags")
            .arg("hidden")
            .arg(dir.join("Icon"))
            .status()
            .unwrap();
        assert!(flagged.success());

        let all = list_dir(&dir, Sort::default(), true).unwrap();

        assert_eq!(names(&all), ["Icon", "shown"]);
        assert!(is_hidden(&dir.join("Icon")));
        assert_eq!(
            all.iter().map(|e| e.hidden).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(
            names(&list_dir(&dir, Sort::default(), false).unwrap()),
            ["shown"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    /// The attribute Explorer hides items by, as `attrib +h` sets it.
    #[cfg(windows)]
    #[test]
    fn an_item_with_the_hidden_attribute_on_windows_is_hidden() {
        let dir = scratch_dir("hidden-attribute");
        fs::write(dir.join("desktop.ini"), "").unwrap();
        fs::write(dir.join("shown"), "").unwrap();
        let set = std::process::Command::new("attrib")
            .arg("+h")
            .arg(dir.join("desktop.ini"))
            .status()
            .unwrap();
        assert!(set.success());

        let all = list_dir(&dir, Sort::default(), true).unwrap();

        assert_eq!(names(&all), ["desktop.ini", "shown"]);
        assert!(is_hidden(&dir.join("desktop.ini")));
        assert_eq!(
            all.iter().map(|e| e.hidden).collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(
            names(&list_dir(&dir, Sort::default(), false).unwrap()),
            ["shown"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listing_a_missing_folder_fails() {
        assert!(
            list_dir(
                &std::env::temp_dir().join("spud-core-does-not-exist"),
                Sort::default(),
                false
            )
            .is_err()
        );
    }

    #[test]
    fn a_local_folder_is_not_on_a_network_mount() {
        assert!(!on_network(&std::env::temp_dir()));
    }

    #[test]
    fn finds_first_name_with_prefix_ignoring_case() {
        let dir = scratch_dir("find");
        for name in ["Cargo.toml", "cargo.lock", "src"] {
            fs::write(dir.join(name), "").unwrap();
        }
        let entries = list_dir(&dir, Sort::default(), false).unwrap();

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
        assert_eq!(format_size(999), "999 B");
        assert_eq!(format_size(1536), "1.5k");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0M");
        assert_eq!(format_size(3 << 40), "3.0T");
    }

    #[test]
    fn sizes_take_the_next_unit_before_a_fourth_digit() {
        assert_eq!(format_size(1000), "1.0k");
        assert_eq!(format_size(999 * 1024), "999.0k");
        assert_eq!(format_size(1_045_606), "1.0M");
        assert_eq!(format_size(1024 * 1024 - 1), "1.0M");
    }

    #[test]
    fn sizes_read_the_language_way() {
        use i18n::Language::{English, Ukrainian};
        assert_eq!(format_size_in(English, 512), "512 B");
        assert_eq!(format_size_in(English, 1536), "1.5k");
        assert_eq!(format_size_in(Ukrainian, 512), "512 Б");
        assert_eq!(format_size_in(Ukrainian, 1536), "1,5k");
    }

    #[test]
    fn a_listing_knows_when_each_item_was_modified() {
        let dir = scratch_dir("modified");
        let then = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        fs::write(dir.join("old.txt"), "").unwrap();
        let file = fs::File::options()
            .write(true)
            .open(dir.join("old.txt"))
            .unwrap();
        file.set_modified(then).unwrap();

        let entries = list_dir(&dir, Sort::default(), false).unwrap();

        assert_eq!(entries[0].modified, Some(then));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modified_times_show_the_year_only_when_it_is_not_this_one() {
        let now = SystemTime::now();
        let this_year = format_modified(now);
        let long_ago = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);

        assert_eq!(this_year, format_time(now)[5..]);
        assert_eq!(format_modified(long_ago), format_time(long_ago)[..10]);
    }
}
