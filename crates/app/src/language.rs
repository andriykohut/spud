//! The language spud speaks: the one the settings pick, or the OS's on System. A pick applies
//! at once: the views draw their text again, and the menus follow through [`crate::menu::Shown`].

use gpui_kit::*;
use spud_core::{
    i18n::{self, Language},
    settings::LANGUAGE,
};

use crate::settings::Store;

/// Speaks the language the settings pick, now and whenever the pick changes.
pub fn follow(cx: &mut App) {
    let mut applied = None;
    let mut apply = move |cx: &mut App| {
        let pick = Store::get(cx).choice(&LANGUAGE);
        if applied == Some(pick) {
            return;
        }
        applied = Some(pick);
        // First, as on macOS the OS's languages read below start with the app's own pick.
        // A test run would leave the pick in the test binary's macOS preferences.
        if !cfg!(test) {
            spud_platform::set_app_language((pick != "system").then_some(pick));
        }
        let before = i18n::language();
        let language = Language::ALL
            .into_iter()
            .find(|l| l.code() == pick)
            // Tests must not depend on the language of the machine running them.
            .unwrap_or(if cfg!(test) {
                Language::English
            } else {
                Language::of_os()
            });
        i18n::set_language(language);
        gpui_kit::component::set_locale(language.code());
        // The settings file's problems were worded when it was read.
        if language != before {
            cx.update_global::<Store, _>(|store, cx| store.read(cx));
        }
        cx.refresh_windows();
    };
    apply(cx);
    cx.observe_global::<Store>(apply).detach();
}
