//! Ink, spud's look: a borderless dark theme where surfaces differ by tone,
//! with one accent colour (the theme's `blue`) and one colour that means
//! "marked" (the theme's `yellow`).
//!
//! The colours UI Kit has a slot for live in `ink.json`, in UI Kit's theme
//! format; the ones it has no slot for are the constants here. Views take
//! every colour from one of the two.

use std::borrow::Cow;

use gpui_kit::{
    component::{Theme, ThemeRegistry},
    *,
};

/// The surface of the pane that has the focus.
pub(crate) const PANE: u32 = 0x101114;
/// The surface of the pane without the focus.
pub(crate) const PANE_INACTIVE: u32 = 0x0c0d0f;
/// The cursor row's fill in the focused pane.
pub(crate) const CURSOR: u32 = 0x1b1e25;
/// The cursor row's fill, and its tick, in the pane without the focus.
pub(crate) const CURSOR_INACTIVE: u32 = 0x131519;
pub(crate) const TICK_INACTIVE: u32 = 0x3a3f4a;
/// The cursor row's text.
pub(crate) const BRIGHT: u32 = 0xffffff;
/// File names; folders use the theme's foreground.
pub(crate) const FILE: u32 = 0xb9bdc5;
/// Folder and file names in the pane without the focus.
pub(crate) const FOLDER_INACTIVE: u32 = 0x8a9099;
pub(crate) const FILE_INACTIVE: u32 = 0x7b818b;
/// Text that should stay out of the way: a path's parents, the status line.
pub(crate) const QUIET: u32 = 0x5b616b;
/// Fainter still: column labels, the slash after a folder's name.
pub(crate) const FAINT: u32 = 0x4d525b;
/// The separators between a path's parts.
pub(crate) const SEPARATOR: u32 = 0x33373e;

/// Registers the bundled fonts and makes Ink the app's theme.
///
/// Panics if a bundled font or `ink.json` can't be loaded, as both ship
/// inside the binary.
pub(crate) fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/Geist-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/Geist-Medium.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/GeistMono-Regular.ttf").as_slice()),
        ])
        .expect("bundled fonts");
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(include_str!("ink.json"))
        .expect("ink.json");
    let ink = registry.themes()["Ink"].clone();
    Theme::global_mut(cx).apply_config(&ink);
}
