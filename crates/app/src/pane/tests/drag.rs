//! Files dropped in from other apps, and rows dragged between panes.

use super::*;

#[gpui_kit::test]
fn files_dropped_on_empty_space_are_copied_into_the_panes_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-here");
    let files = ui.files_elsewhere(&["x.txt", "y.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert_eq!(fs::read_to_string(ui.dir.join("x.txt")).unwrap(), "x.txt");
    assert!(ui.dir.join("y.txt").is_file());
    assert!(files.iter().all(|f| f.is_file()), "the originals stay");
}

#[gpui_kit::test]
fn files_dropped_on_a_folder_row_go_into_that_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-folder");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(0);
    ui.drop_files(&files, at);
    assert!(ui.dir.join("dir").join("x.txt").is_file());
    assert!(!ui.exists("x.txt"));
}

#[gpui_kit::test]
fn files_dropped_on_a_file_row_go_into_the_panes_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-file-row");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(1);
    ui.drop_files(&files, at);
    assert!(ui.exists("x.txt"));
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn files_dropped_on_the_other_pane_go_into_its_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-right");
    let from = ui.dir.join("a.txt");
    let right = ui.other_pane.entity_id();
    let status = ui.bounds_in(right, "pane-status").unwrap();
    let at = point(status.center().x, status.top() - px(20.));
    ui.drop_files(&[from], at);
    assert!(ui.other.join("a.txt").is_file());
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn files_over_a_folder_row_light_it_and_say_where_they_go(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-row");
    let files = ui.files_elsewhere(&["x.txt", "y.txt", "z.txt"]);
    let at = ui.on_row(0);
    ui.hover_files(&files, at);
    assert_eq!(ui.lit_for_drop(), [0]);
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "Copy 3 items to dir");
}

#[gpui_kit::test]
fn files_over_empty_space_outline_the_pane_and_say_where_they_go(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-pane");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.hover_files(&files, at);
    assert!(ui.outlined());
    assert!(ui.lit_for_drop().is_empty());
    let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(ui.drop_hint(), format!("Copy x.txt to {folder}"));
}

#[gpui_kit::test]
fn the_outline_leaves_the_path_and_the_drop_hint_readable(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-outline-under");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.hover_files(&files, at);
    let outline = ui.left_bounds("drop-outline").unwrap();
    for id in ["pane-path", "pane-drop"] {
        let text = ui.left_bounds(id).unwrap().center();
        let on_top = ui
            .cx
            .update_window(ui.window, |_, window, _| {
                let scale = window.scale_factor();
                let quads = window.painted_quads().into_iter();
                quads
                    .filter(|quad| quad.bounds.contains(&text.scale(scale)))
                    .max_by_key(|quad| quad.order)
                    .map(|quad| quad.bounds)
                    .unwrap()
                    != outline.scale(scale)
            })
            .unwrap();
        assert!(on_top, "the outline runs through {id}");
    }
}

#[gpui_kit::test]
fn files_over_a_file_row_outline_the_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-file");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(2);
    ui.hover_files(&files, at);
    assert!(ui.outlined());
    assert!(ui.lit_for_drop().is_empty());
}

#[gpui_kit::test]
fn moving_the_files_off_a_folder_row_moves_the_light(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-move");
    let files = ui.files_elsewhere(&["x.txt"]);
    let (folder, empty) = (ui.on_row(0), ui.below_rows());
    ui.hover_files(&files, folder)
        .file_drag(FileDropEvent::Pending { position: empty });
    assert!(ui.lit_for_drop().is_empty());
    assert!(ui.outlined());
    let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(ui.drop_hint(), format!("Copy x.txt to {folder}"));
}

#[gpui_kit::test]
fn files_over_the_other_pane_leave_this_one_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-other");
    let files = ui.files_elsewhere(&["x.txt"]);
    let here = ui.below_rows();
    let right = ui.other_pane.entity_id();
    let status = ui.bounds_in(right, "pane-status").unwrap();
    let there = point(status.center().x, status.top() - px(20.));
    ui.hover_files(&files, here)
        .file_drag(FileDropEvent::Pending { position: there });
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "");
    assert!(ui.bounds_in(right, "drop-outline").is_some());
}

#[gpui_kit::test]
fn files_taken_back_out_of_the_window_leave_no_trace(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-hover-exit");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(0);
    ui.hover_files(&files, at).file_drag(FileDropEvent::Exited);
    assert!(ui.lit_for_drop().is_empty());
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "");
    ui.click_at(at);
    assert!(!ui.dir.join("dir").join("x.txt").exists());
}

#[gpui_kit::test]
fn files_let_go_outside_the_panes_go_nowhere(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-outside");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    let status = ui.left_bounds("pane-status").unwrap();
    let outside = point(status.center().x, status.bottom() + px(6.));
    ui.hover_files(&files, at)
        .file_drag(FileDropEvent::Submit { position: outside });
    assert!(!ui.exists("x.txt"));
}

#[gpui_kit::test]
fn a_drop_leaves_no_trace(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-after");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(0);
    ui.drop_files(&files, at);
    assert!(ui.lit_for_drop().is_empty());
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "");
}

#[gpui_kit::test]
fn files_already_in_the_folder_are_left_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-same");
    let files = [ui.dir.join("a.txt"), ui.dir.join("b.txt")];
    let at = ui.below_rows();
    ui.hover_files(&files, at);
    let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(ui.drop_hint(), format!("Already in {folder}"));
    let before = ui.listed();
    ui.file_drag(FileDropEvent::Submit { position: at });
    assert_eq!(ui.listed(), before);
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn only_the_items_not_there_yet_count(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-some");
    let mut files = ui.files_elsewhere(&["x.txt"]);
    files.push(ui.dir.join("a.txt"));
    let at = ui.below_rows();
    ui.hover_files(&files, at);
    assert!(ui.drop_hint().starts_with("Copy x.txt to "));
}

#[gpui_kit::test]
fn a_folder_over_its_own_row_goes_to_the_folder_shown(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-own-row");
    let files = [ui.dir.join("dir")];
    let at = ui.on_row(0);
    ui.hover_files(&files, at);
    assert!(ui.lit_for_drop().is_empty());
    assert!(ui.outlined());
    assert!(ui.drop_hint().starts_with("Already in "));
}

#[gpui_kit::test]
fn a_folder_dropped_inside_itself_says_it_cant_go(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-inside");
    fs::create_dir(ui.dir.join("dir").join("sub")).unwrap();
    ui.press("enter");
    let sub = ui.listed().iter().position(|n| n == "sub").unwrap();
    let (files, at) = ([ui.dir.join("dir")], ui.on_row(sub));
    ui.drop_files(&files, at);
    assert_eq!(ui.note(), "Can't put a folder inside itself");
    assert!(!ui.dir.join("dir").join("sub").join("dir").exists());
}

#[gpui_kit::test]
fn a_drag_without_files_is_ignored(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-text");
    let at = ui.on_row(0);
    ui.hover_files(&[], at);
    assert!(ui.lit_for_drop().is_empty());
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "");
}

#[gpui_kit::test]
fn a_finished_drop_says_what_it_copied(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-note");
    let files = ui.files_elsewhere(&["x.txt", "y.txt"]);
    let at = ui.on_row(0);
    ui.drop_files(&files, at);
    let undo = if cfg!(target_os = "macos") {
        "⌘Z"
    } else {
        "Ctrl+Z"
    };
    assert_eq!(
        ui.note(),
        format!("Copied 2 items to dir \u{b7} {undo} undoes")
    );
}

#[gpui_kit::test]
fn undo_removes_what_a_drop_copied(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-undo");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert!(ui.exists("x.txt"));
    ui.press("secondary-z");
    assert!(!ui.exists("x.txt"));
    assert!(files[0].is_file());
}

#[gpui_kit::test]
fn only_the_drop_undo_would_undo_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-two");
    let (first, second) = (ui.files_elsewhere(&["x.txt"]), [ui.dir.join("a.txt")]);
    let (left, right) = (ui.below_rows(), ui.below_other_rows());
    // Both are dropped before either job runs; Ctrl+Z undoes the later one.
    let events = dropping(&first, left)
        .into_iter()
        .chain(dropping(&second, right));
    ui.file_drags(events);
    assert!(ui.exists("x.txt") && ui.other.join("a.txt").is_file());
    let (left, right) = (ui.pane.entity_id(), ui.other_pane.entity_id());
    assert!(
        ui.label_in(left, "pane-note")
            .starts_with("Copied x.txt to ")
    );
    assert!(!ui.label_in(left, "pane-note").contains("undoes"));
    assert!(ui.label_in(right, "pane-note").ends_with("undoes"));
}

#[gpui_kit::test]
fn a_drop_onto_names_already_there_leaves_them_to_decide_on(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-clash");
    fs::write(ui.dir.join("x.txt"), "keep me").unwrap();
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert_eq!(fs::read_to_string(ui.dir.join("x.txt")).unwrap(), "keep me");
    assert!(ui.shows("jobs-strip"));
    assert_eq!(ui.note(), "");
}

#[gpui_kit::test]
fn a_drop_keeps_the_cursor_and_the_marks(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-cursor");
    ui.press("down insert insert");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.on_row(0);
    ui.drop_files(&files, at);
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    assert_eq!(ui.cursor_row(), Some(3));
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn rows_dragged_to_the_other_pane_are_copied_there(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drag-across");
    ui.press("down insert insert");
    let (from, to) = (ui.on_row(1), ui.below_other_rows());
    ui.drag_mouse(from, to);
    let right = ui.other_pane.entity_id();
    let folder = ui.other.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        ui.label_in(right, "pane-drop"),
        format!("Copy 2 items to {folder}")
    );
    assert!(ui.bounds_in(right, "drop-outline").is_some());
    assert_eq!(
        ui.drop_hint(),
        "",
        "the pane they come from isn't where they go"
    );
    ui.release_mouse(to);
    assert!(ui.other.join("a.txt").is_file() && ui.other.join("b.txt").is_file());
    assert!(ui.exists("a.txt"), "the originals stay");
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn a_row_dragged_onto_a_folder_in_its_pane_is_copied_into_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drag-into");
    let (from, to) = (ui.on_row(1), ui.on_row(0));
    ui.drag_mouse(from, to);
    assert_eq!(ui.lit_for_drop(), [0]);
    assert_eq!(ui.drop_hint(), "Copy a.txt to dir");
    ui.release_mouse(to);
    assert!(ui.dir.join("dir").join("a.txt").is_file());
    assert!(ui.exists("a.txt"));
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn a_row_dragged_within_its_folder_goes_nowhere(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drag-stay");
    let (from, to) = (ui.on_row(1), ui.on_row(3));
    ui.drag_mouse(from, to);
    assert!(ui.drop_hint().starts_with("Already in "));
    let before = ui.listed();
    ui.release_mouse(to);
    assert_eq!(ui.listed(), before);
}

#[gpui_kit::test]
fn rows_dragged_out_of_an_archive_to_the_other_pane_are_extracted(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "drag-zip");
    let (from, to) = (ui.on_row(0), ui.below_other_rows());
    ui.drag_mouse(from, to);
    let right = ui.other_pane.entity_id();
    let folder = ui.other.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(
        ui.label_in(right, "pane-drop"),
        format!("Extract a.txt to {folder}")
    );
    ui.release_mouse(to);
    assert_eq!(ui.other_says("a.txt"), "a");
    let undo = if cfg!(target_os = "macos") {
        "⌘Z"
    } else {
        "Ctrl+Z"
    };
    assert_eq!(
        ui.label_in(right, "pane-note"),
        format!("Extracted a.txt to {folder} \u{b7} {undo} undoes")
    );
}

#[gpui_kit::test]
fn files_dropped_right_after_a_key_press_still_land(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "drop-after-key");
    ui.press("down");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert!(ui.exists("x.txt"));
}
