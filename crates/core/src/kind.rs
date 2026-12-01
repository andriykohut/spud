//! What an item's name says about it: the kind of thing it is, which the file
//! list draws an icon for and can colour its name by, and where its
//! extension starts.

/// The kinds of items told apart by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Folder,
    /// Source code, markup and configuration.
    Code,
    /// Text and office documents.
    Document,
    Picture,
    Video,
    Audio,
    /// Archives and disk images.
    Archive,
    /// A file of no kind above, or with no extension to tell by.
    Other,
}

impl Kind {
    /// The kind of the item called `name`: a folder whatever it's called,
    /// a file by its extension in any case.
    pub fn of(name: &str, is_dir: bool) -> Kind {
        if is_dir {
            return Kind::Folder;
        }
        let extension = match name.rsplit_once('.') {
            Some((stem, extension)) if !stem.is_empty() => extension.to_lowercase(),
            _ => return Kind::Other,
        };
        match extension.as_str() {
            "rs" | "toml" | "lock" | "json" | "yaml" | "yml" | "xml" | "ini" | "conf" | "cfg"
            | "js" | "mjs" | "ts" | "tsx" | "jsx" | "py" | "go" | "c" | "h" | "cpp" | "hpp"
            | "cs" | "java" | "kt" | "swift" | "rb" | "php" | "lua" | "sh" | "zsh" | "fish"
            | "ps1" | "bat" | "cmd" | "html" | "css" | "scss" | "sql" | "nix" | "svelte"
            | "vue" => Kind::Code,
            "txt" | "md" | "rtf" | "pdf" | "epub" | "doc" | "docx" | "odt" | "pages" | "xls"
            | "xlsx" | "ods" | "numbers" | "csv" | "ppt" | "pptx" | "odp" | "key" => Kind::Document,
            "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "heic" | "bmp" | "tif" | "tiff"
            | "ico" | "svg" | "psd" | "raw" => Kind::Picture,
            "mkv" | "mp4" | "m4v" | "mov" | "avi" | "webm" | "wmv" => Kind::Video,
            "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "wma" => Kind::Audio,
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "iso" | "dmg"
            | "pkg" | "deb" | "rpm" => Kind::Archive,
            _ => Kind::Other,
        }
    }
}

/// Where the extension of the file called `name` starts, its dot included;
/// `.tar.gz` and the like count as one extension.
///
/// `None` when the name has no dot past its first character, ends in a dot,
/// or ends in more than eight characters or anything but letters and digits
/// after its last dot, as `notes v1.2 final` does.
pub fn extension_start(name: &str) -> Option<usize> {
    let dot = name.rfind('.')?;
    let extension = &name[dot + 1..];
    let plain = extension.chars().all(char::is_alphanumeric);
    if dot == 0 || extension.is_empty() || extension.chars().count() > 8 || !plain {
        return None;
    }
    Some(match name[..dot].strip_suffix(".tar") {
        Some(stem) if !stem.is_empty() => stem.len(),
        _ => dot,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_of_the_kind_its_extension_says_in_any_case() {
        for (name, kind) in [
            ("main.rs", Kind::Code),
            ("Cargo.TOML", Kind::Code),
            ("Звіт.docx", Kind::Document),
            ("notes.md", Kind::Document),
            ("ґанок.PNG", Kind::Picture),
            ("Їжак.mkv", Kind::Video),
            ("пісня.flac", Kind::Audio),
            ("backup.tar.gz", Kind::Archive),
            ("disk.iso", Kind::Archive),
        ] {
            assert_eq!(Kind::of(name, false), kind, "{name}");
        }
    }

    #[test]
    fn a_file_with_no_known_extension_is_of_no_kind() {
        for name in ["LICENSE", "data.xyz", ".gitignore", "rs", "ends."] {
            assert_eq!(Kind::of(name, false), Kind::Other, "{name}");
        }
    }

    #[test]
    fn a_folder_is_a_folder_whatever_its_name_ends_in() {
        assert_eq!(Kind::of("photos.zip", true), Kind::Folder);
        assert_eq!(Kind::of("src", true), Kind::Folder);
    }

    #[test]
    fn an_extension_starts_at_its_dot() {
        assert_eq!(extension_start("main.rs"), Some(4));
        // Counted in bytes: each of these letters takes two.
        assert_eq!(extension_start("Звіт.docx"), Some(8));
        assert_eq!(extension_start("v1.2.zip"), Some(4));
    }

    #[test]
    fn a_tar_extension_takes_the_packer_s_with_it() {
        assert_eq!(extension_start("backup.tar.gz"), Some(6));
        // A file called just `.tar.gz` keeps `.tar` as its name.
        assert_eq!(extension_start(".tar.gz"), Some(4));
    }

    #[test]
    fn a_name_can_have_no_extension() {
        for name in [
            "LICENSE",
            ".gitignore",
            "ends.",
            "notes v1.2 final",
            "a.verylongtail",
            "",
        ] {
            assert_eq!(extension_start(name), None, "{name:?}");
        }
    }
}
