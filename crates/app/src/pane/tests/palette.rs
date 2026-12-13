//! The command palette.

use super::*;

#[gpui_kit::test]
fn the_palette_runs_the_command_typed_where_focus_was(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "palette-run");
    ui.press("secondary-shift-p").type_text("nf");
    let first = ui.command(0).unwrap_or_default();
    assert!(first.starts_with("New folder"), "{first}");
    ui.press("enter").type_text("made").press("enter");
    assert!(ui.dir.join("made").is_dir());
}

#[gpui_kit::test]
fn the_palette_shows_each_command_with_its_key(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "palette-keys");
    ui.press("secondary-shift-p").type_text("delete perm");
    assert_eq!(
        ui.command(0).as_deref(),
        Some(if cfg!(target_os = "macos") {
            "Delete permanently ⌥⌘⌫"
        } else {
            "Delete permanently Shift+Delete"
        })
    );
}

#[gpui_kit::test]
fn the_palette_lists_the_last_command_run_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "palette-recent");
    ui.press("secondary-shift-p")
        .type_text("mark all")
        .press("enter");
    assert_eq!(ui.targets().len(), 6, "Mark all ran");
    ui.press("secondary-shift-p");
    let first = ui.command(0).unwrap_or_default();
    assert!(first.starts_with("Mark all"), "{first}");
}

#[gpui_kit::test]
fn the_palette_offers_the_conflict_keys_only_in_the_jobs_drawer(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "palette-jobs");
    ui.press("secondary-shift-p").type_text("keep both");
    assert_eq!(ui.command(0), None, "not from the file list");
    ui.press("escape escape down alt-c enter")
        .press("secondary-j secondary-shift-p")
        .type_text("keep both");
    let first = ui.command(0).unwrap_or_default();
    assert!(first.starts_with("Keep both"), "{first}");
    ui.press("enter");
    assert_eq!(ui.other_says("a (2).txt"), "new");
}

#[gpui_kit::test]
fn escape_closes_the_palette_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "palette-escape");
    let targets = ui.press("secondary-shift-p escape down").targets();
    assert_eq!(ui.command(0), None);
    assert_eq!(targets, ["a.txt"]);
}
