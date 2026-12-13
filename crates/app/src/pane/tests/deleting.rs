//! Deleting to the Recycle Bin/Trash and deleting for good.

use super::*;

#[gpui_kit::test]
fn delete_sends_the_cursor_file_to_the_recycle_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-cursor");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("down delete");
    assert!(!ui.exists("a.txt"));
    assert_eq!(ui.binned(), ["a.txt"]);
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_backspace_bins_and_cmd_option_backspace_asks_to_delete_for_good(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mac-del");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("down cmd-backspace");
    assert_eq!(ui.binned(), ["a.txt"]);
    ui.press("cmd-alt-backspace");
    assert!(ui.exists("b.txt"), "nothing is deleted before confirming");
    ui.press("enter");
    assert!(!ui.exists("b.txt"));
    assert_eq!(
        ui.binned(),
        ["a.txt"],
        "a permanent delete bypasses the Trash"
    );
}

#[gpui_kit::test]
fn delete_sends_every_marked_file_and_keeps_the_rest(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-marked");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("down insert down insert delete");
    assert_eq!(ui.binned(), ["a.txt", "c.txt"]);
    assert!(
        ["dir", "b.txt", "d.txt", "e.txt"]
            .iter()
            .all(|n| ui.exists(n))
    );
}

#[gpui_kit::test]
fn after_a_delete_the_cursor_is_on_the_next_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-next");
    let _bin = BinCleanup(ui.dir.clone());
    assert_eq!(ui.press("down delete").targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn shift_delete_waits_for_confirmation_then_deletes_permanently(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-perm");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("down shift-delete");
    assert!(ui.exists("a.txt"), "nothing is deleted before confirming");
    ui.press("enter");
    assert!(!ui.exists("a.txt"));
    assert!(
        ui.binned().is_empty(),
        "a permanent delete bypasses the Recycle Bin"
    );
}

#[gpui_kit::test]
fn escape_cancels_a_permanent_delete(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-cancel");
    let targets = ui.press("down shift-delete escape down").targets();
    assert!(ui.exists("a.txt"));
    assert_eq!(targets, ["b.txt"], "keys reach the file list again");
}

#[gpui_kit::test]
fn permanent_delete_removes_a_folder_with_its_contents(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "del-dir");
    ui.press("shift-delete enter");
    assert!(!ui.exists("dir"));
    assert!(ui.exists("a.txt"));
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn delete_asks_before_deleting_for_good_what_cant_go_to_the_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("del-no-bin"));
    ui.press("down delete");
    assert!(ui.exists("a.txt"), "nothing is deleted before confirming");
    assert_eq!(
        ui.prompt(),
        format!("a.txt can't go to the {BIN}. Delete for good?   Enter delete · Esc keep")
    );
    ui.press("enter");
    assert!(!ui.exists("a.txt"));
    assert_eq!(
        ui.press("secondary-z").note(),
        "Can't undo a permanent delete"
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn escape_keeps_what_cant_go_to_the_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("del-no-bin-keep"));
    ui.press("down delete");
    assert!(!ui.prompt().is_empty());
    let targets = ui.press("escape").targets();
    assert!(ui.exists("a.txt"));
    assert_eq!(targets, ["a.txt"], "the cursor stays on it");
}

#[cfg(windows)]
#[gpui_kit::test]
fn ctrl_z_brings_back_what_went_to_the_bin_after_the_rest_was_deleted_for_good(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("del-no-bin-mixed");
    huge_file(&dir.join("big.bin"));
    let mut ui = Ui::open_in(cx, dir);
    let _bin = BinCleanup(ui.dir.clone());
    // Rows: dir, a.txt, b.txt, big.bin.
    ui.press("down insert down insert delete");
    assert!(!ui.exists("a.txt"));
    assert_eq!(
        ui.prompt(),
        "big.bin can't go to the Recycle Bin. Delete for good?   Enter delete · Esc keep"
    );
    ui.press("enter");
    assert!(!ui.exists("big.bin"));
    ui.press("secondary-z");
    assert!(ui.exists("a.txt"));
    assert_eq!(ui.note(), "Undid delete of a.txt");
}
