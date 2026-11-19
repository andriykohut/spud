//! The system clipboard's files and text. Tests get a stand-in per test
//! thread instead, so running them never touches the user's clipboard.

#[cfg(not(test))]
pub use spud_platform::clipboard::{clear, files, put_files, put_text};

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
}
