//! Ink, spud's look: a dark theme of thin frames on one background, with one
//! accent colour (the theme's `blue`) and one colour that means "marked" (the
//! theme's `yellow`). A frame runs around each pane-sized surface and each
//! popup, lit in the accent where the focus is, and carries on its line what
//! names the surface: a pane's path and counts, a popup's title.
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
        command::Command,
        h_flex,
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

/// The line of the frame around a surface without the focus; the one with it
/// takes the accent.
pub(crate) const FRAME: u32 = 0x262a32;
/// How tall a legend on a frame's line is, at the default text size.
pub(crate) const LEGEND: f32 = 16.;
/// The fill of a text field: a step up from the background it is set in.
pub(crate) const FIELD: u32 = 0x101114;
/// The cursor row's fill in the focused pane: the accent, thinned out over the
/// background. `ink.json` gives UI Kit's lists the same.
pub(crate) const CURSOR: u32 = 0x1d2131;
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

/// Puts a frame around `surface`, a pane-sized one or a popup, lit in the
/// accent when `focused`, and keeps what the surface holds inside the frame's
/// line and clear of the legends on it.
///
/// The frame's top and bottom lines run half of [`LEGEND`] inside the
/// surface's box, so that the legends on them are within it. The frame is
/// the surface's first child rather than its border: GPUI paints an element's
/// border over its children, and a [`legend`] has to cover the line it sits
/// on. So this is called before the surface is given its other children.
pub(crate) fn framed<E: Styled + ParentElement>(surface: E, focused: bool, cx: &App) -> E {
    let theme = cx.theme();
    let line = if focused {
        theme.blue.opacity(0.6)
    } else {
        rgb(FRAME).into()
    };
    surface
        .px(px(1.))
        .pt(scaled(LEGEND))
        .pb(scaled(LEGEND - 1.))
        .child(
            div()
                .absolute()
                .top(scaled(LEGEND / 2.))
                .bottom(scaled(LEGEND / 2.))
                .left_0()
                .right_0()
                .rounded(scaled(7.))
                .border_1()
                .border_color(line)
                .bg(theme.background),
        )
}

/// A row for [`legend`]s along the top line of the frame its parent has
/// (see [`framed`]): what goes in it sits on the line, and the line shows
/// in the room they leave.
pub(crate) fn on_top_line() -> Div {
    on_line().top_0()
}

/// [`on_top_line`] for a frame's bottom line.
pub(crate) fn on_bottom_line() -> Div {
    on_line().bottom_0()
}

fn on_line() -> Div {
    h_flex()
        .absolute()
        .left(scaled(8.))
        .right(scaled(8.))
        .h(scaled(LEGEND))
}

/// A box for what's written on a frame's line, as a fieldset's legend is: it
/// hides the line behind it, and gives way when the row it is in runs short.
pub(crate) fn legend(cx: &App) -> Div {
    h_flex()
        .h_full()
        .min_w_0()
        .gap_3()
        .px(scaled(6.))
        .bg(cx.theme().background)
}

/// Key hints written as `key what it does · key what it does`, drawn with
/// each key in the accent; they wrap where the room is too narrow for them,
/// which a frame's line has to switch off.
pub(crate) fn hints(line: &str, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .flex_wrap()
        .gap_x(scaled(12.))
        .text_color(theme.muted_foreground)
        .children(line.split(" \u{b7} ").map(|hint| {
            let (key, does) = hint.split_once(' ').unwrap_or((hint, ""));
            h_flex()
                .flex_none()
                .gap(scaled(5.))
                .child(key_hint(key.to_string(), cx))
                .child(does.to_string())
        }))
}

/// A key as the hints show it.
pub(crate) fn key_hint(key: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_none()
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().blue)
        .child(key.into())
}

/// The layer a popup opens on, over the whole window: it dims what's under
/// it and holds `popup` in the middle, a little below the panes' top.
pub(crate) fn popup_layer(popup: impl IntoElement) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_start()
        .pt(scaled(76.))
        .px(scaled(8.))
        .bg(black().opacity(0.5))
        .child(popup)
}

/// Gives a popup's box Ink's look: a frame in the accent with `title` on its
/// top line. Called before the box is given its content, as [`framed`] is.
pub(crate) fn popup(popup: Stateful<Div>, title: &'static str, cx: &App) -> Stateful<Div> {
    framed(popup, true, cx)
        .child(on_top_line().child(legend(cx).text_color(cx.theme().blue).child(title)))
}

/// A popup's list in Ink's look: UI Kit's without its own border, as the
/// popup's frame is around it, and at most nine whole rows tall.
pub(crate) fn popup_list(list: Command, window: &mut Window, cx: &mut App) -> Command {
    // A row as UI Kit draws one, measured as it measures them: a row's height depends on how
    // the text size rounds to the screen's pixels.
    let row = div()
        .py_1p5()
        .text_sm()
        .child("x")
        .into_any_element()
        .layout_as_root(AvailableSpace::min_size(), window, cx);
    // The list's own padding is a quarter of a rem above and below.
    list.bordered(false)
        .max_h(row.height * 9. + window.rem_size() * 0.5)
}

/// A one-line text field in Ink's look: an inset a tone lighter than the
/// background, with neither a border nor a focus ring, its text the size of
/// the text around it.
pub(crate) fn field(input: &Entity<InputState>) -> Input {
    Input::new(input)
        .small()
        .bordered(false)
        .bg(rgb(FIELD))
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
