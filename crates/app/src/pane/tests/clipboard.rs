//! Copying, cutting and pasting files, within spud and with other apps.

use super::*;

/// The key that copies full paths here.
const COPY_PATHS: &str = if cfg!(target_os = "macos") {
    "cmd-alt-c"
} else {
    "ctrl-shift-c"
};

#[gpui_kit::test]
fn copy_then_paste_in_the_other_pane_copies(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-copy");
    ui.press("down secondary-c");
    assert_eq!(ui.note(), "Copied a.txt");
    ui.press("tab secondary-v");
    assert!(ui.exists("a.txt"));
    assert!(ui.other.join("a.txt").is_file());
}

#[cfg(unix)]
#[gpui_kit::test]
fn a_cut_link_is_moved_as_a_link(cx: &mut TestAppContext) {
    let dir = sample_dir("clip-link");
    std::os::unix::fs::symlink(dir.join("a.txt"), dir.join("link")).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("l secondary-x tab secondary-v");
    assert!(ui.other.join("link").is_symlink());
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn cut_dims_the_rows_and_pasting_elsewhere_moves_them(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-cut");
    ui.press("down insert insert secondary-x");
    assert_eq!(ui.cut_rows(), ["a.txt", "b.txt"]);
    let key = if cfg!(target_os = "macos") {
        "⌘V"
    } else {
        "Ctrl+V"
    };
    assert_eq!(
        ui.note(),
        format!("Cut 2 items · {key} in another folder moves them")
    );
    ui.press("tab secondary-v");
    assert!(!ui.exists("a.txt") && !ui.exists("b.txt"));
    assert!(ui.other.join("a.txt").is_file() && ui.other.join("b.txt").is_file());
    assert!(ui.cut_rows().is_empty());
    assert_eq!(ui.clipboard(), Held::Nothing);
}

#[gpui_kit::test]
fn ctrl_c_inside_an_archive_then_ctrl_v_outside_extracts(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "clip-zip");
    ui.set_clipboard(Held::Text("copied before".into()));
    ui.press("secondary-c");
    assert_eq!(ui.note(), "Copied a.txt");
    assert_eq!(ui.clipboard(), Held::Nothing);
    ui.press("tab secondary-v");
    assert_eq!(ui.other_says("a.txt"), "a");
}

#[gpui_kit::test]
fn files_copied_in_another_app_after_win_over_archive_items(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "clip-zip-theirs");
    ui.press("secondary-c");
    let theirs = ui.dir.join("x.txt");
    fs::write(&theirs, "x").unwrap();
    ui.set_clipboard(Held::Files(vec![theirs], false));
    ui.press("tab secondary-v");
    assert_eq!(ui.other_says("x.txt"), "x");
    assert!(!ui.other.join("a.txt").exists());
}

#[gpui_kit::test]
fn text_copied_after_items_inside_an_archive_wins(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "clip-zip-text");
    ui.press("secondary-c");
    ui.set_clipboard(Held::Text("copied in another app".into()));
    ui.press("tab secondary-v");
    let right = ui.other_pane.entity_id();
    assert_eq!(
        ui.label_in(right, "pane-note"),
        "Nothing to paste: the clipboard holds no files"
    );
    assert!(!ui.other.join("a.txt").exists());
}

#[gpui_kit::test]
fn items_copied_inside_an_archive_survive_switching_apps(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "clip-zip-switch");
    ui.press("secondary-c").switch_away_and_back();
    ui.press("tab secondary-v");
    assert_eq!(ui.other_says("a.txt"), "a");
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_option_v_with_items_copied_inside_an_archive_says_it_cant_change_it(
    cx: &mut TestAppContext,
) {
    let mut ui = inside_photos(cx, "clip-zip-move-here");
    ui.press("secondary-c tab cmd-alt-v");
    let right = ui.other_pane.entity_id();
    assert_eq!(
        ui.label_in(right, "pane-note"),
        "photos.zip can't be changed; extract first"
    );
    assert!(!ui.other.join("a.txt").exists());
}

#[gpui_kit::test]
fn pasting_a_copy_in_its_own_folder_numbers_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-dup");
    ui.press("down secondary-c secondary-v");
    assert!(ui.exists("a (2).txt"));
    ui.press("secondary-v");
    assert!(ui.exists("a (3).txt"));
}

#[gpui_kit::test]
fn pasting_a_cut_in_its_own_folder_leaves_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-cut-here");
    ui.press("down secondary-x secondary-v");
    assert!(ui.exists("a.txt"));
    assert!(!ui.exists("a (2).txt"));
    assert!(ui.cut_rows().is_empty());
}

#[gpui_kit::test]
fn a_copy_pasted_into_its_folder_spelled_differently_gets_a_number(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-spelling");
    let roundabout = ui.dir.join("dir").join("..").join("a.txt");
    ui.set_clipboard(Held::Files(vec![roundabout], false));
    ui.press("secondary-v");
    assert!(ui.exists("a (2).txt"));
}

#[gpui_kit::test]
fn files_another_app_cut_are_moved(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-their-cut");
    ui.set_clipboard(Held::Files(vec![ui.dir.join("a.txt")], true));
    ui.press("tab secondary-v");
    assert!(!ui.exists("a.txt"));
    assert!(ui.other.join("a.txt").is_file());
}

#[gpui_kit::test]
fn files_copied_from_two_folders_are_pasted_folder_by_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-their-copy");
    // Pasted where one of them is: that one gets a number, the other its own name.
    let files = vec![ui.dir.join("dir").join("inner.txt"), ui.dir.join("a.txt")];
    ui.set_clipboard(Held::Files(files, false));
    ui.press("secondary-v");
    assert!(ui.exists("inner.txt") && ui.exists("a (2).txt"));
    assert!(ui.dir.join("dir").join("inner.txt").is_file());
}

#[gpui_kit::test]
fn a_pasted_clash_waits_in_the_conflict_list(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "clip-clash");
    ui.press("down secondary-c tab secondary-v")
        .press("secondary-j");
    assert!(ui.conflict(0).is_some());
    assert_eq!(ui.other_says("a.txt"), "old file");
}

#[gpui_kit::test]
fn pasting_without_files_on_the_clipboard_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-none");
    ui.set_clipboard(Held::Text("hello".into()));
    ui.press("secondary-v");
    assert_eq!(ui.note(), "Nothing to paste: the clipboard holds no files");
    assert_eq!(ui.names_on_disk().len(), 6);
}

#[gpui_kit::test]
fn cut_rows_brighten_once_the_clipboard_holds_something_else(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-changed");
    ui.press("down secondary-x");
    ui.set_clipboard(Held::Text("copied in another app".into()));
    ui.switch_away_and_back();
    assert!(ui.cut_rows().is_empty());
    ui.press("tab secondary-v");
    assert!(ui.exists("a.txt"), "nothing moved");
}

#[gpui_kit::test]
fn cut_rows_stay_dim_after_switching_apps_when_the_clipboard_is_unchanged(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-unchanged");
    ui.press("down secondary-x").switch_away_and_back();
    assert_eq!(ui.cut_rows(), ["a.txt"]);
}

#[gpui_kit::test]
fn copying_paths_puts_full_paths_one_per_line(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-paths");
    ui.press(&format!("down insert insert {COPY_PATHS}"));
    let line = if cfg!(windows) { "\r\n" } else { "\n" };
    let paths = [ui.dir.join("a.txt"), ui.dir.join("b.txt")].map(|p| p.display().to_string());
    assert_eq!(ui.clipboard(), Held::Text(paths.join(line)));
    assert_eq!(ui.note(), "Copied 2 paths");
}

#[gpui_kit::test]
fn clipboard_keys_in_a_name_field_stay_in_the_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-field");
    let held = Held::Files(vec![ui.dir.join("b.txt")], false);
    ui.set_clipboard(held.clone());
    let move_here = if cfg!(target_os = "macos") {
        "cmd-alt-v"
    } else {
        ""
    };
    ui.press(&format!(
        "down f2 {COPY_PATHS} secondary-v {move_here} escape"
    ));
    assert_eq!(ui.clipboard(), held);
    assert!(!ui.exists("b (2).txt"));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_option_v_moves_what_was_copied(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "clip-move-here");
    ui.press("down secondary-c tab cmd-alt-v");
    assert!(!ui.exists("a.txt"));
    assert!(ui.other.join("a.txt").is_file());
}
