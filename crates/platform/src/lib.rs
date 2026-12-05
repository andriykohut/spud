//! Native OS integration that the GUI toolkit doesn't provide. It takes raw
//! window handles instead of toolkit types so it survives a toolkit change.

#[cfg(windows)]
use std::{error::Error, path::PathBuf};

#[cfg(windows)]
use raw_window_handle::RawWindowHandle;

/// How a drag out of the app ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutcome {
    Dropped,
    Cancelled,
}

/// Drags `paths` out of `window` so they can be dropped on another app, such
/// as Explorer, which copies them. macOS and Wayland drag through GPUI, and
/// X11 through [`xdnd`].
///
/// Blocks until the user drops or cancels, because Windows runs a modal
/// message loop for the drag. Call it on the UI thread but outside the
/// toolkit's input-event dispatch, or that loop re-enters the dispatcher.
#[cfg(windows)]
pub fn drag_files_out(
    window: RawWindowHandle,
    paths: Vec<PathBuf>,
) -> Result<DragOutcome, Box<dyn Error>> {
    windows_drag::drag_files_out(window, paths)
}

/// Shows `png` as the app's Dock icon while it runs, in place of the generic
/// one a binary outside an app bundle gets.
///
/// Errors, leaving the icon as it was, when macOS can't read `png` as a
/// picture, or when called off the main thread.
#[cfg(target_os = "macos")]
pub fn set_dock_icon(png: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    dock::set_dock_icon(png)
}

/// Shows macOS's own About window, with the name, version and icon of the
/// app bundle spud runs from. Does nothing off the main thread.
#[cfg(target_os = "macos")]
pub fn show_about_panel() {
    about::show_about_panel()
}

/// Makes `code`, such as `uk`, the language macOS shows the app's own parts in from its next
/// start: the About panel, the menus' system items, the permission prompts. `None` gives them
/// back to the system's language. Does nothing on other systems, which take no language from
/// an app.
pub fn set_app_language(code: Option<&str>) {
    #[cfg(target_os = "macos")]
    language::set_app_language(code);
    #[cfg(not(target_os = "macos"))]
    let _ = code;
}

/// Makes the main menu's item titled `title` the menu macOS lists the app's windows in. GPUI
/// does this only for a menu titled "Window", so a menu bar in another language needs it after
/// each install. Does nothing on other systems, or off the main thread.
pub fn set_windows_menu(title: &str) {
    #[cfg(target_os = "macos")]
    language::set_windows_menu(title);
    #[cfg(not(target_os = "macos"))]
    let _ = title;
}

pub mod clipboard;
pub mod open_with;

#[cfg(target_os = "linux")]
pub mod xdnd;

#[cfg(target_os = "macos")]
mod about;

#[cfg(target_os = "macos")]
mod dock;

#[cfg(target_os = "macos")]
mod language;

#[cfg(windows)]
mod windows_drag {
    use super::*;
    use raw_window_handle::{HandleError, HasWindowHandle, WindowHandle};
    use std::sync::{Arc, Mutex};

    struct Handle(RawWindowHandle);

    impl HasWindowHandle for Handle {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            // SAFETY: the caller's window is open for the whole (blocking) drag.
            Ok(unsafe { WindowHandle::borrow_raw(self.0) })
        }
    }

    pub fn drag_files_out(
        window: RawWindowHandle,
        paths: Vec<PathBuf>,
    ) -> Result<DragOutcome, Box<dyn Error>> {
        let outcome = Arc::new(Mutex::new(DragOutcome::Cancelled));
        let sink = outcome.clone();
        drag::start_drag(
            &Handle(window),
            drag::DragItem::Files(paths),
            drag::Image::Raw(Vec::new()),
            move |result, _| {
                *sink.lock().unwrap() = match result {
                    drag::DragResult::Dropped => DragOutcome::Dropped,
                    drag::DragResult::Cancel => DragOutcome::Cancelled,
                }
            },
            drag::Options::default(),
        )?;
        // On Windows `start_drag` calls the callback before returning.
        Ok(*outcome.lock().unwrap())
    }
}
