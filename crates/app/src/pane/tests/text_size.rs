//! The text size and everything that grows with it.

use super::*;

#[gpui_kit::test]
fn the_zoom_keys_step_the_text_size_and_the_zero_key_puts_it_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-keys");
    ui.press("secondary-= secondary-+");
    assert!(
        ui.settings_file().contains("[look]\ntext_size = 14\n"),
        "{}",
        ui.settings_file()
    );
    ui.press("secondary-- secondary-- secondary--");
    assert!(ui.settings_file().contains("text_size = 11\n"));
    ui.press("secondary-0");
    assert!(!ui.settings_file().contains("text_size"));
}

#[gpui_kit::test]
fn the_settings_screen_steps_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-screen");
    ui.press("secondary-,").type_text("text size");
    assert_eq!(ui.settings_rows(), ["Text size: 12"]);
    ui.press("down right right");
    assert_eq!(ui.settings_rows(), ["Text size: 14"]);
    ui.press("secondary-0");
    assert_eq!(
        ui.settings_rows(),
        ["Text size: 12"],
        "the keys work here too"
    );
}

#[gpui_kit::test]
fn the_panes_grow_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-panes");
    ui.press("down insert");
    ui.pane
        .update(ui.cx, |pane, cx| pane.set_note("a note".into(), cx));
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_settings_screen_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-settings");
    ui.press("secondary-, down");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
    ui.type_text("o");
    assert!(
        ui.drawn()
            .keys()
            .any(|path| path.contains("settings-heading"))
    );
    assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "searching");
}

#[gpui_kit::test]
fn the_palette_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-palette");
    ui.press("secondary-shift-p");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_viewer_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-viewer");
    fs::write(ui.dir.join("a.txt"), "one\ntwo\n").unwrap();
    ui.press("down space");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_jobs_drawer_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-jobs");
    fs::write(ui.other.join("a.txt"), "x").unwrap();
    ui.press("down alt-c enter").press("secondary-j");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_bars_and_fields_grow_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-bars");
    ui.press("down f2");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "rename");
    ui.press("escape alt-c");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "copy bar");
    ui.press("escape secondary-l").type_text("d");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "path field");
    // Wide enough for the question to take one line at both sizes.
    ui.press("escape shift-delete").resize(2400.);
    assert_eq!(unscaled(&mut ui), Vec::<String>::new(), "prompt");
}

#[gpui_kit::test]
fn a_window_opens_at_the_text_size_the_settings_say(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(cx, sample_dir("zoom-start"), "[look]\ntext_size = 20\n");
    let bar = ui.left_bounds("pane-path").unwrap();
    assert!(
        (bar.size.height - px(ink::LEGEND * 20. / 12.)).abs() < px(1.),
        "{bar:?}"
    );
}

#[gpui_kit::test]
fn the_columns_widen_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-columns");
    let before = ui.left_bounds(("sort-by", 1usize)).unwrap().size.width;
    ui.press(
        "secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= \
         secondary-=",
    );
    let after = ui.left_bounds(("sort-by", 1usize)).unwrap().size.width;
    assert!(
        (after - before * (20. / 12.)).abs() < px(2.),
        "{before} -> {after}"
    );
}

#[gpui_kit::test]
fn the_palette_steps_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-palette-commands");
    ui.press("secondary-shift-p")
        .type_text("bigger text")
        .press("enter");
    assert!(ui.settings_file().contains("text_size = 13\n"));
    ui.press("secondary-shift-p")
        .type_text("smaller text")
        .press("enter")
        .press("secondary-shift-p")
        .type_text("smaller text")
        .press("enter");
    assert!(ui.settings_file().contains("text_size = 11\n"));
    ui.press("secondary-shift-p")
        .type_text("default text size")
        .press("enter");
    assert!(!ui.settings_file().contains("text_size"));
}
