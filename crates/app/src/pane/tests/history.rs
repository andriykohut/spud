//! Back and forward through the folders a pane has shown.

use super::*;

#[gpui_kit::test]
fn back_returns_to_the_folder_left_with_the_cursor_on_its_item_and_forward_comes_again(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "history-back");
    let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
    ui.press("down down down");
    assert_eq!(ui.targets(), ["c.txt"]);
    ui.press("secondary-l").type_text(&other).press("enter");
    assert_eq!(ui.left("pane-path"), other);
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
    assert_eq!(ui.targets(), ["c.txt"]);
    ui.press(FORWARD);
    assert_eq!(ui.left("pane-path"), other);
}

#[gpui_kit::test]
fn going_somewhere_new_after_going_back_leaves_nothing_ahead(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-fork");
    let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
    ui.press("enter").press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
    ui.press("secondary-l").type_text(&other).press("enter");
    ui.press(FORWARD);
    assert_eq!(ui.left("pane-path"), other);
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
}

#[gpui_kit::test]
fn going_up_is_a_step_back_goes_down_again(cx: &mut TestAppContext) {
    let root = sample_dir("history-up");
    let mut ui = Ui::open_in(cx, root.join("dir"));
    ui.press("backspace");
    assert_eq!(ui.left("pane-path"), root.display().to_string());
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), root.join("dir").display().to_string());
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn listing_the_folder_shown_again_is_not_a_step(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-same");
    let dir = ui.dir.display().to_string();
    let inner = ui.dir.join("dir").display().to_string();
    ui.press("enter");
    // A refresh, an operation's listing, and going to the folder shown.
    ui.press("secondary-r");
    ui.press("secondary-shift-n")
        .type_text("new")
        .press("enter");
    ui.press("secondary-l").type_text(&inner).press("enter");
    assert_eq!(ui.left("pane-path"), inner);
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
}

#[gpui_kit::test]
fn each_tab_goes_back_through_its_own_folders_and_a_new_tab_has_none(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-tabs");
    let dir = ui.dir.display().to_string();
    let inner = ui.dir.join("dir").display().to_string();
    ui.press("enter").press("secondary-t");
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), inner);
    ui.press("ctrl-tab").press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
}

#[gpui_kit::test]
fn a_folder_gone_since_is_skipped_and_named(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-gone");
    let (dir, other) = (ui.dir.display().to_string(), ui.other.display().to_string());
    ui.press("enter")
        .press("secondary-l")
        .type_text(&other)
        .press("enter");
    fs::remove_dir_all(ui.dir.join("dir")).unwrap();
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
    assert_eq!(ui.note(), "Skipped dir: it's gone");
}

#[gpui_kit::test]
fn with_every_folder_behind_gone_the_pane_stays_and_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-all-gone");
    let other = ui.other.display().to_string();
    ui.press("enter")
        .press("secondary-l")
        .type_text(&other)
        .press("enter");
    fs::remove_dir_all(&ui.dir).unwrap();
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), other);
    assert_eq!(ui.note(), "Skipped 2 folders that are gone");
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), other);
}

#[gpui_kit::test]
fn leaving_a_folder_still_being_listed_remembers_where_its_cursor_was_going(
    cx: &mut TestAppContext,
) {
    let root = sample_dir("history-loading");
    for n in 1..=3 {
        fs::create_dir(root.join(format!("dir-{n}"))).unwrap();
    }
    let deep = root.join("dir-3");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"] {
        fs::write(deep.join(name), "").unwrap();
    }
    let mut ui = Ui::open_in(cx, root);
    // Into dir-3 on row 3, and out again before its rows arrive: the rows
    // on screen are still the ones of the folder above.
    ui.press("down down down").press_now("enter");
    ui.press("backspace").press(BACK);
    assert_eq!(ui.left("pane-path"), deep.display().to_string());
    assert_eq!(ui.targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn going_elsewhere_while_back_looks_for_its_folder_wins(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-race");
    let dir = ui.dir.display().to_string();
    ui.press("enter").press_now(BACK).press("backspace");
    assert_eq!(ui.left("pane-path"), dir);
}

#[gpui_kit::test]
fn going_back_and_forward_can_be_given_keys_and_run_from_the_palette(cx: &mut TestAppContext) {
    let dir = sample_dir("history-commands");
    let mut ui = Ui::open_in_set(cx, dir.clone(), "[keys]\ngo_back = \"F9\"\n");
    let inner = dir.join("dir").display().to_string();
    ui.press("enter").press("f9");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    ui.press("secondary-shift-p")
        .type_text("go forward")
        .press("enter");
    assert_eq!(ui.left("pane-path"), inner);
}

#[gpui_kit::test]
fn the_mouse_side_buttons_go_back_and_forward_in_the_pane_under_the_pointer(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "history-mouse");
    let dir = ui.dir.display().to_string();
    let inner = ui.dir.join("dir").display().to_string();
    let back = MouseButton::Navigate(NavigationDirection::Back);
    let forward = MouseButton::Navigate(NavigationDirection::Forward);
    ui.press("enter").press("tab");
    // Over the status line, where no file list takes the focus by itself.
    let at = ui.left_bounds("pane-status").unwrap().center();
    ui.click_button_at(at, back);
    assert_eq!(ui.left("pane-path"), dir);
    // The pane under the pointer has the focus now, so a key acts on it.
    ui.press(FORWARD);
    assert_eq!(ui.left("pane-path"), inner);
    ui.press("tab").click_button_at(at, back).press("tab");
    ui.click_button_at(at, forward);
    assert_eq!(ui.left("pane-path"), inner);
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir);
}

#[gpui_kit::test]
fn the_history_keys_do_nothing_from_a_name_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "history-field");
    let inner = ui.dir.join("dir").display().to_string();
    ui.press("enter");
    for opens in ["f2", "secondary-l", "secondary-shift-n"] {
        ui.press(opens).press(BACK).press(FORWARD).press("escape");
        assert_eq!(ui.left("pane-path"), inner, "{opens}");
    }
}
