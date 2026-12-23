//! Tabs in each pane.

use super::*;

#[gpui_kit::test]
fn every_tab_is_remembered_between_launches(cx: &mut TestAppContext) {
    let dir = sample_dir("tabs-remember");
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    fs::create_dir_all(&other).unwrap();
    let start = Start {
        panes: [
            PaneTabs {
                tabs: vec![tab_state(&dir), tab_state(&dir.join("dir"))],
                shown: 1,
            },
            one(tab_state(&other)),
        ],
        focused: 0,
        window: None,
        hidden_update: None,
    };
    let mut ui = Ui::open_started(cx, dir.clone(), other, start, true, "");
    assert_eq!(ui.left("pane-path"), dir.join("dir").display().to_string());
    assert!(ui.close_window());
    let state = State::read(&fs::read_to_string(ui.config.join("state.toml")).unwrap()).unwrap();
    let left = state.panes[0].clone().unwrap();
    let dirs: Vec<PathBuf> = left.tabs.iter().map(|t| t.dir.clone()).collect();
    assert_eq!(dirs, [dir.clone(), dir.join("dir")]);
    assert_eq!(left.shown, 1);
}

#[gpui_kit::test]
fn one_tab_in_each_pane_shows_no_tab_row(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-none");
    assert!(ui.tabs().is_empty());
    assert!(ui.other_tabs().is_empty());
}

#[gpui_kit::test]
fn ctrl_t_opens_a_tab_on_the_same_folder_after_the_shown_one(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-new");
    let name = ui.name();
    ui.press("down down secondary-t");
    assert_eq!(ui.tabs(), [name.clone(), format!("{name} (shown)")]);
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    assert_eq!(ui.targets(), ["b.txt"], "the cursor stays on its item");
    ui.press("home enter secondary-1 secondary-t");
    assert_eq!(
        ui.tabs(),
        [name.clone(), format!("{name} (shown)"), "dir".into()]
    );
}

#[gpui_kit::test]
fn both_panes_draw_their_tab_row_once_either_has_tabs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-both-rows");
    ui.press("secondary-t");
    let other = file_name(&ui.other);
    assert_eq!(ui.other_tabs(), [format!("{other} (shown)")]);
    let left = ui.pane.entity_id();
    let right = ui.other_pane.entity_id();
    let left_header = ui.bounds_in(left, ("sort-by", 0usize)).unwrap();
    let right_header = ui.bounds_in(right, ("sort-by", 0usize)).unwrap();
    assert_eq!(left_header.origin.y, right_header.origin.y);
    ui.press("secondary-w");
    assert!(ui.other_tabs().is_empty());
}

#[gpui_kit::test]
fn each_tab_comes_back_as_it_was_left(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, sized_dir("tabs-back"));
    let by_size = ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"];
    ui.click_header(1);
    assert_eq!(ui.listed(), by_size);
    // Marks a.txt, leaves the cursor on c.txt.
    ui.press("down down down insert up up");
    ui.press("secondary-t home enter").press("insert");
    assert_eq!(ui.targets(), ["inner.txt"]);
    ui.press("ctrl-shift-tab");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    assert_eq!(ui.listed(), by_size);
    assert_eq!(ui.targets(), ["a.txt"]);
    assert_eq!(ui.press("escape").targets(), ["c.txt"]);
    ui.press("ctrl-tab");
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
    assert_eq!(ui.targets(), ["inner.txt"]);
}

#[gpui_kit::test]
fn next_and_previous_tab_wrap_around(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-wrap");
    let name = ui.name();
    ui.press("secondary-t home enter secondary-t");
    assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
    ui.press("ctrl-tab");
    assert_eq!(
        ui.tabs(),
        [format!("{name} (shown)").as_str(), "dir", "dir"]
    );
    ui.press("ctrl-shift-tab");
    assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn ctrl_page_up_and_down_step_through_the_tabs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tab-page-keys");
    ui.press("secondary-t home enter").press("ctrl-pageup");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    ui.press("ctrl-pagedown");
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
}

#[gpui_kit::test]
fn numbered_keys_go_to_that_tab_and_9_to_the_last(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-numbers");
    let name = ui.name();
    ui.press("secondary-t home enter secondary-t");
    ui.press("secondary-1");
    assert_eq!(
        ui.tabs(),
        [format!("{name} (shown)").as_str(), "dir", "dir"]
    );
    ui.press("secondary-2");
    assert_eq!(ui.tabs(), [name.as_str(), "dir (shown)", "dir"]);
    ui.press("secondary-9");
    assert_eq!(ui.tabs(), [name.as_str(), "dir", "dir (shown)"]);
    ui.press("secondary-1 secondary-5");
    assert_eq!(
        ui.tabs(),
        [format!("{name} (shown)").as_str(), "dir", "dir"],
        "there's no tab 5"
    );
}

#[gpui_kit::test]
fn ctrl_enter_opens_the_folder_under_the_cursor_in_a_new_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-ctrl-enter");
    let name = ui.name();
    ui.press("down secondary-enter");
    assert!(ui.tabs().is_empty(), "a file opens no tab");
    ui.press("home secondary-enter");
    assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
}

#[gpui_kit::test]
fn middle_click_on_a_folder_opens_it_in_a_new_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-middle-row");
    let name = ui.name();
    let file = ui.left_bounds(("row", 1usize)).unwrap();
    ui.middle_click_at(file.center());
    assert!(ui.tabs().is_empty(), "a file opens no tab");
    let folder = ui.left_bounds(("row", 0usize)).unwrap();
    ui.middle_click_at(folder.center());
    assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
}

#[gpui_kit::test]
fn ctrl_w_closes_the_tab_and_shows_its_right_neighbour(cx: &mut TestAppContext) {
    let root = sample_dir("tabs-close");
    fs::create_dir(root.join("dir").join("deep")).unwrap();
    let mut ui = Ui::open_in(cx, root);
    let name = ui.name();
    // Each folder is listed before the keys that pick a row in it.
    ui.press("secondary-t home enter")
        .press("secondary-t home enter")
        .press("secondary-2");
    assert_eq!(ui.tabs(), [name.as_str(), "dir (shown)", "deep"]);
    ui.press("secondary-w");
    assert_eq!(ui.tabs(), [name.as_str(), "deep (shown)"]);
    ui.press("secondary-w");
    assert!(ui.tabs().is_empty(), "one tab left draws no row");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    ui.press("secondary-w");
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.display().to_string(),
        "the only tab stays"
    );
}

#[gpui_kit::test]
fn clicking_a_tab_shows_it_and_focuses_its_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-click");
    let other = file_name(&ui.other);
    ui.press("tab secondary-t tab");
    assert_eq!(ui.other_tabs(), [other.clone(), format!("{other} (shown)")]);
    let right = ui.other_pane.entity_id();
    ui.click_tab(right, 0);
    assert_eq!(ui.other_tabs(), [format!("{other} (shown)"), other.clone()]);
    ui.press("secondary-shift-n")
        .type_text("made")
        .press("enter");
    assert!(
        ui.other.join("made").is_dir(),
        "the right pane has the focus"
    );
}

#[gpui_kit::test]
fn tab_keys_do_nothing_in_a_field_or_prompt(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-fields");
    for opens in ["f2", "secondary-l", "alt-c", "shift-delete"] {
        ui.press(opens)
            .press("secondary-t secondary-enter ctrl-tab secondary-1 secondary-w");
        assert!(ui.tabs().is_empty(), "{opens}");
        ui.press("escape");
    }
    assert!(ui.exists("dir"));
}

#[gpui_kit::test]
fn copy_to_the_other_pane_goes_to_its_shown_tab(cx: &mut TestAppContext) {
    let root = sample_dir("tabs-copy");
    let mut other = root.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    let _ = fs::remove_dir_all(&other);
    fs::create_dir_all(other.join("sub")).unwrap();
    let mut ui = Ui::open_pair(cx, root, other);
    ui.press("tab secondary-t home enter tab");
    assert_eq!(ui.other_tabs().len(), 2);
    ui.press("down alt-c enter");
    assert!(ui.other.join("sub").join("a.txt").is_file());
}

#[gpui_kit::test]
fn a_tab_whose_folder_went_while_hidden_goes_to_its_parent_when_shown(cx: &mut TestAppContext) {
    let root = sample_dir("tabs-gone");
    fs::create_dir(root.join("dir").join("deep")).unwrap();
    let mut ui = Ui::open_in(cx, root);
    ui.press("secondary-t home enter")
        .press("home enter")
        .press("ctrl-shift-tab");
    fs::remove_dir_all(ui.dir.join("dir")).unwrap();
    ui.press("ctrl-tab");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    assert_eq!(ui.note(), "deep was removed");
}

#[gpui_kit::test]
fn switching_tabs_quickly_keeps_each_tabs_cursor_and_marks(cx: &mut TestAppContext) {
    let root = sample_dir("tabs-quick");
    fs::write(root.join("dir").join("zz.txt"), "").unwrap();
    let mut ui = Ui::open_in(cx, root);
    // Tab 1 marks a.txt with the cursor on c.txt; tab 2 marks inner.txt
    // with the cursor on zz.txt.
    ui.press("down insert down secondary-t home enter")
        .press("insert ctrl-shift-tab");
    // No listing finishes between these.
    ui.press_now("ctrl-tab ctrl-tab ctrl-tab").wait();
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
    assert_eq!(ui.targets(), ["inner.txt"]);
    assert_eq!(ui.press("escape").targets(), ["zz.txt"]);
    ui.press("ctrl-tab");
    assert_eq!(ui.targets(), ["a.txt"]);
    assert_eq!(ui.press("escape").targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn cut_items_show_dimmed_in_every_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-cut");
    ui.press("down secondary-x secondary-t");
    assert_eq!(ui.tabs().len(), 2);
    assert_eq!(ui.cut_rows(), ["a.txt"]);
}

#[gpui_kit::test]
fn an_operation_finished_after_switching_tabs_leaves_the_new_tabs_cursor_alone(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "tabs-op-switch");
    // A second tab on the same folder, with the cursor on c.txt.
    ui.press("secondary-t")
        .press("down down down")
        .press("ctrl-shift-tab");
    ui.press("secondary-shift-n").type_text("made");
    ui.press_now("enter ctrl-tab").wait();
    assert!(ui.listed().contains(&"made".to_string()));
    assert_eq!(ui.targets(), ["c.txt"]);
    ui.press("ctrl-shift-tab");
    assert_eq!(ui.targets(), ["made"], "its own tab lands on what it made");
}

#[gpui_kit::test]
fn an_operation_whose_tab_was_closed_changes_nothing_shown(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-op-close");
    ui.press("secondary-t")
        .press("down down down")
        .press("ctrl-shift-tab");
    ui.press("secondary-shift-n").type_text("made");
    ui.press_now("enter secondary-w").wait();
    assert!(ui.tabs().is_empty());
    assert!(ui.listed().contains(&"made".to_string()));
    assert_eq!(ui.targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn copied_items_are_unmarked_in_the_tab_they_came_from(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-copy-marks");
    // Tab 2 marks a.txt; tab 1 marks a.txt and b.txt and copies them.
    ui.press("secondary-t")
        .press("down insert")
        .press("ctrl-shift-tab");
    ui.press("down insert insert");
    ui.press_now("alt-c enter ctrl-tab").wait();
    assert!(ui.other.join("b.txt").is_file());
    assert_eq!(ui.targets(), ["a.txt"], "the other tab's own mark stays");
    ui.press("ctrl-shift-tab");
    assert_eq!(ui.targets(), ["c.txt"], "nothing is marked");
}

#[gpui_kit::test]
fn switching_tabs_off_keeps_the_shown_tab_only(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-off");
    ui.press("secondary-t")
        .press("home enter")
        .press("secondary-t secondary-2");
    assert_eq!(ui.tabs().len(), 3);
    ui.cx
        .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
    ui.cx.run_until_parked();
    assert!(ui.tabs().is_empty());
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
    ui.press("secondary-t");
    assert!(
        ui.tabs().is_empty(),
        "tab keys do nothing while tabs are off"
    );
    ui.press("backspace");
    let folder = ui.left_bounds(("row", 0usize)).unwrap();
    ui.middle_click_at(folder.center());
    assert!(
        ui.tabs().is_empty(),
        "a middle-click on a folder opens no tab while tabs are off"
    );
    ui.press("home enter");
    ui.cx
        .update(|cx| Store::set(&TABS, Value::Switch(true), cx));
    ui.press("secondary-t");
    assert_eq!(ui.tabs(), ["dir", "dir (shown)"]);
}

#[gpui_kit::test]
fn the_palette_lists_tab_commands_only_while_tabs_are_on(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-palette");
    ui.press("secondary-shift-p").type_text("new tab");
    assert!(ui.command(0).unwrap().starts_with("New tab"));
    // The first Esc clears what was typed, the second closes the palette.
    ui.press("escape escape");
    ui.cx
        .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
    ui.press("secondary-shift-p").type_text("new tab");
    let rows: Vec<String> = (0..20).filter_map(|ix| ui.command(ix)).collect();
    assert!(
        rows.iter().all(|row| !row.starts_with("New tab")),
        "{rows:?}"
    );
}

#[gpui_kit::test]
fn a_tab_command_takes_the_key_the_settings_file_gives_it(cx: &mut TestAppContext) {
    let dir = sample_dir("tabs-own-key");
    let mut ui = Ui::open_in_set(cx, dir, "[keys]\nnew_tab = \"F7\"\n");
    ui.press("secondary-t");
    assert!(ui.tabs().is_empty(), "the file's key replaces the default");
    ui.press("f7");
    assert_eq!(ui.tabs().len(), 2);
}

#[gpui_kit::test]
fn the_close_mark_closes_its_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-close-mark");
    let name = ui.name();
    ui.press("secondary-t")
        .press("home enter")
        .press("secondary-t secondary-1");
    let close = ui.left_bounds(("tab-close", 2usize)).expect("a close mark");
    ui.click_at(close.center());
    assert_eq!(ui.tabs(), [format!("{name} (shown)").as_str(), "dir"]);
}

#[gpui_kit::test]
fn a_panes_only_tab_has_no_close_mark(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-only-mark");
    ui.press("secondary-t");
    let right = ui.other_pane.entity_id();
    assert!(ui.left_bounds(("tab-close", 0usize)).is_some());
    assert_eq!(ui.other_tabs().len(), 1);
    assert!(ui.bounds_in(right, ("tab-close", 0usize)).is_none());
}

#[gpui_kit::test]
fn middle_click_on_a_tab_closes_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-middle-tab");
    ui.press("secondary-t");
    let first = ui.left_bounds(("tab", 0usize)).unwrap();
    ui.middle_click_at(first.center());
    assert!(ui.tabs().is_empty());
}

#[gpui_kit::test]
fn tab_names_shrink_before_the_row_scrolls(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-shrink", 3);
    let row = ui.left_bounds("tabs").unwrap();
    for ix in 0..3usize {
        let tab = ui.left_bounds(("tab", ix)).unwrap();
        assert!(
            tab.left() >= row.left() && tab.right() <= row.right(),
            "tab {ix} at {tab:?} runs past the row at {row:?}"
        );
    }
    assert!(ui.left_bounds("tabs-more-left").is_none());
    assert!(ui.left_bounds("tabs-more-right").is_none());
}

#[gpui_kit::test]
fn the_shown_tab_stays_in_view_when_the_row_scrolls(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-scroll", 12);
    ui.resize(450.);
    let inside = |ui: &mut Ui<'_>, ix: usize| {
        let row = ui.left_bounds("tabs").unwrap();
        let tab = ui.left_bounds(("tab", ix)).unwrap();
        tab.left() >= row.left() && tab.right() <= row.right()
    };
    ui.press("secondary-9");
    assert!(inside(&mut ui, 11));
    // A cut name keeps its first few letters.
    let least = ui
        .cx
        .update_window(ui.window, |_, window, _| {
            let font = window.text_style().font();
            text_width(window, "nnnn\u{2026}", font, px(PATH_TEXT))
        })
        .unwrap();
    for ix in 0..12usize {
        let tab = ui.left_bounds(("tab", ix)).unwrap();
        assert!(
            tab.size.width >= least,
            "tab {ix} is {:?} wide",
            tab.size.width
        );
    }
    assert!(ui.left_bounds("tabs-more-left").is_some());
    assert!(ui.left_bounds("tabs-more-right").is_none());
    ui.press("secondary-1");
    assert!(inside(&mut ui, 0));
    assert!(ui.left_bounds("tabs-more-right").is_some());
    assert!(ui.left_bounds("tabs-more-left").is_none());
}

#[gpui_kit::test]
fn the_shown_tab_stays_in_view_when_its_name_grows(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-grow", 12);
    let last = ui.dir.join("11-a-folder-name-forty-letters-long-xxxxx");
    fs::create_dir(last.join("x")).unwrap();
    ui.resize(450.);
    ui.press("secondary-9");
    // Into a folder with a short name and back out to the long one; a frame is drawn
    // between, as the row would be on screen.
    ui.press("home enter");
    ui.left_bounds("tabs");
    ui.press("backspace");
    let row = ui.left_bounds("tabs").unwrap();
    let tab = ui.left_bounds(("tab", 11usize)).unwrap();
    assert!(
        tab.left() >= row.left() && tab.right() <= row.right(),
        "the shown tab at {tab:?} is out of {row:?}"
    );
}

#[gpui_kit::test]
fn no_tab_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-sizes", 8);
    ui.press("secondary-9 secondary-- secondary-- secondary--");
    for size in 10..=20 {
        for width in [1000., 700., 450.] {
            ui.resize(width);
            let edge = px(width / 2.);
            let row = ui.left_bounds("tabs").unwrap();
            let shown = ui.left_bounds(("tab", 7usize)).unwrap();
            assert!(
                row.right() <= edge,
                "text size {size}, window {width}: the row ends at {:?}",
                row.right()
            );
            assert!(
                shown.left() >= row.left() && shown.right() <= row.right(),
                "text size {size}, window {width}: the shown tab at {shown:?} is out of {row:?}"
            );
            assert!(
                ui.left_bounds("tabs-more-right").is_none(),
                "text size {size}, window {width}: a mark after the last tab"
            );
        }
        ui.press("secondary-=");
    }
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_shift_brackets_switch_tabs_on_a_mac(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-mac-brackets");
    let name = ui.name();
    ui.press("cmd-t").press("home enter");
    ui.press("cmd-{");
    assert_eq!(ui.tabs(), [format!("{name} (shown)"), "dir".into()]);
    ui.press("cmd-}");
    assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_keys_open_and_close_tabs_on_a_mac(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-mac-keys");
    let name = ui.name();
    ui.press("cmd-enter");
    assert_eq!(ui.tabs(), [name, "dir (shown)".into()]);
    ui.press("cmd-w");
    assert!(ui.tabs().is_empty());
    ui.press("cmd-t");
    assert_eq!(ui.tabs().len(), 2);
}

#[gpui_kit::test]
fn an_operation_finished_after_moving_on_in_its_tab_leaves_the_pane_where_it_went(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "tabs-op-moved");
    ui.press("secondary-shift-n").type_text("made");
    ui.press_now("enter home enter").wait();
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("dir").display().to_string()
    );
}

#[gpui_kit::test]
fn a_tab_left_while_its_folder_relists_keeps_its_marks(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-reload-marks");
    ui.press("secondary-t").press("ctrl-shift-tab");
    ui.press("down insert");
    // Showing hidden files relists the folder; the tab is left before that's done. Each
    // press_now ends its update, so the settings change reaches the pane before Ctrl+Tab.
    ui.press_now("ctrl-h").press_now("ctrl-tab").wait();
    ui.press("ctrl-shift-tab");
    assert_eq!(ui.targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn hidden_tabs_follow_the_folders_on_top_setting(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-on-top");
    ui.press("secondary-t");
    ui.cx
        .update(|cx| Store::set(&FOLDERS_ON_TOP, Value::Switch(false), cx));
    ui.press("ctrl-tab");
    assert_eq!(
        ui.listed(),
        ["a.txt", "b.txt", "c.txt", "d.txt", "dir", "e.txt"]
    );
}

#[gpui_kit::test]
fn a_listing_started_before_the_order_changed_arrives_in_the_new_order(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "sort-while-listing");
    // Showing hidden files relists the folder; the order changes before the listing is back.
    ui.press_now("ctrl-h");
    let pane = ui.pane.clone();
    ui.cx.update(|cx| {
        pane.update(cx, |pane, cx| pane.set_sort(Sort::default().reversed(), cx));
    });
    ui.wait();
    assert_eq!(
        ui.listed(),
        ["dir", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
    );
}

#[gpui_kit::test]
fn a_tab_closed_twice_before_the_row_is_drawn_again_closes_once(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-double-close");
    let name = ui.name();
    ui.press("secondary-t secondary-t");
    assert_eq!(ui.tabs().len(), 3);
    let last = ui.left_bounds(("tab", 2usize)).unwrap().center();
    // Both clicks reach the row as it was drawn with three tabs.
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            for _ in 0..2 {
                let none = Modifiers::default();
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button: MouseButton::Middle,
                        position: last,
                        modifiers: none,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button: MouseButton::Middle,
                        position: last,
                        modifiers: none,
                        click_count: 1,
                    }),
                    cx,
                );
            }
        })
        .unwrap();
    ui.cx.run_until_parked();
    assert_eq!(ui.tabs(), [name.clone(), format!("{name} (shown)")]);
}

/// The numbers of the tabs [`open_long_tabs`] made, in the order drawn.
fn tab_numbers(ui: &mut Ui) -> Vec<String> {
    ui.tabs().iter().map(|name| name[..2].to_string()).collect()
}

#[gpui_kit::test]
fn a_dragged_tab_goes_where_the_line_shows(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-drag", 3);
    let tab = |ui: &mut Ui, ix: usize| ui.left_bounds(("tab", ix)).unwrap();
    let (first, second, third) = (tab(&mut ui, 0), tab(&mut ui, 1), tab(&mut ui, 2));
    let to = point(second.right() - px(4.), second.center().y);
    ui.drag_mouse(first.center(), to);
    let line = ui.left_bounds("tab-drop").expect("a line while dragging");
    assert!(line.left() >= second.right() && line.right() <= third.left());
    ui.release_mouse(to);
    assert_eq!(tab_numbers(&mut ui), ["01", "00", "02"]);
    assert_eq!(ui.shown_tab(), 1, "the shown tab stays shown");
    assert!(ui.left_bounds("tab-drop").is_none());

    let to = point(first.left() + px(4.), first.center().y);
    ui.drag_mouse(third.center(), to).release_mouse(to);
    assert_eq!(tab_numbers(&mut ui), ["02", "01", "00"]);
    assert_eq!(ui.shown_tab(), 2);
}

#[gpui_kit::test]
fn a_tab_dropped_past_the_last_one_goes_to_the_end(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "tabs-drag-end");
    let name = ui.name();
    ui.press("secondary-t home enter");
    let first = ui.left_bounds(("tab", 0usize)).unwrap();
    let last = ui.left_bounds(("tab", 1usize)).unwrap();
    let to = point(last.right() + px(60.), last.center().y);
    ui.drag_mouse(first.center(), to);
    let line = ui.left_bounds("tab-drop").expect("a line while dragging");
    assert!(line.left() >= last.right());
    ui.release_mouse(to);
    assert_eq!(ui.tabs(), ["dir (shown)".to_string(), name]);
}

#[gpui_kit::test]
fn a_tab_dropped_off_its_own_row_stays_where_it_was(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-drag-off", 3);
    ui.press("tab secondary-t secondary-t");
    let others = ui.other_tabs();
    let first = ui.left_bounds(("tab", 0usize)).unwrap().center();
    let list = ui.below_rows();
    let other = ui.other_pane.entity_id();
    let other_tab = ui.bounds_in(other, ("tab", 2usize)).unwrap();
    let on_other = point(other_tab.right() - px(4.), other_tab.center().y);
    for to in [list, on_other] {
        ui.drag_mouse(first, to);
        assert!(ui.left_bounds("tab-drop").is_none());
        assert!(ui.bounds_in(other, "tab-drop").is_none());
        ui.release_mouse(to);
        assert_eq!(tab_numbers(&mut ui), ["00", "01", "02"]);
        assert_eq!(ui.other_tabs(), others);
    }
}

#[gpui_kit::test]
fn ctrl_shift_page_keys_move_the_shown_tab_as_far_as_the_ends(cx: &mut TestAppContext) {
    let mut ui = open_long_tabs(cx, "tabs-move-keys", 3);
    ui.press("ctrl-shift-pagedown");
    assert_eq!(tab_numbers(&mut ui), ["01", "00", "02"]);
    assert_eq!(ui.shown_tab(), 1);
    ui.press("ctrl-shift-pagedown ctrl-shift-pagedown");
    assert_eq!(tab_numbers(&mut ui), ["01", "02", "00"]);
    ui.press("ctrl-shift-pageup ctrl-shift-pageup ctrl-shift-pageup");
    assert_eq!(tab_numbers(&mut ui), ["00", "01", "02"]);
    assert_eq!(ui.shown_tab(), 0);
}
