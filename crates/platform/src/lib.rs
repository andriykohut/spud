//! Native OS integration that the GUI toolkit doesn't provide. It takes raw
//! window handles instead of toolkit types so it survives a toolkit change.

use std::{error::Error, path::PathBuf};

use raw_window_handle::RawWindowHandle;

/// How a drag out of the app ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragOutcome {
    Dropped,
    Cancelled,
}

/// Drags `paths` out of `window` so they can be dropped on another app, such
/// as Explorer, which copies them.
///
/// Blocks until the user drops or cancels, because Windows runs a modal
/// message loop for the drag. Call it on the UI thread but outside the
/// toolkit's input-event dispatch, or that loop re-enters the dispatcher.
///
/// Returns an error on platforms other than Windows.
pub fn drag_files_out(
    window: RawWindowHandle,
    paths: Vec<PathBuf>,
) -> Result<DragOutcome, Box<dyn Error>> {
    #[cfg(windows)]
    {
        windows_drag::drag_files_out(window, paths)
    }
    // shortcut: Windows only. macOS and Wayland need GPUI's own drag-out (or `drag` driven from a
    // live mouse event) and X11 needs an XDND source; add them when building on those OSes.
    #[cfg(not(windows))]
    {
        let _ = (window, paths);
        Err("dragging files out is only implemented on Windows".into())
    }
}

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
