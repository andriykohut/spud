//! spud's look: thin frames on one background, with one accent colour (the
//! theme's `blue`) and one colour that means "marked" (the theme's `yellow`).
//! A frame runs around each pane-sized surface and each popup, lit in the
//! accent where the focus is, and carries on its line what names the surface:
//! a pane's path and counts, a popup's title.
//!
//! The colours are the [`Tones`] of the scheme the Colour scheme setting
//! names. `theme.json`, in UI Kit's theme format, says which of them UI Kit's
//! parts are drawn in; views take the rest from [`tones`].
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
use spud_core::{
    scheme::{self, Tones},
    settings::{FONT, MONO_FONT, SCHEME, Setting, TEXT_SIZE},
};

use crate::settings::Store;

actions!(ink, [BiggerText, SmallerText, DefaultTextSize]);

/// The text size spud's own sizes are given at, and the setting's default.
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

/// How tall a legend on a frame's line is, at the default text size.
pub(crate) const LEGEND: f32 = 16.;

/// The tones of the scheme spud is drawn in.
struct Shown(Tones);

impl Global for Shown {}

/// The colours of the scheme spud is drawn in.
pub(crate) fn tones(cx: &App) -> Tones {
    cx.global::<Shown>().0
}

/// A font setting, and the font spud is drawn in instead of the one it has.
#[derive(Default)]
struct Tried(Option<(&'static Setting, SharedString)>);

impl Global for Tried {}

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
        rgb(tones(cx).frame).into()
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
        .font_family(theme.mono_font_family.clone())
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
        .font_family(cx.theme().mono_font_family.clone())
        .font_weight(FontWeight::MEDIUM)
        .text_color(cx.theme().blue)
        .child(key.into())
}

/// The layer a popup opens on, over the whole window: it dims what's under
/// it and holds `popup` in the middle, a little below the panes' top.
pub(crate) fn popup_layer(popup: impl IntoElement, cx: &App) -> Div {
    div()
        .absolute()
        .inset_0()
        .flex()
        .justify_center()
        .items_start()
        .pt(scaled(76.))
        .px(scaled(8.))
        .bg(dim(cx))
        .child(popup)
}

/// What a [`popup_layer`] draws over the window.
fn dim(cx: &App) -> Hsla {
    black().opacity(if tones(cx).light { 0.28 } else { 0.5 })
}

/// Gives a popup's box spud's look: a frame in the accent with `title` on its
/// top line. Called before the box is given its content, as [`framed`] is.
pub(crate) fn popup(
    popup: Stateful<Div>,
    title: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    popup_over(popup, title, cx.theme().background.blend(dim(cx)), cx)
}

/// [`popup`] with `behind` as the colour behind it, where that isn't the
/// dimmed window.
pub(crate) fn popup_over(
    popup: Stateful<Div>,
    title: impl Into<SharedString>,
    behind: Hsla,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    // The legend's upper half stands out of the frame.
    let half = || div().absolute().left_0().right_0().h(scaled(LEGEND / 2.));
    let legend = legend(cx)
        .relative()
        .bg(transparent_black())
        .text_color(theme.blue)
        .child(half().top_0().bg(behind))
        .child(half().bottom_0().bg(theme.background))
        .child(div().relative().min_w_0().truncate().child(title.into()));
    framed(popup, true, cx).child(on_top_line().child(legend))
}

/// A popup's list in spud's look: UI Kit's without its own border, as the
/// popup's frame is around it, and at most nine whole rows tall.
pub(crate) fn popup_list(list: Command, window: &mut Window, cx: &mut App) -> Command {
    popup_list_of(9., list, window, cx)
}

/// [`popup_list`] at most `rows` whole rows tall.
pub(crate) fn popup_list_of(
    rows: f32,
    list: Command,
    window: &mut Window,
    cx: &mut App,
) -> Command {
    // The list's own padding is a quarter of a rem above and below.
    let padding = window.rem_size() * 0.5;
    list.bordered(false)
        .max_h(popup_row(window, cx) * rows + padding)
}

/// How tall a [`popup_list`]'s row is: one as UI Kit draws it, measured as it
/// measures them, since it depends on how the text size rounds to the
/// screen's pixels.
pub(crate) fn popup_row(window: &mut Window, cx: &mut App) -> Pixels {
    div()
        .py_1p5()
        .text_sm()
        .child("x")
        .into_any_element()
        .layout_as_root(AvailableSpace::min_size(), window, cx)
        .height
}

/// A one-line text field in spud's look: an inset a tone lighter than the
/// background, with neither a border nor a focus ring, its text the size of
/// the text around it. Pasted lines are joined with spaces, without the line
/// breaks that end them.
pub(crate) fn field(input: &Entity<InputState>, cx: &App) -> Input {
    let state = input.clone();
    Input::new(input)
        .small()
        .bordered(false)
        .bg(rgb(tones(cx).field))
        .text_size(rems(1.))
        // The input would make a space of the last line break too, which text copied from a
        // terminal often has, and a name or a password would end in it.
        .on_paste(move |item, window, cx| {
            let text = item.text().unwrap_or_default();
            let kept = text.trim_end_matches(['\r', '\n']);
            if kept.len() == text.len() {
                return false;
            }
            let line = kept.lines().collect::<Vec<_>>().join(" ");
            state.update(cx, |input, cx| input.replace(line, window, cx));
            true
        })
}

/// Registers the bundled fonts and draws the app in the default scheme.
///
/// Panics if a bundled font or `theme.json` can't be loaded, as both ship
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
    cx.set_global(Tried::default());
    draw_in(scheme::DEFAULT, cx);
}

/// Draws spud in the scheme and the fonts, and at the text size, that the
/// settings say, now and whenever they change; binds the keys that step the
/// text size, which work everywhere.
pub(crate) fn follow_settings(cx: &mut App) {
    follow(cx);
    cx.observe_global::<Store>(follow).detach();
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

fn follow(cx: &mut App) {
    let scheme = Store::get(cx).choice(&SCHEME);
    if tones(cx) != Tones::of(scheme) {
        draw_in(scheme, cx);
    }
    // Last: a scheme's theme comes with the default fonts and text size.
    set_text(cx);
}

/// Draws spud in `font` in place of the one its setting has, until told
/// otherwise; with `None`, in the settings' own.
pub(crate) fn try_font(font: Option<(&'static Setting, SharedString)>, cx: &mut App) {
    cx.set_global(Tried(font));
    set_text(cx);
}

/// The font to draw in for `setting`.
fn font_of(setting: &Setting, cx: &App) -> SharedString {
    match &cx.global::<Tried>().0 {
        Some((tried, font)) if tried.key == setting.key => font.clone(),
        _ => Store::get(cx).font(setting).into(),
    }
}

/// Draws spud in the scheme called `name`.
fn draw_in(name: &'static str, cx: &mut App) {
    let tones = Tones::of(name);
    let mode = if tones.light { "light" } else { "dark" };
    let theme = include_str!("theme.json")
        .replace("{name}", name)
        .replace("{mode}", mode);
    let theme = (tones.named().iter()).fold(theme, |theme, (tone, colour)| {
        theme.replace(&format!("{{{tone}}}"), &format!("#{colour:06x}"))
    });
    // Not the app's registry: UI Kit applies the theme over again when that changes, which would
    // put back its text size and fonts.
    let mut registry = ThemeRegistry::default();
    registry.load_themes_from_str(&theme).expect("theme.json");
    let theme = registry.themes()[name].clone();
    cx.set_global(Shown(tones));
    // `update` also hands the colours to the parts of UI Kit that keep their own copy, such
    // as a Markdown preview's code blocks and tables.
    Theme::update(cx, |shown| shown.apply_config(&theme));
}

fn step_text(smaller: bool, cx: &mut App) {
    let size = Store::get(cx).get(&TEXT_SIZE);
    Store::set(&TEXT_SIZE, TEXT_SIZE.next(size, smaller), cx);
}

fn set_text(cx: &mut App) {
    let size = px(Store::get(cx).number(&TEXT_SIZE) as f32);
    let (font, mono) = (font_of(&FONT, cx), font_of(&MONO_FONT, cx));
    let theme = cx.theme();
    if theme.font_size == size && theme.font_family == font && theme.mono_font_family == mono {
        return;
    }
    // The monospaced font keeps its size relative to the text, as the theme sets them.
    let mono_size = size * (theme.mono_font_size / theme.font_size);
    // As in `draw_in`: UI Kit's own copy sets the code in a Markdown preview.
    Theme::update(cx, |theme| {
        theme.font_size = size;
        theme.mono_font_size = mono_size;
        theme.font_family = font;
        theme.mono_font_family = mono;
    });
}
