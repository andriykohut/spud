//! Measuring what spud lays out, so that a row of columns or hints fits the
//! room it's given in the fonts and at the text size the window draws, rather
//! than in the default ones only.

use gpui_kit::{Font, Hsla, Pixels, SharedString, TextRun, Window, component::window_paddings};

use crate::theme::scaled_px;

/// How wide `text` is drawn in `font` at `size`.
pub(crate) fn text_width(window: &Window, text: &str, font: Font, size: Pixels) -> Pixels {
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_string()), size, &[run], None)
        .width()
}

/// How wide the window's content is: the window less the frame and shadow
/// spud draws around it where the system draws none, as on Wayland.
pub(crate) fn content_width(window: &Window) -> Pixels {
    let frame = window_paddings(window);
    window.viewport_size().width - frame.left - frame.right
}

/// The margin the workspace leaves at the window's sides and between its
/// panes. It is a whole number of pixels at any text size, so that what a
/// pane lays out in whole pixels starts on one.
pub(crate) fn margin(window: &Window) -> Pixels {
    scaled_px(8., window).round()
}
