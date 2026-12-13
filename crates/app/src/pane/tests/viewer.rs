//! The quick preview: text, pictures, and cards for folders and other files.

use super::*;

#[gpui_kit::test]
fn a_file_of_one_line_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-one-line");
    fs::write(ui.dir.join("a.txt"), "hello").unwrap();
    ui.press("down space");
    assert_eq!(ui.viewer_title(), "a.txt · 5 B · 1 line");
}

#[gpui_kit::test]
fn space_shows_a_text_file_and_escape_goes_back_to_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-text");
    fs::write(ui.dir.join("a.txt"), "hello\nworld").unwrap();
    ui.press("down space");
    assert_eq!(ui.viewer_title(), "a.txt · 11 B · 2 lines");
    assert_eq!(ui.viewer_text("a.txt").as_deref(), Some("hello\nworld"));
    ui.press("escape");
    assert!(!ui.shows("viewer"));
    assert_eq!(ui.targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn left_and_right_step_through_the_folder_and_the_cursor_follows(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-step");
    ui.press("down space right right");
    assert!(ui.viewer_title().starts_with("c.txt"));
    ui.press("left");
    assert!(ui.viewer_title().starts_with("b.txt"));
    ui.press("space");
    assert!(!ui.shows("viewer"));
    assert_eq!(ui.targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn space_while_typing_a_name_is_part_of_the_name(cx: &mut TestAppContext) {
    let dir = sample_dir("view-find");
    // Without the space, "bc" would find bc.txt.
    fs::write(dir.join("b c.txt"), "").unwrap();
    fs::write(dir.join("bc.txt"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("b space c");
    assert!(!ui.shows("viewer"));
    assert_eq!(ui.targets(), ["b c.txt"]);
}

#[gpui_kit::test]
fn markdown_shows_rendered_and_tab_switches_to_the_source(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-md");
    fs::write(ui.dir.join("a.md"), "# Title\n\nSome text.").unwrap();
    ui.pane.update(ui.cx, Pane::reload);
    ui.wait().press("down space");
    assert!(ui.shows("viewer-markdown"));
    assert!(ui.viewer_title().ends_with("rendered · Tab source"));
    assert!(ui.painted().iter().any(|t| t == "Title"));
    ui.press("tab");
    assert!(ui.viewer_title().ends_with("source · Tab rendered"));
    assert_eq!(
        ui.viewer_text("a.md").as_deref(),
        Some("# Title\n\nSome text.")
    );
}

#[gpui_kit::test]
fn a_folder_shows_a_card_with_what_is_inside(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-folder");
    fs::write(ui.dir.join("dir").join("inner.txt"), "12345").unwrap();
    ui.press("space");
    let card = ui.card();
    assert!(card.contains(&"Name: dir".to_string()), "{card:?}");
    assert!(card.contains(&"Kind: Folder".to_string()), "{card:?}");
    assert_eq!(card.last().map(String::as_str), Some("1 item, 5 B"));
}

#[gpui_kit::test]
fn a_binary_file_shows_a_card(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-binary");
    fs::write(ui.dir.join("a.txt"), [0u8, 1, 2]).unwrap();
    ui.press("down space");
    let card = ui.card();
    assert!(card.contains(&"Size: 3 B".to_string()), "{card:?}");
    assert_eq!(
        card.last().map(String::as_str),
        Some("No preview for this kind of file")
    );
}

#[gpui_kit::test]
fn a_picture_is_shown_as_a_picture(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-picture");
    fs::write(ui.dir.join("a.png"), "").unwrap();
    ui.pane.update(ui.cx, Pane::reload);
    ui.wait().press("down space");
    assert!(ui.shows("viewer-picture"));
    assert!(ui.viewer_title().ends_with("picture"));
}

#[gpui_kit::test]
fn a_tall_picture_fits_the_viewer(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-tall-picture");
    image::RgbImage::new(60, 1000)
        .save(ui.dir.join("a.png"))
        .unwrap();
    ui.pane.update(ui.cx, Pane::reload);
    ui.wait().press("down space").wait();
    let area = ui.bounds_of("viewer-picture").unwrap();
    let picture = ui.bounds_of("viewer-image").unwrap();
    assert!(picture.bottom() <= area.bottom(), "{picture:?} in {area:?}");
}

#[gpui_kit::test]
fn a_long_text_file_shows_its_first_lines(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-long");
    fs::write(ui.dir.join("a.txt"), "x\n".repeat(60_000)).unwrap();
    ui.press("down space");
    assert!(ui.viewer_title().ends_with("first 50000 lines"));
}

#[gpui_kit::test]
fn end_and_home_scroll_to_the_end_and_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-scroll");
    let text: Vec<String> = (1..=300).map(|n| format!("Paragraph {n}.")).collect();
    fs::write(
        ui.dir.join("a.md"),
        text.join(
            "

",
        ),
    )
    .unwrap();
    ui.pane.update(ui.cx, Pane::reload);
    ui.wait().press("down space").press("end");
    let painted = ui.painted();
    assert!(painted.iter().any(|t| t == "Paragraph 300."), "{painted:?}");
    assert!(!painted.iter().any(|t| t == "Paragraph 1."));
    ui.press("home");
    assert!(ui.painted().iter().any(|t| t == "Paragraph 1."));
}

#[gpui_kit::test]
fn file_keys_do_nothing_while_the_viewer_is_open(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-keys");
    ui.press("down space delete f2 alt-c");
    assert!(ui.shows("viewer"));
    assert!(ui.exists("a.txt"));
    assert!(ui.binned().is_empty());
}

#[gpui_kit::test]
fn the_viewer_numbers_lines_as_the_settings_say(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "viewer-line-numbers");
    fs::write(ui.dir.join("a.txt"), "one\ntwo\n").unwrap();
    ui.press("down space");
    let numbered = ui.text_start().expect("a.txt shows as text");
    ui.cx
        .update(|cx| Store::set(&LINE_NUMBERS, Value::Switch(false), cx));
    let plain = ui.text_start().expect("a.txt shows as text");
    assert!(
        plain < numbered,
        "{plain:?} with no numbers, {numbered:?} with"
    );
    ui.press("escape").press("space");
    assert_eq!(ui.text_start(), Some(plain), "opened with the setting off");
}

#[gpui_kit::test]
fn the_jobs_key_leaves_the_viewer_the_keyboard(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "view-jobs");
    ui.press("down space").press("secondary-j").press("right");
    assert!(
        ui.viewer_title().starts_with("b.txt"),
        "{}",
        ui.viewer_title()
    );
    ui.press("escape");
    assert!(!ui.shows("viewer"));
}
