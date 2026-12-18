//! The system clipboard's files and text. Tests get a stand-in per test
//! thread instead, so running them never touches the user's clipboard.

#[cfg(not(test))]
pub use spud_platform::clipboard::{clear, files, put_files, put_text};

/// Empties the clipboard in a way [`holds_nothing`] sees on every OS. On
/// Linux spud keeps the clipboard, offering other apps an empty text.
#[cfg(not(test))]
pub fn empty(cx: &mut gpui_kit::App) {
    // Through GPUI rather than `clear`: on Linux `clear` goes through X11, and under GNOME on
    // Wayland that leaves a Wayland app's text in place. GPUI takes the selection itself.
    cx.write_to_clipboard(gpui_kit::ClipboardItem {
        entries: Vec::new(),
    });
}

/// Whether the clipboard holds nothing GPUI can read, as after [`empty`]:
/// text, images and, on Windows and macOS, files count; other formats don't.
#[cfg(not(test))]
pub fn holds_nothing(cx: &gpui_kit::App) -> bool {
    cx.read_from_clipboard()
        .is_none_or(|item| item.entries().is_empty())
}

#[cfg(test)]
pub use stand_in::*;

#[cfg(test)]
mod stand_in {
    use std::{cell::RefCell, path::PathBuf};

    /// What the stand-in clipboard holds.
    #[derive(Debug, Clone, Default, PartialEq)]
    pub enum Held {
        #[default]
        Nothing,
        /// Files, and whether whoever put them there cut them.
        Files(Vec<PathBuf>, bool),
        Text(String),
    }

    thread_local! {
        pub static HELD: RefCell<Held> = RefCell::default();
    }

    /// Like the real one, it keeps the cut mark only where the system has
    /// one, Windows, and elsewhere lists the paths with links resolved.
    pub fn put_files(paths: &[PathBuf], cut: bool) -> Result<(), String> {
        let listed = if cfg!(windows) {
            paths.to_vec()
        } else {
            paths.iter().filter_map(|p| p.canonicalize().ok()).collect()
        };
        HELD.set(Held::Files(listed, cut && cfg!(windows)));
        Ok(())
    }

    pub fn files() -> Option<(Vec<PathBuf>, bool)> {
        match HELD.with_borrow(Held::clone) {
            Held::Files(paths, cut) => Some((paths, cut)),
            _ => None,
        }
    }

    pub fn put_text(text: &str) -> Result<(), String> {
        HELD.set(Held::Text(text.into()));
        Ok(())
    }

    pub fn clear() {
        HELD.set(Held::Nothing);
    }

    pub fn empty(_: &mut gpui_kit::App) {
        clear();
    }

    pub fn holds_nothing(_: &gpui_kit::App) -> bool {
        HELD.with_borrow(|held| *held == Held::Nothing)
    }
}
