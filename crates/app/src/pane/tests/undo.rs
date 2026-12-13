//! Undoing deletes, renames, new folders, copies and moves.

use super::*;

#[gpui_kit::test]
fn ctrl_z_brings_back_a_file_deleted_to_the_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-delete");
    let _cleanup = BinCleanup(ui.dir.clone());
    ui.press("down delete");
    assert!(!ui.exists("a.txt"));
    ui.press("secondary-z");
    assert!(ui.exists("a.txt"));
    assert!(ui.binned().is_empty(), "it left the Recycle Bin");
    assert_eq!(ui.note(), "Undid delete of a.txt");
}

#[cfg(unix)]
#[gpui_kit::test]
fn ctrl_z_brings_back_a_file_deleted_in_a_folder_opened_through_a_link(cx: &mut TestAppContext) {
    let real = sample_dir("undo-delete-linked");
    let link = real.with_file_name(format!("spud-pane-{}-link", std::process::id()));
    let _ = fs::remove_file(&link);
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // The right pane shows the real folder, so both get removed afterwards.
    let mut ui = Ui::open_pair(cx, link, real.clone());
    let _cleanup = BinCleanup(real.clone());
    ui.press("down delete");
    assert!(!real.join("a.txt").exists());
    ui.press("secondary-z");
    assert!(real.join("a.txt").exists());
    assert_eq!(ui.note(), "Undid delete of a.txt");
}

#[gpui_kit::test]
fn ctrl_z_renames_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-rename");
    ui.press("down f2").type_text("x").press("enter");
    assert!(ui.exists("x.txt"));
    ui.press("secondary-z");
    assert!(ui.exists("a.txt"));
    assert!(!ui.exists("x.txt"));
}

#[gpui_kit::test]
fn ctrl_z_removes_a_new_folder_with_the_folders_made_for_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-mkdir");
    ui.press("secondary-shift-n")
        .type_text("n1/n2")
        .press("enter");
    assert!(ui.dir.join("n1").join("n2").is_dir());
    ui.press("secondary-z");
    assert!(!ui.exists("n1"));
}

#[gpui_kit::test]
fn ctrl_z_leaves_a_new_folder_that_got_something_in_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-mkdir-used");
    ui.press("secondary-shift-n").type_text("n1").press("enter");
    fs::write(ui.dir.join("n1").join("mine.txt"), "").unwrap();
    ui.press("secondary-z");
    assert!(ui.dir.join("n1").join("mine.txt").is_file());
    assert!(ui.note().contains("left alone: n1"), "{}", ui.note());
}

#[gpui_kit::test]
fn ctrl_z_bins_the_copies_and_nothing_else(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-copy");
    fs::write(ui.other.join("z.txt"), "theirs").unwrap();
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("insert insert alt-c enter").press("secondary-z");
    assert!(!ui.other.join("a.txt").exists());
    assert!(!ui.other.join("dir").exists());
    assert_eq!(ui.other_says("z.txt"), "theirs");
    assert!(ui.exists("a.txt"), "the original stays");
    assert_eq!(
        binned_names(&ui.other),
        ["a.txt", "dir"],
        "a copied folder goes as one item"
    );
}

#[gpui_kit::test]
fn ctrl_z_leaves_a_copy_changed_since(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-copy-changed");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down insert insert alt-c enter");
    let tomorrow = std::time::SystemTime::now() + Duration::from_secs(86_400);
    set_modified(&ui.other.join("a.txt"), tomorrow);
    ui.press("secondary-z");
    assert!(ui.other.join("a.txt").exists(), "edited since, so kept");
    assert!(!ui.other.join("b.txt").exists());
    let note = ui.note();
    assert!(
        note.ends_with("1 changed since, left alone: a.txt"),
        "{note}"
    );
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn ctrl_z_deletes_for_good_a_copy_that_cant_go_to_the_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("undo-copy-no-bin"));
    ui.press("down alt-c enter").press("secondary-z");
    assert!(!ui.other.join("a.txt").exists());
    assert!(ui.exists("a.txt"), "the original stays");
    assert!(ui.note().starts_with("Undid copy of a.txt"));
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn ctrl_z_keeps_a_copy_that_cant_go_to_the_bin_once_its_original_is_gone(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("undo-copy-no-bin-orphan"));
    ui.press("down alt-c enter");
    fs::remove_file(ui.dir.join("a.txt")).unwrap();
    ui.press("secondary-z");
    assert!(ui.other.join("a.txt").exists(), "it's the only one left");
    let note = ui.note();
    assert!(note.ends_with("left alone: a.txt"), "{note}");
}

#[gpui_kit::test]
fn ctrl_z_moves_a_merged_folder_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-move-merge");
    fs::create_dir(ui.other.join("dir")).unwrap();
    fs::write(ui.other.join("dir").join("theirs.txt"), "").unwrap();
    ui.press("alt-m enter");
    assert!(!ui.exists("dir"));
    ui.press("secondary-z");
    assert!(ui.dir.join("dir").join("inner.txt").is_file());
    assert!(!ui.other.join("dir").join("inner.txt").exists());
    assert!(ui.other.join("dir").join("theirs.txt").is_file());
}

#[gpui_kit::test]
fn ctrl_z_after_an_overwrite_brings_the_old_file_back(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "undo-overwrite");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down alt-c tab tab enter");
    assert_eq!(ui.other_says("a.txt"), "new");
    ui.press("secondary-z");
    assert_eq!(ui.other_says("a.txt"), "old file");
}

#[gpui_kit::test]
fn ctrl_z_removes_the_folders_a_copy_made(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-copy-mkdir");
    // A name of its own, as the Recycle Bin cleanup goes by the folder's name.
    let deep = format!("spud-{}-deep", std::process::id());
    let _cleanup = BinCleanup(ui.other.join("new").join(&deep));
    let to = ui.other_folder(&["new", &deep]);
    ui.press("down alt-c secondary-a")
        .type_text(&to)
        .press("enter");
    assert!(ui.other.join("new").join(&deep).join("a.txt").is_file());
    ui.press("secondary-z");
    assert!(!ui.other.join("new").exists());
}

#[gpui_kit::test]
fn a_second_ctrl_z_has_nothing_to_undo(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-twice");
    ui.press("down f2").type_text("x").press("enter");
    ui.press("secondary-z").press("secondary-z");
    assert_eq!(ui.note(), "Nothing to undo");
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn ctrl_z_cant_undo_a_permanent_delete(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-perm");
    let _cleanup = BinCleanup(ui.dir.clone());
    ui.press("down delete")
        .press("shift-delete enter")
        .press("secondary-z");
    assert_eq!(ui.note(), "Can't undo a permanent delete");
    assert!(!ui.exists("a.txt"), "the delete before it stays done");
}

#[gpui_kit::test]
fn ctrl_z_waits_for_a_running_copy(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-running");
    ui.press_now("down alt-c enter secondary-z");
    assert_eq!(ui.note(), "The last operation is still running");
    ui.wait();
    assert!(ui.other.join("a.txt").is_file(), "the copy wasn't undone");
}

#[gpui_kit::test]
fn ctrl_z_in_a_text_field_undoes_typing_not_files(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "undo-in-field");
    let _cleanup = BinCleanup(ui.dir.clone());
    ui.press("down delete");
    ui.press("f2").type_text("x").press("secondary-z escape");
    assert!(!ui.exists("a.txt"), "the delete wasn't undone");
}
