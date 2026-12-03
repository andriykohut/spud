//! The Mac's menu bar. macOS gives an app none of its own, and without one
//! its standard keys do nothing: Cmd+Q, Cmd+H and Cmd+M are menu keys there.

use gpui_kit::*;

use crate::{settings_screen::OpenSettings, workspace::Quit};

actions!(menu, [About, Hide, HideOthers, ShowAll, Minimize, Zoom]);

/// Binds the menu's keys and sets up the menu bar. Call after the key of
/// every command in the menu is bound, since the menu shows them, and
/// before [`crate::keys::follow`], which keeps only the keys bound by then.
pub fn set(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.on_action(|_: &About, _| spud_platform::show_about_panel());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| on_active_window(cx, Window::minimize_window));
    cx.on_action(|_: &Zoom, cx| on_active_window(cx, Window::zoom_window));
    cx.set_menus([
        Menu::new("spud").items([
            MenuItem::action("About spud", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Hide spud", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit spud", Quit),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
    ]);
}

fn on_active_window(cx: &mut App, act: fn(&Window)) {
    if let Some(window) = cx.active_window() {
        // An action runs while its window is being updated, which can't be updated again
        // until that ends.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| act(window));
        });
    }
}
