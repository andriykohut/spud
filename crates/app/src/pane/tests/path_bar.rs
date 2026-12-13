//! Going up, the path bar, and Go to a path with its suggestions.

use super::*;

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn alt_up_goes_to_the_parent_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "alt-up");
    ui.press("enter").press("alt-up");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
}

#[gpui_kit::test]
fn the_status_line_shows_the_name_being_typed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "find-shown");
    assert_eq!(ui.left("pane-find"), "");
    ui.press("c");
    assert_eq!(ui.left("pane-find"), "find: c");
}

#[gpui_kit::test]
fn ctrl_l_goes_to_the_folder_typed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-typed");
    // Not `dir`, which Enter on the first row would open without the field.
    let to = ui.other.display().to_string();
    ui.press("secondary-l").type_text(&to).press("enter");
    assert_eq!(ui.left("pane-path"), to);
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_shift_g_goes_to_a_folder_as_in_finder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-finder");
    // Not `dir`, which Enter on the first row would open without the field.
    let to = ui.other.display().to_string();
    ui.press("cmd-shift-g").type_text(&to).press("enter");
    assert_eq!(ui.left("pane-path"), to);
}

#[gpui_kit::test]
fn a_typed_path_starts_from_the_folder_shown_and_going_up_lands_on_where_it_came_from(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "goto-relative");
    let dir = ui.dir.clone();
    // Ahead of `dir`, so landing on the first row isn't landing on `dir`.
    fs::create_dir(dir.join("aaa")).unwrap();
    ui.press("secondary-l").type_text("dir").press("enter");
    assert_eq!(ui.left("pane-path"), dir.join("dir").display().to_string());
    ui.press("secondary-l").type_text("..").press("enter");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["dir"]);
}

#[gpui_kit::test]
fn a_typed_path_to_a_file_opens_its_folder_with_the_cursor_on_it(cx: &mut TestAppContext) {
    let root = sample_dir("goto-file");
    let mut ui = Ui::open_in(cx, root.join("dir"));
    let file = root.join("c.txt").display().to_string();
    ui.press("secondary-l").type_text(&file).press("enter");
    assert_eq!(ui.left("pane-path"), root.display().to_string());
    assert_eq!(ui.targets(), ["c.txt"]);
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn a_typed_path_that_leads_nowhere_is_named_and_enter_stays(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-nowhere");
    ui.press("secondary-l").type_text("d");
    assert!(!ui.shows_problem());
    ui.type_text("x");
    assert!(ui.shows_problem());
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    assert!(ui.shows_problem());
}

#[gpui_kit::test]
fn escape_closes_the_path_field_and_the_list_has_the_keys_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-escape");
    ui.press("secondary-l")
        .type_text("dir")
        .press("escape down");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
    assert!(ui.left_bounds(("path-part", 0usize)).is_some());
    assert_eq!(ui.targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn folders_matching_the_typed_part_are_suggested_and_down_picks_one(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-suggest");
    fs::create_dir(ui.dir.join("docs")).unwrap();
    ui.press("secondary-l").type_text("d");
    assert_eq!(ui.left(("suggestion", 0usize)), "dir");
    assert_eq!(ui.left(("suggestion", 1usize)), "docs");
    ui.press("down down enter");
    assert_eq!(
        ui.left("pane-path"),
        ui.dir.join("docs").display().to_string()
    );
}

#[gpui_kit::test]
fn tab_fills_in_the_first_suggestion(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-tab");
    fs::create_dir_all(ui.dir.join("docs").join("api")).unwrap();
    ui.press("secondary-l")
        .type_text("do")
        .press("tab")
        .type_text("a");
    assert_eq!(ui.left(("suggestion", 0usize)), "api");
    ui.press("tab enter");
    let to = ui.dir.join("docs").join("api");
    assert_eq!(ui.left("pane-path"), to.display().to_string());
}

#[gpui_kit::test]
fn clicking_a_folder_in_the_path_bar_goes_there(cx: &mut TestAppContext) {
    let root = sample_dir("goto-click");
    // Ahead of `dir`, so landing on the first row isn't landing on `dir`.
    fs::create_dir(root.join("aaa")).unwrap();
    let mut ui = Ui::open_in(cx, root.join("dir"));
    let parts = (0usize..)
        .take_while(|&ix| ui.left_bounds(("path-part", ix)).is_some())
        .count();
    let parent = ui.left_bounds(("path-part", parts - 2)).unwrap();
    ui.click_at(parent.center());
    assert_eq!(ui.left("pane-path"), root.display().to_string());
    assert_eq!(ui.targets(), ["dir"]);
    assert!(
        ui.left_bounds(("path-part", 0usize)).is_some(),
        "the field opened"
    );
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn clicking_the_path_bar_after_the_path_opens_the_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "goto-bar-click");
    let bar = ui.left_bounds("pane-path").unwrap();
    // The far end of the line the path is on, which the status's line below reaches too.
    let end = ui.left_bounds("pane-status").unwrap().right();
    assert!(bar.right() < end - px(20.), "{bar:?} reaches {end:?}");
    ui.click_at(point(end - px(10.), bar.center().y));
    // Not `dir`, which Enter on the first row would open without the field.
    let to = ui.other.display().to_string();
    ui.type_text(&to).press("enter");
    assert_eq!(ui.left("pane-path"), to);
}

#[gpui_kit::test]
fn a_long_path_keeps_the_folder_shown_in_the_path_bar(cx: &mut TestAppContext) {
    let deep = [
        "a-folder-with-a-rather-long-name-here",
        "WWWWWWWWWWWWWWWWWWWWWWWWWWW",
    ];
    long_path_fits(cx, "long-path", deep, "");
}

#[gpui_kit::test]
fn a_long_path_keeps_the_folder_shown_at_a_bigger_text_size(cx: &mut TestAppContext) {
    // Measured at the default size, both would fit; drawn at 20, only the last one does.
    let deep = ["x".repeat(20), "y".repeat(20)];
    long_path_fits(cx, "long-path-big", deep, "[look]\ntext_size = 20\n");
}

/// Opens a pane on `deep`, two folders down a sample folder, with the
/// settings file holding `settings`, and checks that the folder shown
/// fits in the path bar.
fn long_path_fits(
    cx: &mut TestAppContext,
    name: &str,
    deep: [impl AsRef<Path>; 2],
    settings: &str,
) {
    let root = sample_dir(name);
    let deep = root.join(&deep[0]).join(&deep[1]);
    fs::create_dir_all(&deep).unwrap();
    let mut ui = Ui::open_in_set(cx, deep, settings);
    let bar = ui.left_bounds("pane-path").unwrap();
    let parts = (0usize..)
        .take_while(|&ix| ui.left_bounds(("path-part", ix)).is_some())
        .count();
    let shown = ui.left_bounds(("path-part", parts - 1)).unwrap();
    assert!(
        shown.right() <= bar.right(),
        "{shown:?} spills out of {bar:?}"
    );
    drop(ui);
    fs::remove_dir_all(root).unwrap();
}

#[gpui_kit::test]
fn the_path_bar_is_labelled_with_the_whole_path(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "path-bar");
    assert_eq!(ui.left("pane-path"), ui.dir.display().to_string());
}

/// The bar's text isn't readable from a test window, so its parts are checked here.
#[test]
fn the_path_bar_shortens_the_home_folder_and_keeps_a_drive_as_one_part() {
    let path_parts = |dir: &Path| -> Vec<String> {
        super::path_parts(dir)
            .into_iter()
            .map(|(part, _)| part)
            .collect()
    };
    let home = std::env::home_dir().unwrap();
    assert_eq!(path_parts(&home), ["~"]);
    assert_eq!(path_parts(&home.join("a").join("b")), ["~", "a", "b"]);
    #[cfg(windows)]
    {
        assert_eq!(path_parts(Path::new(r"C:\")), ["C:"]);
        assert_eq!(path_parts(Path::new(r"Q:\x")), ["Q:", "x"]);
        assert_eq!(
            path_parts(Path::new(r"\\nas\share\x")),
            [r"\\nas\share", "x"]
        );
    }
    #[cfg(not(windows))]
    {
        assert_eq!(path_parts(Path::new("/")), ["/"]);
        assert_eq!(path_parts(Path::new("/srv/x")), ["", "srv", "x"]);
    }
}
