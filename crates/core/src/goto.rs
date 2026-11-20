//! Reading a path typed to go to: where it leads, and which folders the text
//! typed so far could be heading for.

use std::{
    fs,
    path::{Component, MAIN_SEPARATOR, Path, PathBuf, is_separator},
};

/// The place `typed` names, read from the folder `base`.
///
/// `~` is the home folder on every OS; a relative path starts from `base`;
/// `.` and `..` are resolved by name, as a shell's `cd` does; a bare Windows
/// drive such as `D:` is that drive's root. Surrounding spaces and one pair
/// of double quotes, as Explorer's "Copy as path" adds, are ignored. `None`
/// when nothing is left to read.
pub fn resolve(base: &Path, typed: &str) -> Option<PathBuf> {
    let typed = typed.trim();
    let typed = typed
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(typed);
    if typed.is_empty() {
        return None;
    }
    let path = match typed.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(is_separator) => {
            std::env::home_dir()?.join(rest.trim_start_matches(is_separator))
        }
        _ if cfg!(windows) && is_bare_drive(typed) => PathBuf::from(format!("{typed}\\")),
        _ => PathBuf::from(typed),
    };
    Some(normalize(&base.join(path)))
}

/// The folders the text `typed` so far could be heading for: those in the
/// folder it names up to its last separator whose names start with the part
/// after it, ignoring case, sorted by name. Hidden folders, whose names start
/// with a dot, only once that part does too. Empty where that folder can't be
/// listed.
pub fn suggestions(base: &Path, typed: &str) -> Vec<String> {
    let cut = typed.rfind(is_separator).map_or(0, |i| i + 1);
    let (head, part) = typed.split_at(cut);
    let folder = if head.is_empty() {
        Some(base.to_path_buf())
    } else {
        resolve(base, head)
    };
    let Some(Ok(listing)) = folder.map(fs::read_dir) else {
        return Vec::new();
    };
    let part = part.to_lowercase();
    let mut names: Vec<String> = listing
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|name| {
            let lower = name.to_lowercase();
            lower.starts_with(&part) && (!lower.starts_with('.') || part.starts_with('.'))
        })
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// `typed` with its last part, the one after its last separator, replaced by
/// the folder `name` and a separator after it.
pub fn fill_in(typed: &str, name: &str) -> String {
    let cut = typed.rfind(is_separator).map_or(0, |i| i + 1);
    format!("{}{name}{MAIN_SEPARATOR}", &typed[..cut])
}

/// Whether `typed` is a drive letter and its colon, such as `D:`.
fn is_bare_drive(typed: &str) -> bool {
    matches!(typed.as_bytes(), [letter, b':'] if letter.is_ascii_alphabetic())
}

/// `path` with its `.` parts dropped and each `..` taking away the part
/// before it; a `..` at the root stays at the root.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("spud-goto-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_tilde_is_the_home_folder() {
        let home = std::env::home_dir().unwrap();
        let base = std::env::temp_dir();
        assert_eq!(resolve(&base, "~"), Some(home.clone()));
        assert_eq!(resolve(&base, "~/a/b"), Some(home.join("a").join("b")));
        assert_eq!(resolve(&base, "~a"), Some(base.join("~a")));
    }

    #[test]
    fn a_relative_path_starts_from_the_folder_shown_and_dots_are_resolved_by_name() {
        let base = std::env::temp_dir().join("x").join("y");
        assert_eq!(resolve(&base, "z"), Some(base.join("z")));
        assert_eq!(resolve(&base, ".."), Some(std::env::temp_dir().join("x")));
        assert_eq!(resolve(&base, "./z/../w"), Some(base.join("w")));
    }

    #[test]
    fn an_absolute_path_stands_on_its_own_and_root_has_no_parent() {
        let base = std::env::temp_dir();
        let root = Path::new(if cfg!(windows) { r"C:\" } else { "/" });
        assert_eq!(
            resolve(&base, &root.join("a").display().to_string()),
            Some(root.join("a"))
        );
        assert_eq!(
            resolve(&base, &root.join("..").display().to_string()),
            Some(root.into())
        );
    }

    #[test]
    fn spaces_and_quotes_around_a_pasted_path_are_ignored() {
        let base = std::env::temp_dir();
        assert_eq!(resolve(&base, "  \"a b\" "), Some(base.join("a b")));
        assert_eq!(resolve(&base, "   "), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_bare_drive_is_its_root() {
        assert_eq!(
            resolve(Path::new(r"C:\x"), "d:"),
            Some(PathBuf::from(r"d:\"))
        );
    }

    #[test]
    fn suggestions_are_the_folders_starting_with_the_last_part_ignoring_case() {
        let dir = scratch_dir("suggest");
        for folder in ["Docs", "dist", "bin", ".dotted"] {
            fs::create_dir(dir.join(folder)).unwrap();
        }
        fs::write(dir.join("data.txt"), "").unwrap();
        let typed = |rest: &str| format!("{}{MAIN_SEPARATOR}{rest}", dir.display());

        assert_eq!(suggestions(&dir, &typed("d")), ["dist", "Docs"]);
        assert_eq!(suggestions(&dir, "D"), ["dist", "Docs"]);
        assert_eq!(suggestions(&dir, &typed("")), ["bin", "dist", "Docs"]);
        assert_eq!(suggestions(&dir, &typed(".")), [".dotted"]);
        assert!(suggestions(&dir, &typed("nope/x")).is_empty());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn filling_in_replaces_the_last_part_with_the_folder() {
        let sep = MAIN_SEPARATOR;
        assert_eq!(
            fill_in(&format!("a{sep}do"), "Docs"),
            format!("a{sep}Docs{sep}")
        );
        assert_eq!(fill_in("do", "Docs"), format!("Docs{sep}"));
    }
}
