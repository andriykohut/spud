//! Sorting by a column, from the headers and the palette.

use super::*;

#[gpui_kit::test]
fn clicking_a_header_sorts_by_its_column_and_again_reverses(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, sized_dir("sort-click"));
    assert_eq!(
        ui.listed(),
        ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
    );
    ui.click_header(1);
    assert_eq!(
        ui.listed(),
        ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
    );
    ui.click_header(1);
    assert_eq!(
        ui.listed(),
        ["dir", "d.txt", "e.txt", "a.txt", "c.txt", "b.txt"]
    );
}

#[gpui_kit::test]
fn the_headers_say_how_the_pane_is_sorted(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "sort-labels");
    assert_eq!(ui.header(0), "Name, A to Z");
    assert_eq!(ui.header(1), "Size");
    ui.click_header(0);
    assert_eq!(ui.header(0), "Name, Z to A");
    ui.click_header(1);
    assert_eq!(ui.header(0), "Name");
    assert_eq!(ui.header(1), "Size, largest first");
    ui.click_header(1);
    assert_eq!(ui.header(1), "Size, smallest first");
    ui.click_header(2);
    assert_eq!(ui.header(2), "Modified, newest first");
    ui.click_header(2);
    assert_eq!(ui.header(2), "Modified, oldest first");
}

#[gpui_kit::test]
fn sorting_keeps_the_cursor_and_the_marks_on_their_items(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, sized_dir("sort-keep"));
    ui.press("down insert down");
    assert_eq!(ui.left("pane-position"), "4 / 6");
    ui.click_header(1);
    assert_eq!(ui.targets(), ["a.txt"]);
    assert_eq!(ui.left("pane-position"), "3 / 6");
    assert_eq!(ui.press("escape").targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn a_pane_keeps_its_sort_in_other_folders(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "sort-browse");
    ui.click_header(0).press("home enter backspace");
    assert_eq!(
        ui.listed(),
        ["dir", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
    );
}

#[gpui_kit::test]
fn an_item_another_app_adds_takes_its_place_in_the_sort(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "sort-watch");
    ui.click_header(0).watching();
    fs::write(ui.dir.join("f.txt"), "").unwrap();
    assert!(ui.until(|ui| ui.listed().len() == 7));
    assert_eq!(
        ui.listed(),
        ["dir", "f.txt", "e.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
    );
}

#[gpui_kit::test]
fn the_palette_sorts_by_each_column_and_reverses(cx: &mut TestAppContext) {
    let dir = sized_dir("sort-palette");
    let base = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for (ix, file) in ["c.txt", "a.txt", "e.txt", "b.txt", "d.txt"]
        .iter()
        .enumerate()
    {
        set_modified(&dir.join(file), base + Duration::from_secs(100 * ix as u64));
    }
    let mut ui = Ui::open_in(cx, dir);
    let run = |ui: &mut Ui, command: &str| {
        ui.press("secondary-shift-p")
            .type_text(command)
            .press("enter");
        ui.listed()
    };
    assert_eq!(
        run(&mut ui, "sort by modified"),
        ["dir", "d.txt", "b.txt", "e.txt", "a.txt", "c.txt"]
    );
    assert_eq!(
        run(&mut ui, "reverse sort"),
        ["dir", "c.txt", "a.txt", "e.txt", "b.txt", "d.txt"]
    );
    assert_eq!(
        run(&mut ui, "sort by size"),
        ["dir", "b.txt", "c.txt", "a.txt", "d.txt", "e.txt"]
    );
    assert_eq!(
        run(&mut ui, "sort by name"),
        ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
    );
}

#[gpui_kit::test]
fn sorting_a_folder_that_could_not_be_listed_keeps_saying_why(cx: &mut TestAppContext) {
    let missing =
        std::env::temp_dir().join(format!("spud-pane-{}-sort-missing", std::process::id()));
    let why = error_text(&fs::read_dir(&missing).unwrap_err());
    let mut ui = Ui::open_in(cx, missing);
    assert_eq!(ui.left("pane-error"), why, "shows why to begin with");
    ui.click_header(1);
    assert_eq!(ui.left("pane-error"), why);
}

#[gpui_kit::test]
fn clicking_the_other_panes_header_moves_the_focus_there(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "sort-focus");
    let pane = ui.other_pane.entity_id();
    let header = ui
        .bounds_in(pane, ("sort-by", 1usize))
        .expect("header shown");
    ui.click_at(header.center());
    ui.press("secondary-shift-n")
        .type_text("made")
        .press("enter");
    assert!(ui.other.join("made").is_dir());
}
