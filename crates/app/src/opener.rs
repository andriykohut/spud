//! Opening a file in its default app. Tests get a stand-in per test thread
//! that only notes what it was asked to open, since GPUI's test platform
//! can't open anything.

#[cfg(not(test))]
pub fn open(path: &std::path::Path, cx: &gpui_kit::App) {
    cx.open_with_system(path);
}

#[cfg(test)]
pub use stand_in::*;

#[cfg(test)]
mod stand_in {
    use std::{
        cell::RefCell,
        path::{Path, PathBuf},
    };

    thread_local! {
        static OPENED: RefCell<Vec<PathBuf>> = RefCell::default();
    }

    pub fn open(path: &Path, _: &gpui_kit::App) {
        OPENED.with_borrow_mut(|opened| opened.push(path.to_path_buf()));
    }

    /// What this thread was asked to open, in order.
    pub fn opened() -> Vec<PathBuf> {
        OPENED.with_borrow(Clone::clone)
    }
}
