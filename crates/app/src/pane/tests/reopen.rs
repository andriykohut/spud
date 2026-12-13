//! What spud remembers between launches.

use super::*;

#[gpui_kit::test]
fn closing_the_window_remembers_each_pane_its_order_cursor_and_focus(cx: &mut TestAppContext) {
    let dir = sized_dir("remember");
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    fs::create_dir_all(&other).unwrap();
    let start = Start {
        panes: [dir.clone(), other.clone()].map(|dir| one(tab_state(&dir))),
        focused: 0,
        window: None,
        hidden_update: None,
    };
    let mut ui = Ui::open_started(cx, dir.clone(), other.clone(), start, true, "");
    ui.click_header(1).press("down down tab");
    assert!(ui.close_window());
    let state = State::read(&fs::read_to_string(ui.config.join("state.toml")).unwrap()).unwrap();
    let left = state.panes[0].clone().unwrap().tabs.remove(0);
    assert_eq!(left.dir, dir);
    assert_eq!(left.sort.name(), "size");
    assert_eq!(
        left.cursor.map(|c| (c.name, c.row)),
        Some(("c.txt".into(), 2))
    );
    assert_eq!(state.panes[1].clone().unwrap().tabs[0].dir, other);
    assert_eq!(state.focused, 1);
    assert!(state.window.is_some());
}

#[gpui_kit::test]
fn a_pane_starts_in_its_remembered_order_on_its_cursor_item(cx: &mut TestAppContext) {
    let dir = sized_dir("start");
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    fs::create_dir_all(&other).unwrap();
    let start = Start {
        panes: [
            one(PaneState {
                dir: dir.clone(),
                sort: Sort::by(SortBy::Size),
                cursor: Some(Cursor {
                    name: "a.txt".into(),
                    row: 0,
                }),
            }),
            one(tab_state(&other)),
        ],
        focused: 1,
        window: None,
        hidden_update: None,
    };
    let mut ui = Ui::open_started(cx, dir, other, start, false, "");
    assert_eq!(
        ui.listed(),
        ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
    );
    assert_eq!(ui.targets(), ["a.txt"]);
    ui.press("secondary-shift-n")
        .type_text("made")
        .press("enter");
    assert!(
        ui.other.join("made").is_dir(),
        "the right pane has the focus"
    );
}

#[gpui_kit::test]
fn a_cursor_item_thats_gone_leaves_the_cursor_on_its_row(cx: &mut TestAppContext) {
    let dir = sample_dir("start-gone");
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    fs::create_dir_all(&other).unwrap();
    let start = Start {
        panes: [
            one(PaneState {
                dir: dir.clone(),
                sort: Sort::default(),
                cursor: Some(Cursor {
                    name: "gone.txt".into(),
                    row: 3,
                }),
            }),
            one(tab_state(&other)),
        ],
        focused: 0,
        window: None,
        hidden_update: None,
    };
    let mut ui = Ui::open_started(cx, dir, other, start, false, "");
    assert_eq!(ui.targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn without_reopening_panes_start_in_the_default_sort_from_the_settings(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-start");
    ui.edit_settings(
        "[general]\nreopen = false\n\n[files]\ndefault_sort = \"size\"\nfolders_on_top = false\n",
    );
    assert!(ui.until(|ui| {
        ui.cx
            .read(|cx| !Store::get(cx).switch(&spud_core::settings::REOPEN))
    }));
    let state = ui.config.join("state.toml");
    fs::write(&state, "focused = 1\n").unwrap();
    let dir = ui.dir.clone();
    let start = ui
        .cx
        .read(|cx| crate::settings::start(&[], &dir, Some(&state), cx));
    assert_eq!(start.focused, 0, "nothing remembered");
    assert_eq!(
        start.panes[0].tabs[0].sort,
        Sort::by(SortBy::Size).with_folders_first(false)
    );
}

#[gpui_kit::test]
fn with_reopening_spud_starts_from_what_it_remembered(cx: &mut TestAppContext) {
    let ui = Ui::open(cx, "settings-reopen");
    let state = ui.config.join("state.toml");
    fs::write(&state, "focused = 1\n").unwrap();
    let dir = ui.dir.clone();
    let start = ui
        .cx
        .read(|cx| crate::settings::start(&[], &dir, Some(&state), cx));
    assert_eq!(start.focused, 1);
}
