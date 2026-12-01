//! Ink, spud's look: a borderless dark theme where surfaces differ by tone,
//! with one accent colour (the theme's `blue`) and one colour that means
//! "marked" (the theme's `yellow`).
//!
//! The colours UI Kit has a slot for live in `ink.json`, in UI Kit's theme
//! format; the ones it has no slot for are the constants here. Views take
//! every colour from one of the two.
//!
//! Sizes follow the Text size setting: it sets the theme's font size, which
//! UI Kit makes GPUI's rem, so UI Kit's parts scale with it, and spud's own
//! sizes are given through [`scaled`] to do the same.

use std::borrow::Cow;

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, Theme, ThemeRegistry,
        input::{Input, InputState},
    },
    *,
};
use spud_core::settings::TEXT_SIZE;

use crate::settings::Store;

actions!(ink, [BiggerText, SmallerText, DefaultTextSize]);

/// The text size spud's own sizes are given at: Ink's, and the setting's default.
pub(crate) const BASE: f32 = 12.;

/// A size of `pixels` at the default text size, growing and shrinking with
/// the text size.
pub(crate) fn scaled(pixels: f32) -> Rems {
    rems(pixels / BASE)
}

/// [`scaled`] in pixels at the window's text size, for what takes pixels.
pub(crate) fn scaled_px(pixels: f32, window: &Window) -> Pixels {
    window.rem_size() * (pixels / BASE)
}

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
/// The colours of the kinds of files that have one: an icon is tinted with its
/// kind's, and so is a name when names are coloured by kind. Folders take the
/// accent; documents and files of no known kind stay in the text's tones.
pub(crate) const CODE: u32 = 0x9ec9a3;
pub(crate) const PICTURE: u32 = 0xc3a6f2;
pub(crate) const MEDIA: u32 = 0x7fcbd4;
pub(crate) const ARCHIVE: u32 = 0xe59aa8;

/// A one-line text field in Ink's look: an inset in the window background's
/// tone, with neither a border nor a focus ring, its text the size of the
/// text around it.
pub(crate) fn field(input: &Entity<InputState>, cx: &App) -> Input {
    Input::new(input)
        .small()
        .bordered(false)
        .bg(cx.theme().background)
        .text_size(rems(1.))
}

/// Registers the bundled fonts and makes Ink the app's theme.
///
/// Panics if a bundled font or `ink.json` can't be loaded, as both ship
/// inside the binary.
pub(crate) fn init(cx: &mut App) {
    cx.text_system()
        .add_fonts(vec![
            Cow::Borrowed(include_bytes!("../fonts/JetBrainsMonoNL-Regular.ttf").as_slice()),
            Cow::Borrowed(include_bytes!("../fonts/JetBrainsMonoNL-Medium.ttf").as_slice()),
            // What a Markdown preview draws strong text and headings in.
            Cow::Borrowed(include_bytes!("../fonts/JetBrainsMonoNL-Bold.ttf").as_slice()),
        ])
        .expect("bundled fonts");
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(include_str!("ink.json"))
        .expect("ink.json");
    let ink = registry.themes()["Ink"].clone();
    // `update` also hands the colours to the parts of UI Kit that keep their own copy, such
    // as a Markdown preview's code blocks and tables.
    Theme::update(cx, |theme| theme.apply_config(&ink));
}

/// Sizes the text, and with it everything spud and UI Kit draw, as the Text
/// size setting says, now and whenever it changes; binds the keys that step
/// it, which work everywhere.
pub(crate) fn follow_text_size(cx: &mut App) {
    size_text(cx);
    cx.observe_global::<Store>(size_text).detach();
    cx.bind_keys([
        KeyBinding::new(secondary!("+"), BiggerText, None),
        // Bound last, so that the palette shows it: the key that has + on it.
        KeyBinding::new(secondary!("="), BiggerText, None),
        KeyBinding::new(secondary!("-"), SmallerText, None),
        KeyBinding::new(secondary!("0"), DefaultTextSize, None),
    ]);
    cx.on_action(|_: &BiggerText, cx| step_text(false, cx));
    cx.on_action(|_: &SmallerText, cx| step_text(true, cx));
    cx.on_action(|_: &DefaultTextSize, cx| {
        Store::set(&TEXT_SIZE, TEXT_SIZE.default_value(), cx);
    });
}

fn step_text(smaller: bool, cx: &mut App) {
    let size = Store::get(cx).get(&TEXT_SIZE);
    Store::set(&TEXT_SIZE, TEXT_SIZE.next(size, smaller), cx);
}

fn size_text(cx: &mut App) {
    let size = px(Store::get(cx).number(&TEXT_SIZE) as f32);
    let theme = cx.theme();
    if theme.font_size == size {
        return;
    }
    // The monospaced font keeps its size relative to the text, as Ink sets them.
    let mono = size * (theme.mono_font_size / theme.font_size);
    // As in `init`: UI Kit's own copy sizes the code in a Markdown preview.
    Theme::update(cx, |theme| {
        theme.font_size = size;
        theme.mono_font_size = mono;
    });
}
