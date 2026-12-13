//! Names already taken at the destination: the conflict list, and the copy
//! bar's choice of what happens on a clash.

use super::*;

#[gpui_kit::test]
fn a_clash_is_listed_once_everything_else_is_copied(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-list");
    ui.press("down insert insert alt-c enter secondary-j");
    assert!(ui.other.join("b.txt").is_file(), "the rest was copied");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(row.starts_with("a.txt: new 3 B "), "{row}");
    assert!(row.contains(", existing 8 B "), "{row}");
    assert_eq!(ui.other_says("a.txt"), "old file");
}

#[gpui_kit::test]
fn o_overwrites_a_conflict_and_bins_the_old_file(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-overwrite");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down alt-c enter").press("secondary-j o");
    assert_eq!(ui.other_says("a.txt"), "new");
    assert_eq!(binned_names(&ui.other), ["a.txt"]);
    assert_eq!(
        fs::read_dir(&ui.other).unwrap().count(),
        1,
        "no temp file left"
    );
    assert!(!ui.shows("jobs-strip"), "nothing left to decide");
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn an_old_file_that_cant_go_to_the_bin_is_replaced_for_good_after_a_second_o(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open_in(cx, without_bin("conflict-no-bin"));
    fs::write(ui.dir.join("a.txt"), "new").unwrap();
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui.press("down alt-c enter").press("secondary-j o");
    assert_eq!(ui.other_says("a.txt"), "old file");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(
        row.ends_with(&format!("(no {BIN}: o deletes the old one for good)")),
        "{row}"
    );
    ui.press("o");
    assert_eq!(ui.other_says("a.txt"), "new");
    assert_eq!(
        fs::read_dir(&ui.other).unwrap().count(),
        1,
        "no temp file left"
    );
    assert!(!ui.shows("jobs-strip"), "nothing left to decide");
}

#[gpui_kit::test]
fn k_keeps_both_with_a_numbered_name(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-keep");
    // The drawer opens while the job runs; the cursor drops into the list when it appears.
    ui.press_now("down alt-c enter secondary-j")
        .wait()
        .press("k");
    assert_eq!(ui.other_says("a.txt"), "old file");
    assert_eq!(ui.other_says("a (2).txt"), "new");
}

#[gpui_kit::test]
fn s_skips_a_conflict_and_the_job_goes_away(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-skip");
    ui.press("down alt-c enter").press("secondary-j s");
    assert_eq!(ui.other_says("a.txt"), "old file");
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn down_moves_to_the_next_conflict(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-down");
    fs::write(ui.other.join("b.txt"), "old file").unwrap();
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down insert insert alt-c enter")
        .press("secondary-j down o");
    assert_eq!(ui.other_says("b.txt"), "", "b.txt was overwritten");
    assert_eq!(ui.other_says("a.txt"), "old file");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(row.starts_with("a.txt"), "a.txt is still listed: {row}");
    assert_eq!(ui.conflict(1), None);
}

#[gpui_kit::test]
fn shift_o_overwrites_every_conflict(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-all");
    fs::write(ui.other.join("b.txt"), "old file").unwrap();
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down insert insert alt-c enter")
        .press("secondary-j shift-o");
    assert_eq!(ui.other_says("a.txt"), "new");
    assert_eq!(ui.other_says("b.txt"), "");
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn shift_u_overwrites_only_files_older_than_the_incoming_ones(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "conflict-older");
    fs::write(ui.other.join("b.txt"), "old file").unwrap();
    let year_2000 = std::time::UNIX_EPOCH + Duration::from_secs(946_684_800);
    let tomorrow = std::time::SystemTime::now() + Duration::from_secs(86_400);
    set_modified(&ui.other.join("a.txt"), year_2000);
    set_modified(&ui.other.join("b.txt"), tomorrow);
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down insert insert alt-c enter")
        .press("secondary-j shift-u");
    assert_eq!(ui.other_says("a.txt"), "new");
    assert_eq!(ui.other_says("b.txt"), "old file");
    assert!(!ui.shows("jobs-strip"), "what's left alone isn't a problem");
}

#[gpui_kit::test]
fn settling_a_conflict_in_a_moved_folder_removes_the_emptied_folder(cx: &mut TestAppContext) {
    // A name of its own, as the Recycle Bin cleanup goes by the folder's name.
    let name = format!("spud-{}-moved", std::process::id());
    let dir = sample_dir("conflict-move-folder");
    fs::create_dir(dir.join(&name)).unwrap();
    fs::write(dir.join(&name).join("x.txt"), "new").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    let to = ui.other.join(&name);
    fs::create_dir(&to).unwrap();
    fs::write(to.join("x.txt"), "old file").unwrap();
    let _cleanup = BinCleanup(to.clone());
    ui.press("down alt-m enter").press("secondary-j o");
    assert_eq!(fs::read_to_string(to.join("x.txt")).unwrap(), "new");
    assert!(!ui.exists(&name), "the emptied folder is gone");
    assert!(ui.dir.is_dir(), "the pane's own folder stays");
}

#[gpui_kit::test]
fn tab_in_the_copy_bar_picks_what_happens_on_a_clash(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "policy-overwrite");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("down alt-c tab tab enter");
    assert_eq!(ui.other_says("a.txt"), "new", "ask, skip, then overwrite");
    assert!(!ui.shows("jobs-strip"), "no conflict list");
}

#[gpui_kit::test]
fn shift_tab_steps_the_clash_policy_back(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "policy-back");
    ui.press("down alt-c shift-tab enter");
    assert_eq!(ui.other_says("a.txt"), "old file");
    assert_eq!(
        ui.other_says("a (2).txt"),
        "new",
        "ask wraps back to keep both"
    );
}

#[gpui_kit::test]
fn the_skip_policy_leaves_clashes_without_a_list(cx: &mut TestAppContext) {
    let mut ui = clash(cx, "policy-skip");
    ui.press("down alt-c tab enter");
    assert_eq!(ui.other_says("a.txt"), "old file");
    assert!(!ui.shows("jobs-strip"));
}
