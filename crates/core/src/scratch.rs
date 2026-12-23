//! Folders for tests to work in.

use std::{
    fs,
    ops::Deref,
    path::{Path, PathBuf},
    thread,
};

/// A folder for one test, removed when dropped. A test that passed until then
/// fails if it can't be removed, as on Windows while a file in it is open.
pub struct Scratch(PathBuf);

impl Scratch {
    /// Makes an empty folder in the system's temporary one. Tests run at the
    /// same time, so each needs a `name` of its own.
    pub fn new(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("spud-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        // A second panic would abort the whole run.
        if !thread::panicking() {
            removed.unwrap();
        }
    }
}
