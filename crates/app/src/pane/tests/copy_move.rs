//! Copying and moving to the other pane, and the jobs drawer that runs them.

use super::*;

#[gpui_kit::test]
fn alt_c_copies_the_cursor_file_to_the_other_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy");
    ui.press("down alt-c enter");
    assert!(ui.exists("a.txt"));
    assert!(ui.other.join("a.txt").is_file());
}

#[gpui_kit::test]
fn the_other_pane_shows_what_was_copied_into_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-refresh");
    ui.press("down alt-c enter");
    assert_eq!(ui.other_targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn alt_c_copies_every_marked_item_with_folder_contents(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-marked");
    ui.press("insert insert alt-c enter");
    assert!(ui.other.join("dir").join("inner.txt").is_file());
    assert!(ui.other.join("a.txt").is_file());
    assert!(!ui.other.join("b.txt").exists());
}

#[gpui_kit::test]
fn typing_a_name_copies_under_that_name(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-name");
    ui.press("down alt-c").type_text("x.txt").press("enter");
    assert!(ui.other.join("x.txt").is_file());
    assert!(!ui.other.join("a.txt").exists());
}

#[gpui_kit::test]
fn a_missing_destination_folder_is_created(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-mkdir");
    let to = ui.other_folder(&["new", "deep"]);
    ui.press("down alt-c secondary-a").type_text(&to);
    assert!(ui.shows_note(), "the bar says the folder will be created");
    ui.press("enter");
    assert!(ui.other.join("new").join("deep").join("a.txt").is_file());
}

#[gpui_kit::test]
fn a_copy_never_replaces_an_existing_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-skip");
    fs::write(ui.other.join("a.txt"), "keep me").unwrap();
    ui.press("down alt-c enter");
    let kept = fs::read_to_string(ui.other.join("a.txt")).unwrap();
    assert_eq!(kept, "keep me");
}

#[gpui_kit::test]
fn copied_items_are_unmarked_and_skipped_ones_stay_marked(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-marks");
    fs::write(ui.other.join("b.txt"), "").unwrap();
    let targets = ui.press("down insert insert alt-c enter").targets();
    assert_eq!(targets, ["b.txt"]);
}

#[gpui_kit::test]
fn copying_into_the_same_folder_needs_a_new_name(cx: &mut TestAppContext) {
    let dir = sample_dir("copy-dup");
    let mut ui = Ui::open_pair(cx, dir.clone(), dir);
    ui.press("down alt-c");
    assert!(ui.shows_problem());
    ui.press("enter").type_text("a copy.txt").press("enter");
    assert!(ui.exists("a.txt"));
    assert!(ui.exists("a copy.txt"));
}

#[gpui_kit::test]
fn a_folder_cannot_be_copied_into_itself(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "copy-self");
    let inside = format!(
        "{}{sep}inside{sep}",
        ui.dir.join("dir").display(),
        sep = std::path::MAIN_SEPARATOR
    );
    ui.press("alt-c secondary-a").type_text(&inside);
    assert!(ui.shows_problem());
    ui.press("enter");
    assert!(!ui.dir.join("dir").join("inside").exists());
}

#[gpui_kit::test]
fn alt_m_moves_the_marked_files(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "move");
    ui.press("down insert insert alt-m enter");
    assert!(!ui.exists("a.txt"));
    assert!(!ui.exists("b.txt"));
    assert!(ui.other.join("a.txt").is_file());
    assert!(ui.other.join("b.txt").is_file());
}

#[gpui_kit::test]
fn moving_a_folder_onto_an_existing_one_merges_them(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "move-merge");
    fs::create_dir(ui.other.join("dir")).unwrap();
    fs::write(ui.other.join("dir").join("theirs.txt"), "").unwrap();
    ui.press("alt-m enter");
    assert!(!ui.exists("dir"));
    assert!(ui.other.join("dir").join("inner.txt").is_file());
    assert!(ui.other.join("dir").join("theirs.txt").is_file());
}

#[gpui_kit::test]
fn a_move_never_replaces_an_existing_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "move-skip");
    fs::write(ui.other.join("a.txt"), "keep me").unwrap();
    ui.press("down alt-m enter");
    assert!(ui.exists("a.txt"), "the skipped file stays where it was");
    let kept = fs::read_to_string(ui.other.join("a.txt")).unwrap();
    assert_eq!(kept, "keep me");
}

#[gpui_kit::test]
fn a_finished_copy_leaves_no_job_behind(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-clean");
    ui.press("down alt-c enter");
    assert!(ui.other.join("a.txt").is_file());
    assert!(!ui.shows("jobs-strip"));
    let to = ui.other.display().to_string();
    assert_eq!(ui.label_of("job-said"), format!("copy a.txt to {to}: done"));
}

#[gpui_kit::test]
fn a_job_with_conflicts_stays_until_dismissed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-problem");
    fs::write(ui.other.join("a.txt"), "").unwrap();
    ui.press("down alt-c enter");
    assert!(ui.shows("jobs-strip"));
    let to = ui.other.display().to_string();
    assert_eq!(
        ui.label_of("job-said"),
        format!("copy a.txt to {to}: 1 conflict")
    );
    ui.press("secondary-j delete");
    assert!(!ui.shows("jobs-strip"));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_backspace_in_the_jobs_drawer_cancels_or_dismisses(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mac-job-dismiss");
    fs::write(ui.other.join("a.txt"), "").unwrap();
    ui.press("down alt-c enter");
    ui.press("cmd-j cmd-backspace");
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn jobs_on_one_disk_run_one_after_another(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-queue");
    ui.press_now("down alt-c enter down alt-c enter secondary-j");
    assert!(!ui.job(0).contains("waiting"), "{}", ui.job(0));
    assert!(ui.job(1).contains("waiting for the disk"), "{}", ui.job(1));
    ui.wait();
    assert!(ui.other.join("a.txt").is_file());
    assert!(ui.other.join("b.txt").is_file());
}

#[gpui_kit::test]
fn cancelling_a_waiting_job_copies_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-cancel");
    ui.press_now("down alt-c enter down alt-c enter secondary-j down delete")
        .wait();
    assert!(ui.other.join("a.txt").is_file());
    assert!(!ui.other.join("b.txt").exists());
}

#[gpui_kit::test]
fn a_paused_job_waits_until_resumed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-pause");
    ui.press_now("down alt-c enter down alt-c enter secondary-j down space")
        .wait();
    assert!(ui.other.join("a.txt").is_file());
    assert!(!ui.other.join("b.txt").exists(), "paused");
    ui.press("space");
    assert!(ui.other.join("b.txt").is_file(), "resumed");
}

#[gpui_kit::test]
fn escape_closes_the_jobs_drawer_and_returns_to_the_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-escape");
    let targets = ui.press("secondary-j escape down").targets();
    assert!(!ui.shows("jobs-drawer"));
    assert_eq!(targets, ["a.txt"]);
}

#[gpui_kit::test]
fn closing_the_window_during_a_job_asks_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-close-stay");
    ui.press_now("down alt-c enter");
    assert!(!ui.close_window(), "the window stays while asking");
    assert!(ui.shows("quit-prompt"));
    ui.press("escape");
    assert!(!ui.shows("quit-prompt"));
    assert!(ui.other.join("a.txt").is_file(), "the job carried on");
}

#[gpui_kit::test]
fn closing_the_window_during_a_job_closes_what_hides_the_question(cx: &mut TestAppContext) {
    for (screen, keys) in [
        ("viewer", "space"),
        ("settings", "secondary-,"),
        ("rename-list", "insert insert f2"),
    ] {
        let mut ui = Ui::open(cx, &format!("job-close-{screen}"));
        ui.press_now("down alt-c enter").press_now(keys);
        assert!(ui.shows(screen));
        assert!(!ui.close_window(), "{screen}");
        assert!(ui.shows("quit-prompt"), "{screen}");
        assert!(!ui.shows(screen));
        ui.press_now("escape");
        assert!(!ui.shows("quit-prompt"), "{screen}");
        // The copy unmarks its item once it's done.
        let targets = ui.wait().press("secondary-a").targets();
        assert_eq!(targets.len(), 6, "{screen}: the pane has the keys");
    }
}

#[gpui_kit::test]
fn quitting_during_a_job_cancels_it_and_closes(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-close-quit");
    ui.press_now("down alt-c enter");
    ui.close_window();
    ui.press("enter");
    assert!(!ui.other.join("a.txt").exists());
    assert!(ui.cx.update(|cx| cx.windows().is_empty()));
}

#[cfg(not(windows))]
#[gpui_kit::test]
fn the_quit_key_asks_first_while_a_job_runs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "job-quit-key");
    ui.press_now("down alt-c enter").press_now("secondary-q");
    assert!(ui.shows("quit-prompt"));
    ui.press_now("escape");
    ui.wait().press("secondary-q");
    assert!(ui.cx.update(|cx| cx.windows().is_empty()));
}

#[gpui_kit::test]
fn the_bars_show_the_name_at_the_end_of_a_long_path(cx: &mut TestAppContext) {
    let long = "a-folder-name-long-enough-to-push-what-follows-out-of-the-field";
    let mut ui = Ui::open(cx, long);
    for (keys, name) in [
        ("alt-c", "dir"),
        ("alt-m", "dir"),
        ("alt-p", "dir.zip"),
        ("alt-p tab", "dir.tar.gz"),
    ] {
        ui.press(keys);
        let (shown, field) = ui.bar_name_bounds(name);
        assert!(
            field.left() <= shown.left() && shown.right() <= field.right(),
            "{keys}: {name} at {shown:?} in {field:?}"
        );
        ui.press("escape");
    }
}

#[gpui_kit::test]
fn a_bars_message_takes_no_room_from_its_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(
        cx,
        "bar-message-with-a-folder-name-longer-than-half-the-window-is",
    );
    ui.press("alt-p");
    let (_, alone) = ui.bar_name_bounds("dir.zip");
    ui.press("escape");
    fs::write(ui.other.join("dir.zip"), "old").unwrap();
    ui.press("alt-p");
    let problem = ui.left_bounds("name-problem").unwrap();
    let setting = ui.left_bounds("pane-format").unwrap();
    assert_eq!(ui.bar_name_bounds("dir.zip").1, alone);
    assert!(
        problem.right() <= setting.left(),
        "{problem:?} over {setting:?}"
    );
    // A note too long for the pane.
    let typed = Path::new(&"new".repeat(40)).join("x").display().to_string();
    ui.press("escape").press("alt-c").type_text(&typed);
    let note = ui.left_bounds("field-note").unwrap();
    let setting = ui.left_bounds("pane-on-clash").unwrap();
    assert!(note.right() <= setting.left(), "{note:?} over {setting:?}");
}

#[gpui_kit::test]
fn a_bars_path_keeps_its_room_beside_a_long_name(cx: &mut TestAppContext) {
    let name = "Minutes of the general meeting of the house owners";
    let dir = sample_dir("bar-long-name");
    fs::create_dir(dir.join(name)).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.resize(860.).press("down alt-c");
    assert_eq!(ui.label_of("pane-transfer"), format!("Copy {name} to"));
    for _ in 0..5 {
        let setting = ui.label_of("pane-on-clash");
        let (_, field) = ui.bar_name_bounds(name);
        assert!(field.size.width > px(100.), "{setting}: {field:?}");
        ui.press("tab");
    }
}
