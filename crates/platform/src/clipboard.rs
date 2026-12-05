//! Files and text on the system clipboard, shared with Explorer, Finder and
//! Linux file managers. GPUI can't put files there.

use std::path::PathBuf;

/// Puts `paths` on the clipboard as files, replacing what it held. `cut`
/// marks them as to be moved where the system has a way to say so:
/// Windows' "Preferred DropEffect", which Explorer reads. Elsewhere the
/// clipboard can't tell a cut from a copy.
pub fn put_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
    os::put_files(paths, cut)
}

/// The files on the clipboard, and whether they were cut, as far as the
/// system says (Windows only); `None` when it holds no files or can't be read.
pub fn files() -> Option<(Vec<PathBuf>, bool)> {
    os::files().filter(|(paths, _)| !paths.is_empty())
}

/// Puts `text` on the clipboard, replacing what it held.
pub fn put_text(text: &str) -> Result<(), String> {
    os::put_text(text)
}

/// Empties the clipboard.
pub fn clear() {
    os::clear()
}

#[cfg(windows)]
mod os {
    use super::*;
    use clipboard_win::{Clipboard, raw};

    /// Explorer's mark for files that were cut, `DROPEFFECT_MOVE`.
    const MOVE: u32 = 2;

    fn open() -> Result<Clipboard, String> {
        // Another app may hold it for a moment.
        Clipboard::new_attempts(10).map_err(|e| e.to_string())
    }

    fn drop_effect() -> Option<u32> {
        raw::register_format("Preferred DropEffect").map(|f| f.get())
    }

    pub fn put_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
        let names = paths
            .iter()
            .map(|p| {
                p.to_str().ok_or_else(|| {
                    let path = p.display().to_string();
                    spud_core::t!("clipboard-not-unicode", path = path)
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let _open = open()?;
        raw::empty().map_err(|e| e.to_string())?;
        raw::set_file_list(&names).map_err(|e| e.to_string())?;
        if cut {
            let format = drop_effect().ok_or_else(|| spud_core::t!("clipboard-cant-cut"))?;
            raw::set_without_clear(format, &MOVE.to_le_bytes()).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn files() -> Option<(Vec<PathBuf>, bool)> {
        let _open = open().ok()?;
        let mut paths = Vec::new();
        raw::get_file_list_path(&mut paths).ok()?;
        let mut effect = Vec::new();
        let cut = drop_effect().is_some_and(|f| raw::get_vec(f, &mut effect).is_ok())
            && effect
                .first_chunk()
                .is_some_and(|b| u32::from_le_bytes(*b) & MOVE != 0);
        Some((paths, cut))
    }

    pub fn put_text(text: &str) -> Result<(), String> {
        let _open = open()?;
        raw::set_string(text).map_err(|e| e.to_string())
    }

    pub fn clear() {
        if let Ok(_open) = open() {
            let _ = raw::empty();
        }
    }
}

#[cfg(not(windows))]
mod os {
    use super::*;
    use std::sync::Mutex;

    // shortcut: arboard lists files with links resolved, so another app pastes a copied link
    // as what it points to; write text/uri-list ourselves if that matters.
    // shortcut: without arboard's wayland-data-control feature Linux goes through X11 (XWayland),
    // so a Wayland session without XWayland has no file clipboard; turn it on if one turns up.
    /// Kept for the life of the app: on X11 the clipboard's content is
    /// served by whoever put it there, here arboard's thread.
    static CLIPBOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

    fn with<T>(
        f: impl FnOnce(&mut arboard::Clipboard) -> Result<T, arboard::Error>,
    ) -> Result<T, String> {
        let mut held = CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        if held.is_none() {
            *held = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        f(held.as_mut().expect("just made")).map_err(|e| e.to_string())
    }

    pub fn put_files(paths: &[PathBuf], _cut: bool) -> Result<(), String> {
        with(|c| c.set().file_list(paths))
    }

    pub fn files() -> Option<(Vec<PathBuf>, bool)> {
        with(|c| c.get().file_list())
            .ok()
            .map(|paths| (paths, false))
    }

    pub fn put_text(text: &str) -> Result<(), String> {
        with(|c| c.set_text(text))
    }

    pub fn clear() {
        let _ = with(|c| c.clear());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run it with `cargo test -p spud-platform -- --ignored`, knowing the clipboard is lost.
    #[test]
    #[ignore = "replaces what the system clipboard holds"]
    fn files_put_there_come_back_marked_cut_where_the_system_can_say() {
        let dir = std::env::temp_dir().join(format!("spud-clipboard-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // macOS and Linux list the files with links resolved, such as macOS's /var.
        let dir = if cfg!(windows) {
            dir
        } else {
            dir.canonicalize().unwrap()
        };
        let paths = vec![dir.join("a.txt"), dir.join("b c.txt")];
        for path in &paths {
            std::fs::write(path, "").unwrap();
        }
        put_files(&paths, true).unwrap();
        assert_eq!(files(), Some((paths.clone(), cfg!(windows))));
        put_files(&paths, false).unwrap();
        assert_eq!(files(), Some((paths, false)));
        put_text("text").unwrap();
        assert_eq!(files(), None);
        clear();
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
