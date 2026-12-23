//! Typing names: renaming one item, the rename list for several, and new
//! folders.

use super::*;

#[gpui_kit::test]
fn rename_replaces_the_name_and_keeps_the_extension(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren");
    ui.press("down f2").type_text("x").press("enter");
    assert!(ui.exists("x.txt"));
    assert!(!ui.exists("a.txt"));
}

#[gpui_kit::test]
fn space_types_a_space_in_the_rename_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-space");
    ui.press("down f2")
        .type_text("x")
        .press("space")
        .type_text("y");
    assert!(!ui.shows("viewer"));
    ui.press("enter");
    assert!(ui.exists("x y.txt"));
}

#[gpui_kit::test]
fn a_line_break_ending_pasted_text_stays_out_of_the_name(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-paste");
    ui.cx
        .write_to_clipboard(ClipboardItem::new_string("x\r\ny\r\n".into()));
    ui.press("down f2 secondary-v enter");
    assert!(ui.exists("x y.txt"));
}

#[gpui_kit::test]
fn after_a_rename_the_cursor_is_on_the_renamed_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-cursor");
    let targets = ui.press("down f2").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn f2_lists_the_names_of_the_marked_items(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list");
    let name = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    ui.press("down insert insert f2");
    assert_eq!(ui.names(), "a.txt\nb.txt");
    assert_eq!(
        ui.label_of("rename-title"),
        format!("Rename 2 items in {name}")
    );
}

#[gpui_kit::test]
fn f2_with_one_item_marked_renames_the_cursor_row(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-one");
    ui.press("down insert f2").type_text("x").press("enter");
    assert!(ui.exists("a.txt"));
    assert!(ui.exists("x.txt"));
    assert!(!ui.exists("b.txt"));
}

#[gpui_kit::test]
fn the_palettes_rename_lists_the_names_of_the_marked_items(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-palette");
    ui.press("down insert insert secondary-shift-p")
        .type_text("rename")
        .press("enter");
    assert_eq!(ui.names(), "a.txt\nb.txt");
}

#[gpui_kit::test]
fn enter_renames_every_item_in_the_list(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-enter");
    ui.press("down insert insert insert f2 end")
        .type_text(".old")
        .press("down")
        .type_text(".bak")
        .press("enter");
    assert!(!ui.shows("rename-list"));
    assert_eq!(
        ui.names_on_disk(),
        ["a.txt.old", "b.txt.bak", "c.txt", "d.txt", "dir", "e.txt"]
    );
}

#[gpui_kit::test]
fn several_cursors_edit_several_names(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-cursors");
    ui.press(&format!(
        "down insert insert f2 {}",
        crate::keys::ADD_CURSOR[1]
    ))
    .type_text("x")
    .press("enter");
    assert!(ui.exists("xa.txt") && ui.exists("xb.txt"));
}

#[gpui_kit::test]
fn after_renaming_a_list_the_cursor_stays_on_its_item(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-cursor");
    let targets = ui
        .press("down insert insert up f2 down")
        .type_text("z")
        .press("enter")
        .targets();
    assert_eq!(targets, ["zb.txt"], "and nothing is marked");
}

#[gpui_kit::test]
fn ctrl_z_gives_swapped_items_their_names_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-undo");
    let read = |ui: &Ui, name| fs::read_to_string(ui.dir.join(name)).unwrap();
    fs::write(ui.dir.join("a.txt"), "A").unwrap();
    fs::write(ui.dir.join("b.txt"), "B").unwrap();
    fs::write(ui.dir.join("c.txt"), "C").unwrap();
    ui.press("down insert insert insert f2 secondary-a")
        .type_text("b.txt\nc.txt\na.txt")
        .press("enter");
    assert_eq!(read(&ui, "b.txt"), "A");
    assert_eq!(read(&ui, "c.txt"), "B");
    assert_eq!(read(&ui, "a.txt"), "C");
    ui.press("secondary-z");
    assert_eq!(read(&ui, "a.txt"), "A");
    assert_eq!(read(&ui, "b.txt"), "B");
    assert_eq!(read(&ui, "c.txt"), "C");
    assert_eq!(ui.note(), "Undid rename of 3 items");
}

#[gpui_kit::test]
fn ctrl_z_leaves_an_item_whose_old_name_is_taken(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-undo-taken");
    ui.press("down insert insert f2 secondary-a")
        .type_text("x.txt\ny.txt")
        .press("enter");
    fs::write(ui.dir.join("a.txt"), "new").unwrap();
    ui.press("secondary-z");
    assert!(ui.exists("x.txt") && ui.exists("b.txt"));
    assert!(!ui.exists("y.txt"));
    assert!(ui.note().contains("left alone: x.txt"), "{}", ui.note());
}

#[gpui_kit::test]
fn a_list_left_as_it_was_renames_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-same");
    ui.press("down insert insert f2 enter");
    assert!(!ui.shows("rename-list"));
    assert_eq!(ui.targets(), ["a.txt", "b.txt"], "still marked");
    ui.press("secondary-z");
    assert_eq!(ui.note(), "Nothing to undo");
}

#[gpui_kit::test]
fn escape_leaves_the_list_and_asks_once_names_were_edited(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-esc");
    ui.press("down insert insert f2 escape");
    assert!(!ui.shows("rename-list"));
    ui.press("f2").type_text("x").press("escape");
    assert_eq!(
        ui.label_of("rename-status"),
        "Esc again drops the new names"
    );
    ui.type_text("y").press("escape");
    assert!(ui.shows("rename-list"), "an edit takes the first Esc back");
    ui.press("escape");
    assert!(!ui.shows("rename-list"));
    assert!(ui.exists("a.txt"));
    let targets = ui.press("down escape").targets();
    assert_eq!(targets, ["d.txt"], "keys reach the file list again");
}

#[gpui_kit::test]
fn a_name_that_cant_be_used_holds_the_list_open_on_its_line(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-problem");
    ui.press("down insert insert insert f2 secondary-a")
        .type_text("x.txt\ne.txt\nc.txt")
        .press("enter");
    assert_eq!(
        ui.label_of("rename-status"),
        "line 2: \"e.txt\" already exists"
    );
    assert!(ui.exists("a.txt"));
    ui.type_text("f");
    assert_eq!(ui.names(), "x.txt\nfe.txt\nc.txt", "the caret is there");
    ui.press("enter");
    assert!(ui.exists("x.txt") && ui.exists("fe.txt"));
}

#[gpui_kit::test]
fn the_name_of_an_item_the_pane_doesnt_list_cant_be_used(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-hidden");
    fs::write(ui.dir.join(".h"), "").unwrap();
    ui.press("down insert insert f2 secondary-a")
        .type_text(".h\nb.txt");
    assert_eq!(
        ui.label_of("rename-status"),
        "line 1: \".h\" already exists"
    );
}

#[gpui_kit::test]
fn the_list_says_what_an_edited_name_was(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-was");
    ui.press("down insert insert f2").type_text("x");
    assert_eq!(ui.label_of("rename-status"), "was a.txt");
    assert_eq!(ui.label_of("rename-count"), "1 of 2 change");
    ui.press("down");
    assert_eq!(ui.label_of("rename-status"), "");
}

#[gpui_kit::test]
fn what_couldnt_be_renamed_is_told_and_stays_marked(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-fail");
    ui.press("down insert insert f2 secondary-a")
        .type_text("x.txt\ny.txt");
    // Taken after the list read the folder's names.
    fs::write(ui.dir.join("y.txt"), "").unwrap();
    let targets = ui.press("enter").targets();
    assert!(ui.exists("x.txt") && ui.exists("b.txt"));
    assert_eq!(targets, ["b.txt"]);
    let why = ui.left("pane-error");
    assert!(why.starts_with("Couldn't rename 1 of 2 items: "), "{why}");
    ui.press("secondary-z");
    assert!(ui.exists("a.txt"), "the one renamed can be undone");
}

#[gpui_kit::test]
fn tab_and_brackets_put_nothing_of_their_own_in_a_name(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-tab");
    ui.press("down insert insert f2 tab end").type_text("(");
    assert_eq!(ui.names(), "a.txt(\nb.txt");
}

#[gpui_kit::test]
fn finding_in_the_list_keeps_it_open(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-find");
    ui.press("down insert insert f2 secondary-f")
        .type_text("txt")
        .press("enter");
    assert!(ui.shows("rename-list"), "Enter goes to the next match");
    ui.press("escape");
    assert!(ui.shows("rename-list"), "Esc closes the search");
    ui.press("escape");
    assert!(!ui.shows("rename-list"));
}

#[gpui_kit::test]
fn escape_goes_back_to_one_cursor_before_leaving_the_list(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-esc-cursors");
    ui.press(&format!(
        "down insert insert f2 {} escape",
        crate::keys::ADD_CURSOR[1]
    ));
    assert!(ui.shows("rename-list"));
    ui.press("escape");
    assert!(!ui.shows("rename-list"));
}

#[gpui_kit::test]
fn ctrl_z_in_the_list_undoes_only_its_edits(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-text-undo");
    ui.press("down f2").type_text("z").press("enter");
    ui.press("home down insert insert f2").type_text("x");
    assert_eq!(ui.names(), "xb.txt\nc.txt");
    ui.press("secondary-z secondary-z secondary-z");
    assert_eq!(ui.names(), "b.txt\nc.txt");
    assert!(ui.exists("z.txt"), "the rename before isn't undone");
}

#[gpui_kit::test]
fn window_wide_keys_leave_the_list_the_keyboard(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-focus");
    ui.press("down insert insert f2 secondary-j").type_text("x");
    assert_eq!(ui.names(), "xa.txt\nb.txt");
}

#[gpui_kit::test]
fn the_keys_page_lists_the_rename_lists_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-keys");
    ui.press("secondary-,").type_text("rename");
    let rows = ui.fixed_rows();
    assert!(
        rows.iter().any(|r| r.starts_with("Rename the items: ")),
        "{rows:?}"
    );
}

#[gpui_kit::test]
fn a_name_typed_before_the_folder_was_read_is_checked_once_it_was(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "list-slow");
    ui.press("down insert insert").press_now("f2");
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            window.press("shift-end", cx);
            window.input("e.txt", cx);
        })
        .unwrap();
    assert_eq!(ui.label_of("rename-status"), "was a.txt");
    ui.wait();
    assert_eq!(
        ui.label_of("rename-status"),
        "line 1: \"e.txt\" already exists"
    );
}

#[gpui_kit::test]
fn the_rename_list_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-list");
    ui.press("down insert insert f2").type_text("x");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn renaming_a_folder_replaces_its_whole_name(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("spud-pane-{}-ren-dir", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("v1.2")).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("f2").type_text("v2").press("enter");
    assert_eq!(ui.names_on_disk(), ["v2"]);
}

#[gpui_kit::test]
fn escape_cancels_a_rename(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-cancel");
    let targets = ui
        .press("down f2")
        .type_text("x")
        .press("escape down")
        .targets();
    assert!(ui.exists("a.txt"));
    assert!(!ui.exists("x.txt"));
    assert_eq!(targets, ["b.txt"], "keys reach the file list again");
}

#[gpui_kit::test]
fn a_rename_never_replaces_an_existing_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-clash");
    ui.press("down f2").type_text("b");
    assert!(ui.shows_problem());
    ui.press("enter");
    assert!(
        ui.exists("a.txt"),
        "Enter does nothing while the name is taken"
    );
    ui.type_text("2").press("enter");
    assert!(!ui.exists("a.txt"));
    assert!(ui.exists("b.txt"));
    assert!(ui.exists("b2.txt"));
}

#[gpui_kit::test]
fn changing_only_the_case_of_a_name_renames_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-case");
    ui.press("down f2 secondary-a").type_text("A.TXT");
    assert!(!ui.shows_problem());
    ui.press("enter");
    assert!(ui.names_on_disk().contains(&"A.TXT".to_string()));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn shift_return_renames_on_a_mac(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-shift-return");
    ui.press("down shift-enter").type_text("z");
    ui.press("enter");
    assert!(ui.exists("z.txt"));
}

#[gpui_kit::test]
fn keys_pressed_in_the_rename_field_stay_in_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-keys");
    // Backspace at the start of the text would otherwise open the parent
    // folder, and Insert would mark the row.
    let targets = ui
        .press("down f2 home backspace insert left escape down")
        .targets();
    assert_eq!(targets, ["b.txt"]);
}

#[cfg(windows)]
#[gpui_kit::test]
fn names_windows_cannot_store_are_refused(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "ren-invalid");
    ui.press("down f2").type_text("what?");
    assert!(ui.shows_problem());
    ui.press("enter secondary-a").type_text("con.txt");
    assert!(ui.shows_problem());
    ui.press("enter");
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn ctrl_shift_n_creates_a_folder_with_the_cursor_on_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mkdir");
    let targets = ui
        .press("secondary-shift-n")
        .type_text("new")
        .press("enter")
        .targets();
    assert!(ui.dir.join("new").is_dir());
    assert_eq!(targets, ["new"]);
}

#[gpui_kit::test]
fn a_new_folder_path_creates_nested_folders(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mkdir-nested");
    let targets = ui
        .press("secondary-shift-n")
        .type_text("x/y/z")
        .press("enter")
        .targets();
    assert!(ui.dir.join("x").join("y").join("z").is_dir());
    assert_eq!(targets, ["x"]);
}

#[gpui_kit::test]
fn enter_on_an_empty_new_folder_name_does_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mkdir-empty");
    ui.press("secondary-shift-n enter")
        .type_text("n")
        .press("enter");
    assert!(ui.dir.join("n").is_dir(), "the field stayed open");
}

#[gpui_kit::test]
fn a_new_folder_cannot_take_an_existing_name(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mkdir-clash");
    ui.press("secondary-shift-n").type_text("dir");
    assert!(ui.shows_problem());
    ui.press("enter").type_text("2").press("enter");
    assert!(ui.dir.join("dir2").is_dir());
}

#[gpui_kit::test]
fn escape_cancels_a_new_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "mkdir-cancel");
    let targets = ui
        .press("secondary-shift-n")
        .type_text("q")
        .press("escape down")
        .targets();
    assert!(!ui.exists("q"));
    assert_eq!(targets, ["a.txt"], "keys reach the file list again");
}
