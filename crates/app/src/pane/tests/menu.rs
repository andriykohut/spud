//! The menu bar, as someone using spud meets it: menus that follow what the
//! focused pane shows and the settings file.

use super::*;
use gpui_kit::component::GlobalState;

impl Ui<'_> {
    /// Whether the menus spud installed have `item` in `menu`, and whether
    /// it's checked.
    fn menu_item(&mut self, menu: &str, item: &str) -> (bool, bool) {
        self.cx.update(|cx| {
            let menus = GlobalState::global(cx).app_menus();
            let Some(menu) = menus.iter().find(|m| m.name.as_ref() == menu) else {
                return (false, false);
            };
            menu.items
                .iter()
                .find_map(|i| match i {
                    OwnedMenuItem::Action { name, checked, .. } if name == item => {
                        Some((true, *checked))
                    }
                    _ => None,
                })
                .unwrap_or((false, false))
        })
    }
}

#[gpui_kit::test]
fn sorting_by_size_checks_it_in_the_view_menu(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-sort");
    assert_eq!(ui.menu_item("View", "Sort by size"), (true, false));
    ui.click_header(1);
    assert_eq!(ui.menu_item("View", "Sort by size"), (true, true));
    assert_eq!(ui.menu_item("View", "Sort by name"), (true, false));
}

#[gpui_kit::test]
fn the_view_menu_checks_the_sort_of_the_pane_switched_to(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-sort-switch");
    ui.click_header(1).press("tab");
    assert_eq!(ui.menu_item("View", "Sort by name"), (true, true));
}

#[gpui_kit::test]
fn a_settings_file_change_installs_the_menus_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-keys");
    ui.cx
        .update(|cx| GlobalState::global_mut(cx).set_app_menus(Vec::new()));
    ui.edit_settings("[keys]\nnew_folder = \"Ctrl+Alt+N\"\n");
    assert!(ui.until(|ui| ui.own_keys() == 1));
    // The keys the menus show come from the keymap as they're installed.
    assert_eq!(ui.menu_item("File", "New folder"), (true, false));
}

impl Ui<'_> {
    /// Clicks `name` in the in-window menu bar.
    fn click_menu(&mut self, name: &str) -> &mut Self {
        let at = self
            .cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .within("app-menu-bar")
                    .find_by_label(name)
                    .bounds()
                    .center()
            })
            .unwrap();
        self.click_at(at)
    }

    /// Whether the in-window menu bar shows.
    fn menu_bar_shown(&mut self) -> bool {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let bar = ElementId::Name("app-menu-bar".into());
                (window.elements().iter()).any(|e| e.path().contains(&bar))
            })
            .unwrap()
    }

    /// The items of the open menu; empty when none is open.
    fn open_menu(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let menu = ElementId::Name("popup-menu".into());
                (window.find_all_by_role(Role::MenuItem).iter())
                    .filter(|item| item.path().contains(&menu))
                    .filter_map(|item| item.label().map(str::to_owned))
                    .collect()
            })
            .unwrap()
    }
}

#[gpui_kit::test]
fn the_menu_bar_runs_a_command_in_the_focused_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-run");
    ui.click_menu("File").pick("New folder");
    ui.type_text("made").press("enter");
    assert!(ui.dir.join("made").is_dir());
    assert!(!ui.other.join("made").exists());
}

#[gpui_kit::test]
fn a_menu_opened_from_a_name_field_runs_its_command_in_that_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-from-field");
    ui.activate()
        .press("f2")
        .click_menu("File")
        .pick("New folder");
    ui.type_text("made").press("enter");
    assert!(ui.dir.join("made").is_dir());
}

#[gpui_kit::test]
fn a_menu_opened_from_an_overlay_runs_its_command_in_the_pane_it_was_for(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-from-overlay");
    ui.activate().press("tab");
    for name in [
        "palette",
        "finder",
        "text-search",
        "bookmarks",
        "drives",
        "open-with",
    ] {
        match name {
            "palette" => ui.press("secondary-shift-p"),
            "finder" => ui.press(secondary!("p")),
            "text-search" => ui.press(secondary!("shift-f")),
            "bookmarks" => ui.press(secondary!("b")),
            "drives" => ui.press(secondary!("shift-d")),
            _ => ui.click_menu("File").pick("Open with…"),
        };
        ui.click_menu("File").pick("New folder");
        ui.type_text(name).press("enter");
        assert!(ui.other.join(name).is_dir(), "from the {name}");
    }
}

#[gpui_kit::test]
fn a_menu_stays_open_while_the_window_redraws(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-redraw");
    ui.click_menu("View");
    ui.cx
        .update_window(ui.window, |_, window, _| window.refresh())
        .unwrap();
    ui.cx.run_until_parked();
    assert!(ui.open_menu().iter().any(|item| item == "Sort by size"));
}

#[gpui_kit::test]
fn the_menu_bar_setting_hides_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-hide");
    assert!(ui.menu_bar_shown());
    ui.edit_settings("[general]\nmenu_bar = false\n");
    assert!(ui.until(|ui| !ui.menu_bar_shown()));
}

#[gpui_kit::test]
fn clicking_the_open_title_closes_its_menu_with_keys_back_in_the_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-close");
    ui.click_menu("File").click_menu("File");
    assert!(ui.open_menu().is_empty());
    assert_eq!(ui.press("down").targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn the_file_menu_greys_out_changes_inside_an_archive(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "menu-zip");
    ui.click_menu("File");
    assert_eq!(
        ui.disabled_items(),
        [
            "New folder",
            "Rename",
            "Move to the other pane",
            "Extract here",
            "Pack\u{2026}",
            &t!("cmd-delete"),
            "Delete permanently"
        ]
    );
}

#[gpui_kit::test]
fn the_row_menu_offers_pack_outside_archives_only(cx: &mut TestAppContext) {
    {
        let mut ui = Ui::open(cx, "menu-pack");
        assert!(ui.menu_on(1).contains(&"Pack\u{2026}".to_string()));
    }
    let mut ui = inside_photos(cx, "menu-pack-inside");
    ui.menu_on(0);
    assert!(!ui.menu_items().contains(&"Pack\u{2026}".to_string()));
}

#[gpui_kit::test]
fn right_opens_the_next_menu(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-right");
    ui.click_menu("File").press("right");
    assert_eq!(ui.open_menu().first().map(String::as_str), Some("Undo"));
}

impl Ui<'_> {
    /// Whether `key`, pressed now, is used up in the window, so that the
    /// Mac's menu bar never gets it.
    fn used_up(&mut self, key: &'static str) -> bool {
        let key = Keystroke::parse(key).unwrap();
        self.cx
            .update_window(self.window, move |_, window, cx| {
                window.dispatch_keystroke(key, cx)
            })
            .unwrap()
    }
}

#[gpui_kit::test]
fn file_list_keys_stop_in_a_name_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "menu-guard");
    ui.press("secondary-shift-n");
    for key in [
        secondary!("w"),
        secondary!("r"),
        secondary!("shift-d"),
        "f2",
    ] {
        assert!(ui.used_up(key), "{key} got past the name field");
    }
    ui.type_text("made").press("enter");
    assert!(ui.dir.join("made").is_dir(), "the name field closed");
}

#[gpui_kit::test]
fn a_settings_file_key_stops_in_a_name_field(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "menu-guard-own", r#"mark_all = "Ctrl+Alt+A""#);
    ui.press("secondary-shift-n");
    assert!(ui.used_up("ctrl-alt-a"));
}

#[gpui_kit::test]
fn the_mac_menu_shows_each_command_s_palette_key(cx: &mut TestAppContext) {
    let ui = Ui::open(cx, "menu-mac-keys");
    ui.cx.update(|cx| {
        // How GPUI picks a Mac menu item's key: gpui-pre-macos's platform.rs, set_menus.
        let mut zed = KeyContext::default();
        zed.add("Workspace");
        zed.add("Pane");
        zed.add("Editor");
        let keymap = cx.key_bindings();
        let keymap = keymap.borrow();
        let commands = (crate::palette::LIST.iter())
            .chain(crate::palette::TABS)
            .chain(crate::palette::JOBS);
        for (name, action) in commands {
            let mut bindings = keymap.bindings_for_action(*action);
            let Some(shown) = keymap.bindings_for_action(*action).last() else {
                continue;
            };
            let picked = (bindings.find(|b| b.predicate().is_none_or(|p| p.eval(&[zed.clone()]))))
                .or_else(|| keymap.bindings_for_action(*action).next())
                .unwrap();
            assert!(
                crate::keys::same_strokes(picked, shown),
                "{name}: {:?} for {:?}",
                picked.keystrokes(),
                shown.keystrokes()
            );
        }
    });
}
