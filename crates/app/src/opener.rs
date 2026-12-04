//! Opening a file in its default app, and learning whether it opened, which
//! GPUI's `open_with_system` doesn't report; opening files in another app the
//! system lists for them; and showing a file in the system's file manager.
//! Tests get a stand-in per test thread that only notes what it was asked to
//! open or show, and lists the apps a test offers, since GPUI's test platform
//! can do none of it.

#[cfg(not(test))]
use {
    gpui_kit::{App, Task},
    spud_platform::open_with::App as Program,
    std::path::{Path, PathBuf},
};

/// Opens `path` in its default app off the UI thread. The task gives false
/// when that failed, as it does for a file no app is set to open.
#[cfg(all(not(test), not(windows)))]
pub fn open(path: &Path, cx: &App) -> Task<bool> {
    let mut command = if cfg!(target_os = "macos") {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.arg("--");
        open
    } else {
        std::process::Command::new("xdg-open")
    };
    command.arg(path);
    cx.background_executor()
        .spawn(async move { command.status().is_ok_and(|status| status.success()) })
}

/// Opens `path` in its default app off the UI thread. The task gives false
/// when that failed, as it does for a file no app is set to open.
#[cfg(all(not(test), windows))]
pub fn open(path: &Path, cx: &App) -> Task<bool> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWDEFAULT},
        w,
    };

    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    cx.background_executor().spawn(async move {
        // SAFETY: `wide` is a NUL-terminated path that outlives the call.
        let done = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                w!("open"),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWDEFAULT,
            )
        };
        // Values up to 32 are error codes.
        done as isize > 32
    })
}

/// The apps that can open every one of `paths`, the default first, looked up
/// off the UI thread; see [`spud_platform::open_with::apps`].
#[cfg(not(test))]
pub fn apps(paths: Vec<PathBuf>, cx: &App) -> Task<Vec<Program>> {
    cx.background_executor()
        .spawn(async move { spud_platform::open_with::apps(&paths) })
}

/// Opens `paths` in the app `id` off the UI thread. The task gives the
/// system's reason when the app couldn't be started.
#[cfg(not(test))]
pub fn open_with(paths: Vec<PathBuf>, id: String, cx: &App) -> Task<Result<(), String>> {
    cx.background_executor()
        .spawn(async move { spud_platform::open_with::open(&paths, &id) })
}

/// Shows `path` selected in the system's file manager: Finder, Explorer, or
/// whichever the desktop has on Linux.
#[cfg(not(test))]
pub fn reveal(path: &Path, cx: &App) {
    cx.reveal_path(path);
}

#[cfg(test)]
pub use stand_in::*;

#[cfg(test)]
mod stand_in {
    use gpui_kit::{App, Task};
    use spud_platform::open_with::App as Program;
    use std::{
        cell::RefCell,
        path::{Path, PathBuf},
    };

    thread_local! {
        static OPENED: RefCell<Vec<PathBuf>> = RefCell::default();
        static REFUSED: RefCell<Vec<PathBuf>> = RefCell::default();
        static REVEALED: RefCell<Vec<PathBuf>> = RefCell::default();
        static OFFERED: RefCell<Vec<Program>> = RefCell::default();
        static OPENED_WITH: RefCell<Vec<(Vec<PathBuf>, String)>> = RefCell::default();
    }

    /// Notes that `path` was asked to be opened; the task gives false when
    /// [`refuse`] was called with it.
    pub fn open(path: &Path, _: &App) -> Task<bool> {
        OPENED.with_borrow_mut(|opened| opened.push(path.to_path_buf()));
        Task::ready(!REFUSED.with_borrow(|refused| refused.iter().any(|p| p == path)))
    }

    /// Makes [`open`] on this thread fail for `path`, as it does for a file
    /// no app is set to open.
    pub fn refuse(path: &Path) {
        REFUSED.with_borrow_mut(|refused| refused.push(path.to_path_buf()));
    }

    /// What this thread was asked to open, in order.
    pub fn opened() -> Vec<PathBuf> {
        OPENED.with_borrow(Clone::clone)
    }

    /// Notes that `path` was asked to be shown in the file manager.
    pub fn reveal(path: &Path, _: &App) {
        REVEALED.with_borrow_mut(|revealed| revealed.push(path.to_path_buf()));
    }

    /// What this thread was asked to show in the file manager, in order.
    pub fn revealed() -> Vec<PathBuf> {
        REVEALED.with_borrow(Clone::clone)
    }

    /// Makes [`apps`] on this thread list `apps`, whatever the paths.
    pub fn offer(apps: Vec<Program>) {
        OFFERED.set(apps);
    }

    /// The apps [`offer`] gave.
    pub fn apps(_: Vec<PathBuf>, _: &App) -> Task<Vec<Program>> {
        Task::ready(OFFERED.with_borrow(Clone::clone))
    }

    /// Notes that `paths` were asked to be opened in the app `id`.
    pub fn open_with(paths: Vec<PathBuf>, id: String, _: &App) -> Task<Result<(), String>> {
        OPENED_WITH.with_borrow_mut(|opened| opened.push((paths, id)));
        Task::ready(Ok(()))
    }

    /// What this thread was asked to open in another app, and the app's id, in order.
    pub fn opened_with() -> Vec<(Vec<PathBuf>, String)> {
        OPENED_WITH.with_borrow(Clone::clone)
    }
}
