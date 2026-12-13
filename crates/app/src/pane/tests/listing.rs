//! What a pane lists and how it follows changes on disk: rows, the status line,
//! other apps' changes, listing again.

use super::*;

#[gpui_kit::test]
fn the_status_line_sums_up_the_folder_or_the_marks_and_says_where_the_cursor_is(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("status");
    fs::write(dir.join("a.txt"), vec![0; 2048]).unwrap();
    fs::write(dir.join("b.txt"), vec![0; 1024]).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    assert_eq!(ui.left("pane-summary"), "6 items · 3.0k");
    assert_eq!(ui.left("pane-position"), "1 / 6");
    ui.press("down");
    assert_eq!(ui.left("pane-position"), "2 / 6");
    ui.press("insert");
    assert_eq!(ui.left("pane-summary"), "1 marked · 2.0k");
    assert_eq!(ui.left("pane-position"), "3 / 6");
}

#[gpui_kit::test]
fn the_status_line_shows_the_free_space_of_the_folders_drive(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "free-space");
    // Other programs change the free space meanwhile, so either side of the render will do.
    let read = |ui: &Ui| {
        let space = spud_core::drives::space(&ui.dir).unwrap();
        format!("{} free", format_size(space.free))
    };
    let before = read(&ui);
    let shown = ui.left("pane-free");
    let after = read(&ui);
    assert!(
        shown == before || shown == after,
        "{shown:?}, read as {before:?} and {after:?}"
    );
}

#[gpui_kit::test]
fn a_row_shows_its_size_and_when_it_was_modified_and_a_folder_shows_no_size(
    cx: &mut TestAppContext,
) {
    let dir = sample_dir("modified");
    let then = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::write(dir.join("a.txt"), "12345").unwrap();
    let file = fs::File::options().write(true).open(dir.join("a.txt"));
    file.unwrap().set_modified(then).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    assert_eq!(ui.left(("size", 0usize)), "");
    assert_eq!(ui.left(("size", 1usize)), "5");
    assert_eq!(ui.left(("modified", 1usize)), format_modified(then));
}

#[gpui_kit::test]
fn a_file_another_app_adds_shows_up(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "watch-add");
    ui.watching();
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    assert!(ui.until(|ui| ui.left("pane-summary").starts_with("7 items")));
}

#[gpui_kit::test]
fn a_file_another_app_adds_shows_up_within_two_seconds(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "watch-soon");
    ui.watching();
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    let soon = Duration::from_secs(2);
    assert!(ui.until_within(soon, |ui| ui.left("pane-summary").starts_with("7 items")));
}

#[gpui_kit::test]
fn a_file_another_app_writes_to_shows_its_new_size_within_a_second(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "watch-grow");
    ui.watching();
    fs::write(ui.dir.join("a.txt"), "12345").unwrap();
    let soon = Duration::from_secs(1);
    assert!(ui.until_within(soon, |ui| ui.left(("size", 1usize)) == "5"));
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_file_another_app_adds_to_a_share_shows_up_within_two_seconds(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("share-soon"));
    ui.watching();
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    let soon = Duration::from_secs(2);
    assert!(ui.until_within(soon, |ui| ui.left("pane-summary").starts_with("7 items")));
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_file_another_app_writes_to_on_a_share_shows_its_new_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, without_bin("share-grow"));
    ui.watching();
    fs::write(ui.dir.join("a.txt"), "12345").unwrap();
    assert!(ui.until(|ui| ui.left(("size", 1usize)) == "5"));
}

#[gpui_kit::test]
fn when_another_app_removes_an_item_the_cursor_and_marks_stay_on_theirs(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "watch-remove");
    ui.press("down insert");
    assert_eq!(ui.left("pane-position"), "3 / 6");
    ui.watching();
    fs::remove_dir_all(ui.dir.join("dir")).unwrap();
    assert!(ui.until(|ui| ui.left("pane-position") == "2 / 5"));
    assert_eq!(ui.targets(), ["a.txt"]);
    assert_eq!(ui.press("escape").targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn a_change_keeps_the_name_being_typed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "watch-find");
    ui.watching().press("c");
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    assert!(ui.until(|ui| ui.left("pane-summary").starts_with("7 items")));
    assert_eq!(ui.left("pane-find"), "find: c");
}

#[gpui_kit::test]
fn a_removed_folder_sends_the_pane_up_to_its_parent(cx: &mut TestAppContext) {
    let root = sample_dir("watch-gone");
    // Empty, so nothing inside it goes first and gives the change away.
    fs::remove_file(root.join("dir").join("inner.txt")).unwrap();
    let mut ui = Ui::open_in(cx, root.join("dir"));
    ui.watching();
    fs::remove_dir(root.join("dir")).unwrap();
    assert!(ui.until(|ui| ui.left("pane-path") == root.display().to_string()));
    assert_eq!(ui.note(), "dir was removed");
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[cfg(windows)]
#[gpui_kit::test]
fn a_drive_that_vanishes_sends_the_pane_home_within_two_seconds(cx: &mut TestAppContext) {
    let root = sample_dir("watch-vanish");
    let drives = spud_core::drives::list();
    let free = ('G'..='X').find(|&l| drives.iter().all(|v| v.letter != Some(l)));
    let drive = format!("{}:", free.expect("a free drive letter"));
    let subst = |args: &[&str]| {
        let done = std::process::Command::new("subst").args(args).status();
        assert!(done.unwrap().success(), "subst {args:?}");
    };
    subst(&[&drive, root.to_str().unwrap()]);
    let mut ui = Ui::open_in(cx, PathBuf::from(format!("{drive}/dir")));
    ui.watching();
    // The folder behind the letter stays, so its watch hears nothing, as
    // when a stick is pulled out.
    subst(&[&drive, "/D"]);
    let home = std::env::home_dir().unwrap();
    let dir = |ui: &mut Ui| ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
    assert!(ui.until_within(Duration::from_secs(2), |ui| dir(ui) == home));
    assert_eq!(ui.left("pane-note"), "dir was removed");
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn a_folder_moved_away_sends_the_pane_up_to_its_parent(cx: &mut TestAppContext) {
    let root = sample_dir("watch-moved");
    let mut ui = Ui::open_in(cx, root.join("dir"));
    ui.watching();
    fs::rename(root.join("dir"), root.join("moved")).unwrap();
    assert!(ui.until(|ui| ui.left("pane-path") == root.display().to_string()));
    assert_eq!(ui.note(), "dir was removed");
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn a_folder_the_other_pane_is_inside_can_be_renamed(cx: &mut TestAppContext) {
    let root = sample_dir("inside-renamed");
    fs::create_dir(root.join("dir").join("sub")).unwrap();
    let mut ui = Ui::open_pair(cx, root.clone(), root.join("dir").join("sub"));
    ui.watching()
        .press("f2")
        .type_text("renamed")
        .press("enter");
    assert!(ui.exists("renamed"));
    assert!(!ui.exists("dir"));
}

#[gpui_kit::test]
fn a_folder_the_other_pane_is_inside_can_be_deleted(cx: &mut TestAppContext) {
    let root = sample_dir("inside-binned");
    fs::create_dir(root.join("dir").join("sub")).unwrap();
    let mut ui = Ui::open_pair(cx, root.clone(), root.join("dir").join("sub"));
    let _bin = BinCleanup(root);
    ui.watching().press("delete");
    assert_eq!(ui.binned(), ["dir"]);
}

#[gpui_kit::test]
fn ctrl_r_lists_the_folder_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "refresh");
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    // Without the clock moving on, a change notice can't list the folder.
    ui.press("secondary-r");
    assert!(ui.left("pane-summary").starts_with("7 items"));
}

#[gpui_kit::test]
fn f5_lists_the_folder_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "refresh-f5");
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    ui.press("f5");
    assert!(ui.left("pane-summary").starts_with("7 items"));
}
