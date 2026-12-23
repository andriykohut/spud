//! Marks, clicks, the right-click menu and Open with on a pane's rows.

use super::*;

#[gpui_kit::test]
fn a_screen_reader_hears_the_name_of_the_row_the_cursor_is_on(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "spoken-row");
    assert_eq!(ui.spoken_row(), "dir (folder)");
    assert_eq!(ui.press("down").spoken_row(), "a.txt");
}

#[gpui_kit::test]
fn a_screen_reader_hears_whether_a_row_is_marked(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "spoken-mark");
    // Insert moves down after marking, so Up returns to the row it marked.
    assert_eq!(ui.press("insert up").spoken_row(), "dir (folder) (marked)");
    assert_eq!(ui.press("insert up").spoken_row(), "dir (folder)");
}

#[gpui_kit::test]
fn without_marks_operations_act_on_the_cursor_row(cx: &mut TestAppContext) {
    assert_eq!(Ui::open(cx, "cursor").press("down").targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn insert_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "insert").press("insert down insert").targets();
    assert_eq!(targets, ["dir", "b.txt"]);
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn ctrl_space_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "ctrl-space")
        .press("ctrl-space down ctrl-space")
        .targets();
    assert_eq!(targets, ["dir", "b.txt"]);
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn shift_space_marks_the_cursor_row_and_moves_down(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "mac-mark")
        .press("shift-space down shift-space")
        .targets();
    assert_eq!(targets, ["dir", "b.txt"]);
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn shift_space_in_a_name_types_a_space(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mac-field-space");
    ui.press("down f2")
        .type_text("x")
        .press("shift-space")
        .type_text("y")
        .press("enter");
    assert!(ui.exists("x y.txt"));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn mac_file_keys_in_a_name_stay_in_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mac-field-keys");
    ui.press("f2 cmd-backspace cmd-alt-backspace cmd-up cmd-down");
    assert_eq!(ui.prompt(), "", "no delete was asked for");
    let targets = ui.press("escape").targets();
    assert!(ui.exists("dir"));
    assert_eq!(targets, ["dir"], "still in the same folder");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_down_opens_a_folder_and_cmd_up_goes_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mac-nav");
    assert_eq!(ui.press("cmd-down").targets(), ["inner.txt"]);
    assert_eq!(ui.press("cmd-up").targets(), ["dir"]);
}

#[gpui_kit::test]
fn insert_on_a_marked_row_unmarks_it(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "unmark")
        .press("insert insert up insert")
        .targets();
    assert_eq!(targets, ["dir"]);
}

#[gpui_kit::test]
fn space_does_not_mark(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "space")
        .press("down space escape down")
        .targets();
    assert_eq!(targets, ["b.txt"]);
}

#[gpui_kit::test]
fn space_is_part_of_a_name_being_typed(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("spud-pane-{}-find-space", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    for name in ["a.txt", "b c.txt", "bc.txt"] {
        fs::write(dir.join(name), "").unwrap();
    }
    let targets = Ui::open_in(cx, dir).press("b space c").targets();
    assert_eq!(targets, ["b c.txt"]);
}

#[gpui_kit::test]
fn shift_down_selects_a_range_from_the_anchor(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-down")
        .press("down shift-down shift-down")
        .targets();
    assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
}

#[gpui_kit::test]
fn reversing_shift_direction_shrinks_the_range(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-reverse")
        .press("down shift-down shift-down shift-up")
        .targets();
    assert_eq!(targets, ["a.txt", "b.txt"]);
}

#[gpui_kit::test]
fn shift_range_adds_to_earlier_marks(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-add")
        .press("insert down shift-down")
        .targets();
    assert_eq!(targets, ["dir", "b.txt", "c.txt"]);
}

#[gpui_kit::test]
fn shrinking_a_range_keeps_marks_made_before_it(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-shrink")
        .press("down down down insert up up up")
        .press("shift-down shift-down shift-down shift-up shift-up shift-up")
        .targets();
    assert_eq!(targets, ["a.txt", "c.txt"]);
}

#[gpui_kit::test]
fn shift_end_selects_through_the_last_row(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-end")
        .press("down down shift-end")
        .targets();
    assert_eq!(targets, ["b.txt", "c.txt", "d.txt", "e.txt"]);
}

#[gpui_kit::test]
fn star_inverts_the_marks(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "invert").press("insert *").targets();
    assert_eq!(targets, ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
}

#[gpui_kit::test]
fn escape_clears_the_marks_but_keeps_the_cursor(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "escape")
        .press("insert insert escape")
        .targets();
    assert_eq!(targets, ["b.txt"]);
}

// On Windows a drag runs the system's own drag loop, which a test can't drive.
#[cfg(not(windows))]
#[gpui_kit::test]
fn dragging_marked_rows_shows_how_many_go_and_keeps_the_marks(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drag-marked");
    ui.press("insert insert insert");
    assert_eq!(ui.drag_label(1), "3 items");
    assert_eq!(ui.targets(), ["dir", "a.txt", "b.txt"]);
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn dragging_an_unmarked_row_shows_its_name_and_drags_it_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drag-one");
    ui.press("insert");
    assert_eq!(ui.drag_label(4), "d.txt");
}

#[gpui_kit::test]
fn entering_a_folder_drops_the_marks(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "enter").press("insert up enter").targets();
    assert_eq!(targets, ["inner.txt"]);
}

#[gpui_kit::test]
fn enter_on_a_file_no_app_opens_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "no-app");
    let (a, b) = (ui.dir.join("a.txt"), ui.dir.join("b.txt"));
    crate::opener::refuse(&a);
    ui.press("down down enter");
    assert_eq!(ui.note(), "");
    ui.press("up enter");
    assert_eq!(ui.note(), "No app opened a.txt");
    assert_eq!(crate::opener::opened(), [b, a]);
}

#[gpui_kit::test]
fn ctrl_click_toggles_marks_without_clearing_others(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "secondary-click")
        .click(1, SECONDARY)
        .click(3, SECONDARY)
        .targets();
    assert_eq!(targets, ["a.txt", "c.txt"]);
}

#[gpui_kit::test]
fn shift_click_marks_the_range_from_the_cursor(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "shift-click")
        .press("down")
        .click(3, SHIFT)
        .targets();
    assert_eq!(targets, ["a.txt", "b.txt", "c.txt"]);
}

#[gpui_kit::test]
fn plain_click_clears_the_marks(cx: &mut TestAppContext) {
    let targets = Ui::open(cx, "plain-click")
        .press("insert insert")
        .click(4, NONE)
        .targets();
    assert_eq!(targets, ["d.txt"]);
}

#[gpui_kit::test]
fn right_click_on_an_unmarked_row_leaves_only_it_chosen(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "right-click-unmarked");
    ui.press("insert insert");
    let menu = ui.menu_on(4);
    assert_eq!(menu.first().map(String::as_str), Some("Open"));
    assert!(
        menu.iter()
            .any(|item| *item == t!("cmd-reveal-in-file-manager"))
    );
    assert_eq!(ui.targets(), ["d.txt"]);
}

#[gpui_kit::test]
fn right_click_on_a_marked_row_keeps_the_marks(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "right-click-marked");
    ui.press("down insert insert");
    ui.menu_on(1);
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
}

#[gpui_kit::test]
fn rename_from_the_right_click_menu_renames_the_row(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "right-click-rename");
    ui.menu_on(2);
    ui.pick("Rename").type_text("x").press("enter");
    assert!(ui.exists("x.txt"));
    assert!(!ui.exists("b.txt"));
}

#[gpui_kit::test]
fn shift_f10_opens_the_marks_menu_under_the_cursor_row(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "shift-f10");
    // Tall enough for the whole menu under the row.
    VisualTestContext::from_window(ui.window, ui.cx).simulate_resize(size(px(1000.), px(800.)));
    ui.press("down insert insert shift-f10");
    assert_eq!(ui.menu_items().first().map(String::as_str), Some("Open"));
    let row = ui.left_bounds(("row", 3usize)).unwrap();
    let menu = ui.bounds_of("popup-menu").unwrap();
    assert_eq!(menu.left(), row.left());
    let gap = row.bottom() - menu.top();
    assert!(
        px(0.) <= gap && gap <= px(1.),
        "{menu:?} hangs from {row:?}"
    );
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    ui.press("escape");
    assert_eq!(ui.bounds_of("popup-menu"), None);
}

#[gpui_kit::test]
fn right_click_below_the_rows_offers_the_folders_commands(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "right-click-folder");
    let last = ui.left_bounds(("row", 5usize)).unwrap();
    let below = last.center() + point(px(0.), last.size.height * 3.);
    assert_eq!(
        ui.menu_at(below),
        [
            "New folder",
            "Paste",
            "Show or hide hidden files",
            "Refresh"
        ]
    );
}

#[gpui_kit::test]
fn reveal_shows_the_cursor_item_in_the_file_manager(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "reveal");
    let (b, c) = (ui.dir.join("b.txt"), ui.dir.join("c.txt"));
    ui.press(&format!("down down {REVEAL_KEY}"));
    ui.menu_on(3);
    ui.pick(&t!("cmd-reveal-in-file-manager"));
    assert_eq!(crate::opener::revealed(), [b, c]);
}

#[gpui_kit::test]
fn open_with_lists_the_apps_default_first_then_any_other(cx: &mut TestAppContext) {
    crate::opener::offer(vec![program("TextEdit", true), program("Zed", false)]);
    let mut ui = Ui::open(cx, "open-with-list");
    ui.menu_on(2);
    ui.pick("Open with…");
    assert_eq!(ui.label_of("open-with-picker"), "Open b.txt with");
    assert_eq!(
        ui.app_rows(),
        ["TextEdit default", "Zed", &t!(crate::open_with::OTHER)]
    );
}

#[gpui_kit::test]
fn picking_an_app_opens_the_marked_items_in_it(cx: &mut TestAppContext) {
    crate::opener::offer(vec![program("TextEdit", true), program("Zed", false)]);
    let mut ui = Ui::open(cx, "open-with-pick");
    let (a, b) = (ui.dir.join("a.txt"), ui.dir.join("b.txt"));
    ui.press("down insert insert");
    ui.menu_on(1);
    ui.pick("Open with…");
    assert_eq!(ui.label_of("open-with-picker"), "Open 2 items with");
    ui.type_text("zed");
    assert_eq!(ui.app_rows(), ["Zed"]);
    ui.press("enter");
    assert_eq!(
        crate::opener::opened_with(),
        [(vec![a, b], "/Apps/Zed".to_owned())]
    );
    assert!(ui.app_rows().is_empty(), "the picker closes");
}

#[gpui_kit::test]
fn typing_selects_the_first_matching_name(cx: &mut TestAppContext) {
    assert_eq!(Ui::open(cx, "find").press("c").targets(), ["c.txt"]);
}
