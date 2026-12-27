//! The menu bar: every command the palette offers, grouped into menus, each
//! with its key. The Mac shows them in its own menu bar, which also makes its
//! standard keys work: Cmd+Q, Cmd+H and Cmd+M are menu keys there. Windows
//! and Linux have no menu bar of the system's, so the window draws a
//! [`MenuBar`](crate::menu_bar::MenuBar) from the same menus, unless the
//! settings hide it.

use gpui_kit::{component::GlobalState, *};
use spud_core::{i18n::Language, sort::Sort, t};

use crate::{jobs, keys, pane, settings_screen, theme, update, workspace};

actions!(menu, [About, Hide, HideOthers, ShowAll, Minimize, Zoom]);

/// Whether the window draws the menu bar. Tests draw it on every OS, so the
/// Mac runs the in-window bar's tests too.
pub const IN_WINDOW: bool = cfg!(any(test, not(target_os = "macos")));

/// What the menus depend on: which commands are on, and what the focused
/// pane shows, for the View menu's checkmarks and the greyed-out commands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shown {
    /// Whether tabs are on, which adds the tab commands.
    pub tabs: bool,
    /// Whether the vim keys are on, which adds the vim set's own commands.
    pub vim: bool,
    /// The focused pane's order.
    pub sort: Sort,
    /// Whether hidden files are listed.
    pub hidden: bool,
    /// The language the menus are in.
    pub language: Language,
    /// Whether the focused pane is inside an archive, which greys out
    /// [`pane::CHANGES`].
    pub in_archive: bool,
}

/// Every menu, in menu bar order. Each command is named as the palette names
/// it. The spud and Window menus, and the system commands in them, are the
/// Mac's only; elsewhere Settings and Quit end the File menu and Check for
/// updates goes in Help. Inside an archive [`pane::CHANGES`] are greyed out.
pub fn menus(shown: Shown) -> Vec<Menu> {
    let mac = cfg!(target_os = "macos");
    let by = |by| shown.sort.by == by;
    let reversed = shown.sort.descending != Sort::by(shown.sort.by).descending;
    let mut all = Vec::new();
    if mac {
        all.push(Menu::new("spud").items([
            named(t!("menu-about"), &About),
            MenuItem::separator(),
            item(&update::CheckForUpdates),
            named(t!("menu-settings"), &settings_screen::OpenSettings),
            MenuItem::separator(),
            named(t!("menu-hide"), &Hide),
            named(t!("menu-hide-others"), &HideOthers),
            named(t!("menu-show-all"), &ShowAll),
            MenuItem::separator(),
            named(t!("menu-quit"), &workspace::Quit),
        ]));
    }

    let mut file = vec![
        item(&pane::Open),
        item(&workspace::OpenWith),
        item(&workspace::QuickView),
        item(&workspace::CompareFiles),
        item(&pane::RevealInFileManager),
        MenuItem::separator(),
        item(&pane::NewFolder),
    ];
    if shown.tabs {
        file.extend([
            item(&pane::NewTab),
            item(&pane::OpenInNewTab),
            item(&pane::CloseTab),
        ]);
    }
    file.extend([
        MenuItem::separator(),
        item(&pane::Rename),
        item(&workspace::CopyTo),
        item(&workspace::MoveTo),
        item(&workspace::Extract),
        item(&pane::ExtractHere),
        item(&workspace::Pack),
        MenuItem::separator(),
        item(&pane::Delete),
        item(&pane::DeletePermanently),
        MenuItem::separator(),
    ]);
    if !mac {
        file.push(item(&settings_screen::OpenSettings));
    }
    file.push(item(&settings_screen::OpenSettingsFile));
    if !mac {
        file.extend([MenuItem::separator(), item(&workspace::Quit)]);
    }
    all.push(Menu::new(t!("menu-file")).items(file));

    let mut edit = vec![
        item(&workspace::Undo),
        MenuItem::separator(),
        item(&workspace::CutFiles),
        item(&workspace::CopyFiles),
        item(&workspace::PasteFiles),
    ];
    if mac {
        edit.push(item(&workspace::MoveHere));
    }
    edit.extend([
        item(&workspace::CopyPaths),
        MenuItem::separator(),
        item(&pane::ToggleMark),
        item(&pane::MarkAll),
        item(&pane::InvertMarks),
        item(&pane::ClearMarks),
        item(&pane::MarkUp),
        item(&pane::MarkDown),
        item(&pane::MarkToStart),
        item(&pane::MarkToEnd),
    ]);
    if shown.vim {
        edit.extend([item(&pane::vim::Visual), item(&pane::vim::ToggleMarkUp)]);
    }
    edit.extend([
        MenuItem::separator(),
        item(&workspace::FindAFile),
        item(&workspace::SearchInsideFiles),
    ]);
    if shown.vim {
        edit.extend([
            item(&pane::vim::Find),
            item(&pane::vim::NextMatch),
            item(&pane::vim::PreviousMatch),
        ]);
    }
    all.push(Menu::new(t!("menu-edit")).items(edit));

    all.push(Menu::new(t!("menu-view")).items([
        checked(&pane::SortByName, by(spud_core::sort::SortBy::Name)),
        checked(&pane::SortBySize, by(spud_core::sort::SortBy::Size)),
        checked(&pane::SortByModified, by(spud_core::sort::SortBy::Modified)),
        checked(&pane::ReverseSort, reversed),
        MenuItem::separator(),
        checked(&pane::ToggleHidden, shown.hidden),
        MenuItem::separator(),
        item(&theme::BiggerText),
        item(&theme::SmallerText),
        item(&theme::DefaultTextSize),
        MenuItem::separator(),
        item(&pane::Refresh),
        item(&workspace::OpenPalette),
        item(&jobs::ToggleJobs),
    ]));

    let mut go = vec![
        item(&pane::Parent),
        item(&pane::GoBack),
        item(&pane::GoForward),
        MenuItem::separator(),
        item(&pane::GoToPath),
        item(&workspace::GoToABookmark),
        item(&pane::BookmarkThisFolder),
        item(&workspace::GoToADrive),
        MenuItem::separator(),
        item(&workspace::SwitchPane),
    ];
    if shown.vim {
        go.extend([item(&workspace::LeftPane), item(&workspace::RightPane)]);
    }
    if shown.tabs {
        go.extend([
            item(&pane::NextTab),
            item(&pane::PreviousTab),
            item(&pane::MoveTabLeft),
            item(&pane::MoveTabRight),
        ]);
    }
    if shown.vim {
        go.extend([
            MenuItem::separator(),
            item(&pane::vim::Down),
            item(&pane::vim::Up),
            item(&pane::vim::HalfPageDown),
            item(&pane::vim::HalfPageUp),
            item(&pane::vim::PageDown),
            item(&pane::vim::PageUp),
            item(&pane::vim::First),
            item(&pane::vim::Last),
        ]);
    }
    all.push(Menu::new(t!("menu-go")).items(go));

    all.push(Menu::new(t!("menu-jobs")).items([
        item(&jobs::PauseJob),
        item(&jobs::CancelJob),
        MenuItem::separator(),
        item(&jobs::Overwrite),
        item(&jobs::OverwriteOlder),
        item(&jobs::KeepBoth),
        item(&jobs::Skip),
        MenuItem::separator(),
        item(&jobs::OverwriteAll),
        item(&jobs::OverwriteOlderAll),
        item(&jobs::KeepBothAll),
        item(&jobs::SkipAll),
        MenuItem::separator(),
        item(&jobs::CloseJobs),
    ]));

    if mac {
        all.push(Menu::new(t!("menu-window")).items([
            named(t!("menu-minimize"), &Minimize),
            named(t!("menu-zoom"), &Zoom),
        ]));
    }
    let mut help = vec![item(&settings_screen::ShowKeys)];
    if !mac {
        help.push(item(&update::CheckForUpdates));
    }
    all.push(Menu::new(t!("menu-help")).items(help));
    for item in all.iter_mut().flat_map(|menu| &mut menu.items) {
        if let MenuItem::Action {
            action, disabled, ..
        } = item
        {
            *disabled = shown.in_archive && pane::changes(action.as_ref());
        }
    }
    all
}

/// Puts up the menus for `shown`: in the Mac's menu bar, and where the
/// in-window [`MenuBar`](crate::menu_bar::MenuBar) reads them.
pub fn install(shown: Shown, cx: &mut App) {
    cx.set_menus(menus(shown));
    spud_platform::set_windows_menu(&t!("menu-window"));
    let owned = menus(shown).into_iter().map(Menu::owned).collect();
    GlobalState::global_mut(cx).set_app_menus(owned);
}

/// A menu item for `action`, named as the palette names it.
fn item(action: &dyn Action) -> MenuItem {
    checked(action, false)
}

/// [`item`], with a checkmark when `on`.
fn checked(action: &dyn Action, on: bool) -> MenuItem {
    let name = keys::label_of(action)
        .unwrap_or_else(|| panic!("{} has no name in the palette", action.name()));
    named(name, action).checked(on)
}

/// A menu item for `action` named `name`.
fn named(name: String, action: &dyn Action) -> MenuItem {
    // `MenuItem::action` takes the action by value; these are shared statics.
    MenuItem::Action {
        name: name.into(),
        action: action.boxed_clone(),
        os_action: None,
        checked: false,
        disabled: false,
    }
}

/// Binds the Mac's own menu keys and runs its system commands.
#[cfg(target_os = "macos")]
pub fn bind_keys(cx: &mut App) {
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
}

#[cfg(target_os = "macos")]
fn on_active_window(cx: &mut App, act: fn(&Window)) {
    if let Some(window) = cx.active_window() {
        // An action runs while its window is being updated, which can't be updated again
        // until that ends.
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| act(window));
        });
    }
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` brings GPUI's `test` macro into scope; plain tests need the built-in one.
    use ::core::prelude::v1::test;
    use spud_core::sort::{Sort, SortBy};

    use super::*;
    use crate::{palette, pane, workspace};

    /// Every action item in `menus`, submenus included: its name, action and
    /// whether it's checked.
    fn items(menus: &[Menu]) -> Vec<(&str, &dyn Action, bool)> {
        fn walk<'a>(items: &'a [MenuItem], found: &mut Vec<(&'a str, &'a dyn Action, bool)>) {
            for item in items {
                match item {
                    MenuItem::Action {
                        name,
                        action,
                        checked,
                        ..
                    } => found.push((name.as_ref(), action.as_ref(), *checked)),
                    MenuItem::Submenu(menu) => walk(&menu.items, found),
                    _ => {}
                }
            }
        }
        let mut found = Vec::new();
        for menu in menus {
            walk(&menu.items, &mut found);
        }
        found
    }

    fn shown(tabs: bool, vim: bool, sort: Sort, hidden: bool) -> Shown {
        Shown {
            tabs,
            vim,
            sort,
            hidden,
            language: Language::English,
            in_archive: false,
        }
    }

    #[test]
    fn every_palette_command_is_in_one_menu() {
        let all = menus(shown(true, true, Sort::default(), false));
        let found = items(&all);
        let commands = (palette::LIST.iter())
            .chain(palette::TABS)
            .chain(palette::VIM)
            .chain(palette::JOBS)
            .map(|(_, a)| *a)
            .chain([&workspace::OpenPalette as &dyn Action]);
        for action in commands {
            let n = found
                .iter()
                .filter(|(_, a, _)| a.partial_eq(action))
                .count();
            assert_eq!(n, 1, "{} is in {n} menus", action.name());
        }
    }

    #[test]
    fn tab_and_vim_commands_show_only_while_on() {
        let all = menus(shown(false, false, Sort::default(), false));
        let found = items(&all);
        let gone: [&dyn Action; 4] = [
            &pane::NewTab,
            &pane::NextTab,
            &pane::vim::Down,
            &workspace::LeftPane,
        ];
        for gone in gone {
            assert!(
                !found.iter().any(|(_, a, _)| a.partial_eq(gone)),
                "{}",
                gone.name()
            );
        }
    }

    #[test]
    fn view_menu_checks_the_order_and_hidden_files() {
        let size_reversed = Sort::by(SortBy::Size).reversed();
        let all = menus(shown(true, false, size_reversed, true));
        let checked: Vec<&str> = items(&all)
            .into_iter()
            .filter(|(_, _, checked)| *checked)
            .map(|(name, _, _)| name)
            .collect();
        assert_eq!(
            checked,
            ["Sort by size", "Reverse sort", "Show or hide hidden files"]
        );
    }
}
