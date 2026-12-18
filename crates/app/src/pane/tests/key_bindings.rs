//! Keys given in the settings file, and the keys page that changes them.

use super::*;

#[gpui_kit::test]
fn a_key_from_the_settings_file_runs_its_command(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-own", r#"rename = "F6""#);
    let targets = ui.press("down f6").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn extract_can_be_given_a_key_in_the_settings_file(cx: &mut TestAppContext) {
    let dir = empty_dir("keys-extract");
    zip_in(&dir, "photos.zip", &[("notes.txt", b"hi")]);
    let mut ui = Ui::open_in_set(cx, dir, "[keys]\nextract = \"F9\"\n");
    ui.press("f9");
    assert!(ui.label_of("pane-transfer").starts_with("Extract"));
}

#[gpui_kit::test]
fn a_command_given_keys_loses_its_default_ones(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-replace", r#"rename = "F6""#);
    // With no name field open, typing finds an item.
    let targets = ui.press("down f2").type_text("e").targets();
    assert_eq!(targets, ["e.txt"]);
}

#[gpui_kit::test]
fn listing_the_default_key_keeps_it(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-both", r#"rename = ["F2", "F6"]"#);
    let targets = ui.press("down f2").type_text("y").press("enter").targets();
    assert_eq!(targets, ["y.txt"]);
    let targets = ui.press("f6").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn an_empty_list_leaves_a_command_without_a_key(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-none", "rename = []");
    let targets = ui.press("down f2").type_text("e").targets();
    assert_eq!(targets, ["e.txt"]);
}

#[gpui_kit::test]
fn a_key_another_command_had_moves_to_this_one(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-taken", r#"rename = "Alt+C""#);
    let targets = ui
        .press("down alt-c")
        .type_text("z")
        .press("enter")
        .targets();
    assert_eq!(targets, ["z.txt"]);
    assert!(!ui.other.join("a.txt").exists(), "nothing copied");
    ui.press("secondary-shift-p")
        .type_text("copy to the other pane");
    assert_eq!(ui.command(0).unwrap(), "Copy to the other pane ");
}

#[gpui_kit::test]
fn mod_is_cmd_on_a_mac_and_ctrl_elsewhere(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-mod", r#"new_folder = "Mod+Shift+K""#);
    ui.press("secondary-shift-k")
        .type_text("made")
        .press("enter");
    assert!(ui.exists("made"));
}

#[gpui_kit::test]
fn the_palette_shows_a_commands_first_own_key(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-palette", r#"rename = ["F6", "F7"]"#);
    ui.press("secondary-shift-p").type_text("rename");
    assert_eq!(ui.command(0).unwrap(), "Rename F6");
}

#[gpui_kit::test]
fn the_footer_shows_a_commands_own_key(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-footer", r#"copy_to_the_other_pane = "F5""#);
    assert_eq!(ui.left(("hint", 1usize)), "copy F5");
}

#[gpui_kit::test]
fn a_command_spud_doesnt_have_is_a_problem(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-unknown", r#"renam = "F6""#);
    assert_eq!(
        ui.note(),
        "settings.toml line 2: `keys.renam` isn't a command"
    );
}

#[gpui_kit::test]
fn keys_follow_a_hand_edit(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "keys-edit");
    ui.edit_settings("[keys]\nrename = \"F6\"\n");
    assert!(ui.until(|ui| ui.own_keys() == 1));
    let targets = ui.press("down f6").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn taking_a_line_out_brings_the_default_back(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-back", r#"rename = "F6""#);
    ui.edit_settings("");
    assert!(ui.until(|ui| ui.own_keys() == 0));
    let targets = ui.press("down f2").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn a_plain_key_still_types_in_a_name_field(cx: &mut TestAppContext) {
    // Text fields bind A with a modifier, not on its own.
    let mut ui = with_keys(cx, "keys-typing", r#"mark_all = "A""#);
    let targets = ui
        .press("down f2")
        .type_text("data")
        .press("enter")
        .targets();
    assert_eq!(targets, ["data.txt"]);
}

#[gpui_kit::test]
fn a_plain_key_still_types_in_the_palette(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-palette-typing", r#"show_jobs = "J""#);
    ui.press("secondary-shift-p").type_text("jobs");
    assert!(ui.command(0).is_some());
    assert!(!ui.shows("jobs-drawer"));
}

#[gpui_kit::test]
fn a_text_fields_own_keys_stay_its_own(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-field-own", r#"invert_marks = "Mod+A""#);
    ui.press("down f2 secondary-a")
        .type_text("whole")
        .press("enter");
    assert!(ui.exists("whole"), "Mod+A selected the whole name");
    ui.press("insert secondary-a");
    assert_eq!(
        ui.targets().len(),
        ui.listed().len() - 1,
        "and inverts marks in the list"
    );
}

#[gpui_kit::test]
fn jobs_drawer_commands_take_keys_too(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(cx, sample_dir("keys-jobs"), "[keys]\nskip = \"x\"\n");
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui.press("down alt-c enter").press("secondary-j x");
    assert_eq!(ui.other_says("a.txt"), "old file");
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn commands_that_work_everywhere_take_keys_too(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-global", r#"bigger_text = "F7""#);
    ui.press("secondary-j f7");
    assert!(
        ui.settings_file().contains("text_size = 13\n"),
        "{}",
        ui.settings_file()
    );
    assert!(
        ui.settings_file().contains("bigger_text = \"F7\""),
        "the keys stay"
    );
}

#[gpui_kit::test]
fn the_undo_note_names_the_undo_key(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-undo-note", r#"undo = "F9""#);
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert!(ui.note().ends_with("\u{b7} F9 undoes"), "{}", ui.note());
}

#[gpui_kit::test]
fn without_an_undo_key_the_note_doesnt_name_one(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-undo-none", "undo = []");
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    assert_eq!(ui.note(), format!("Copied x.txt to {folder}"));
}

#[gpui_kit::test]
fn the_cut_note_names_the_paste_key(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-paste-note", r#"paste = "F10""#);
    ui.press("down secondary-x");
    assert_eq!(ui.note(), "Cut a.txt \u{b7} F10 in another folder moves it");
}

#[gpui_kit::test]
fn a_key_taken_from_paste_leaves_the_cut_note_without_it(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "keys-taken-note", r#"rename = "Mod+V""#);
    ui.press("down secondary-x");
    assert_eq!(ui.note(), "Cut a.txt");
}

/// Rename's default keys as the Keys page lists them.
const RENAME_KEYS: &str = if cfg!(target_os = "macos") {
    "F2, \u{21e7}\u{23ce}"
} else {
    "F2"
};

#[gpui_kit::test]
fn f1_opens_the_keys_page(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-f1");
    ui.press("f1");
    let rows = ui.key_rows();
    assert!(rows[0].starts_with("Open: "), "{rows:?}");
    assert!(rows.contains(&format!("Rename: {RENAME_KEYS}")), "{rows:?}");
}

#[gpui_kit::test]
fn a_question_mark_in_the_file_list_opens_the_keys_page(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-question");
    ui.press("?");
    assert!(ui.key_rows().contains(&format!("Rename: {RENAME_KEYS}")));
}

#[gpui_kit::test]
fn f1_in_the_settings_screen_goes_to_the_keys_page(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-from-settings");
    ui.press("secondary-,").type_text("sort").press("f1");
    assert!(ui.key_rows()[0].starts_with("Open: "));
}

#[gpui_kit::test]
fn keys_is_the_last_settings_page(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-page");
    ui.press("secondary-, down secondary-down secondary-down secondary-down secondary-down");
    assert!(ui.key_rows()[0].starts_with("Open: "));
    ui.press("secondary-down");
    assert_eq!(
        ui.settings_rows()[0],
        "Reopen where I left off: on",
        "round to General"
    );
}

#[gpui_kit::test]
fn the_keys_page_shows_the_keys_from_the_file(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "help-own", r#"rename = ["F6", "F7"]"#);
    ui.press("f1");
    let rows = ui.key_rows();
    assert!(rows.contains(&"Rename: F6, F7".to_string()), "{rows:?}");
    assert!(
        rows.contains(&"Sort by name: no key".to_string()),
        "{rows:?}"
    );
}

#[gpui_kit::test]
fn the_keys_page_lists_the_jobs_drawers_commands_too(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-jobs");
    ui.press("f1");
    let rows = ui.key_rows();
    assert!(rows.contains(&"Skip: s".to_string()), "{rows:?}");
    assert_eq!(rows.iter().filter(|r| r.starts_with("Undo: ")).count(), 1);
}

#[gpui_kit::test]
fn the_keys_page_ends_with_the_keys_that_cant_be_changed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-fixed");
    ui.press("f1");
    let fixed = ui.fixed_rows();
    let close = format!(
        "Close the preview: {}, {}",
        shown_key("space"),
        shown_key("escape")
    );
    assert!(fixed.contains(&close), "{fixed:?}");
    let clash = format!(
        "Clash rule in the copy bar: {}, {}",
        shown_key("tab"),
        shown_key("shift-tab")
    );
    assert!(fixed.contains(&clash), "{fixed:?}");
}

#[gpui_kit::test]
fn the_settings_search_finds_commands_by_name(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-search-name");
    ui.press("secondary-,").type_text("rename");
    assert!(ui.key_rows().contains(&format!("Rename: {RENAME_KEYS}")));
}

#[gpui_kit::test]
fn the_settings_search_finds_commands_by_key(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-search-key");
    ui.press("secondary-,").type_text("F2");
    assert_eq!(ui.key_rows(), [format!("Rename: {RENAME_KEYS}")]);
    assert_eq!(ui.settings_rows(), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_settings_search_finds_commands_by_the_start_of_a_word(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-search-word");
    ui.press("secondary-,").type_text("name");
    assert_eq!(ui.key_rows(), ["Sort by name: no key"], "not Rename");
}

#[gpui_kit::test]
fn the_settings_search_finds_keys_that_cant_be_changed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-search-fixed");
    ui.press("secondary-,").type_text("close the preview");
    assert!(ui.fixed_rows()[0].starts_with("Close the preview: "));
}

#[gpui_kit::test]
fn the_palette_shows_keys_with_the_question_mark(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-palette");
    ui.press("secondary-shift-p").type_text("show keys");
    assert_eq!(
        ui.command(0).unwrap(),
        format!("Show keys {}", shown_key("?"))
    );
}

#[gpui_kit::test]
fn showing_keys_can_be_given_other_keys(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "help-own-key", r#"show_keys = "F12""#);
    ui.press("f12");
    assert!(ui.key_rows().contains(&"Show keys: F12".to_string()));
}

#[gpui_kit::test]
fn the_keys_page_grows_with_the_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zoom-keys");
    ui.press("f1");
    assert_eq!(unscaled(&mut ui), Vec::<String>::new());
}

#[gpui_kit::test]
fn the_keys_page_scrolls_to_the_selected_command(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-scroll");
    ui.press("f1 down");
    let last = ui.key_rows().len() - 1;
    for _ in 0..last {
        ui.press("down");
    }
    let footer = ui.label_bounds("settings-footer");
    let row = ui.label_bounds(("key", last));
    assert!(
        row.bottom() <= footer.top() + px(1.),
        "{row:?} under {footer:?}"
    );
}

#[gpui_kit::test]
fn down_reaches_the_keys_that_cant_be_changed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-scroll-fixed");
    ui.press("f1 down");
    let rows = ui.key_rows().len() + ui.fixed_rows().len();
    for _ in 0..rows {
        ui.press("down");
    }
    let footer = ui.label_bounds("settings-footer");
    let last = ui.label_bounds(("fixed", rows - 1));
    assert!(
        last.bottom() <= footer.top() + px(1.),
        "{last:?} under {footer:?}"
    );
}

/// Opens the Keys page with the command labelled `label` selected in the list.
fn on_command<'a, 'b>(ui: &'a mut Ui<'b>, label: &str) -> &'a mut Ui<'b> {
    ui.press("f1")
        .type_text(&label.to_lowercase())
        .press("down");
    // Settings the search finds too are listed before the commands.
    for _ in 0..ui.settings_rows().len() {
        ui.press("down");
    }
    ui
}

#[gpui_kit::test]
fn enter_on_a_command_waits_for_its_new_key(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-wait");
    on_command(&mut ui, "Rename").press("enter");
    assert_eq!(
        ui.key_row("Rename"),
        "Rename: press the new key \u{b7} Esc cancels"
    );
}

#[gpui_kit::test]
fn the_key_pressed_replaces_the_commands_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-replace");
    on_command(&mut ui, "Rename").press("enter f6");
    assert_eq!(ui.key_row("Rename"), "Rename: F6");
    assert!(
        ui.settings_file().ends_with("[keys]\nrename = \"F6\"\n"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn a_key_set_on_the_keys_page_runs_its_command(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-runs");
    on_command(&mut ui, "Rename").press("enter f6 escape escape");
    let targets = ui.press("down f6").type_text("z").press("enter").targets();
    assert_eq!(targets, ["z.txt"]);
}

#[gpui_kit::test]
fn a_key_is_written_with_mod_for_the_main_modifier(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-mod");
    on_command(&mut ui, "Rename").press("enter secondary-shift-f6");
    assert!(
        ui.settings_file().contains("rename = \"Mod+Shift+F6\""),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn shift_enter_adds_the_key_pressed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-add");
    on_command(&mut ui, "Rename").press("shift-enter");
    assert_eq!(
        ui.key_row("Rename"),
        "Rename: press a key to add \u{b7} Esc cancels"
    );
    ui.press("f6");
    assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}, F6"));
    let written = if cfg!(target_os = "macos") {
        r#"rename = ["F2", "Shift+Enter", "F6"]"#
    } else {
        r#"rename = ["F2", "F6"]"#
    };
    assert!(
        ui.settings_file().contains(written),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn an_added_key_keeps_the_others_as_the_file_writes_them(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "set-key-add-kept", r#"rename = "mod+r""#);
    on_command(&mut ui, "Rename").press("shift-enter f6");
    assert!(
        ui.settings_file().contains("rename = [\"mod+r\", \"F6\"]"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn adding_a_key_the_command_has_changes_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-add-same");
    on_command(&mut ui, "Rename").press("shift-enter f2");
    assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
    assert_eq!(ui.settings_file(), "");
}

#[gpui_kit::test]
fn esc_while_waiting_leaves_the_keys_and_the_screen(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-esc");
    on_command(&mut ui, "Rename").press("enter escape");
    assert_eq!(
        ui.key_rows(),
        [format!("Rename: {RENAME_KEYS}")],
        "the search kept"
    );
    assert_eq!(ui.settings_file(), "");
}

#[gpui_kit::test]
fn a_modifier_alone_is_not_a_key(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-modifier");
    on_command(&mut ui, "Rename").press("enter shift");
    assert_eq!(
        ui.key_row("Rename"),
        "Rename: press the new key \u{b7} Esc cancels"
    );
    ui.press("f6");
    assert_eq!(ui.key_row("Rename"), "Rename: F6");
}

#[gpui_kit::test]
fn delete_on_a_command_puts_its_default_keys_back(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "set-key-default", r#"rename = "F6""#);
    on_command(&mut ui, "Rename").press("delete");
    assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
    assert!(
        !ui.settings_file().contains("rename"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn a_key_another_command_has_asks_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-clash");
    on_command(&mut ui, "Rename").press("enter alt-c");
    let alt_c = shown_key("alt-c");
    assert_eq!(
        ui.key_row("Rename"),
        format!("Rename: {alt_c} is Copy to the other pane's. Enter take it \u{b7} Esc keep")
    );
    assert_eq!(ui.settings_file(), "");
}

#[gpui_kit::test]
fn enter_takes_the_key_from_the_other_command(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-take");
    on_command(&mut ui, "Rename").press("enter alt-c enter");
    assert_eq!(
        ui.key_row("Rename"),
        format!("Rename: {}", shown_key("alt-c"))
    );
    let file = ui.settings_file();
    assert!(file.contains("copy_to_the_other_pane = []"), "{file}");
    assert!(file.contains("rename = \"Alt+C\""), "{file}");
    ui.press("escape").type_text("copy to");
    assert_eq!(
        ui.key_row("Copy to the other pane"),
        "Copy to the other pane: no key"
    );
}

#[gpui_kit::test]
fn a_key_taken_from_a_command_in_the_file_leaves_its_other_keys(cx: &mut TestAppContext) {
    let mut ui = with_keys(
        cx,
        "set-key-take-kept",
        r#"copy_to_the_other_pane = ["Alt+C", "f9"]"#,
    );
    on_command(&mut ui, "Rename").press("enter alt-c enter");
    let file = ui.settings_file();
    assert!(file.contains("copy_to_the_other_pane = \"f9\""), "{file}");
}

#[gpui_kit::test]
fn esc_keeps_the_key_with_the_other_command(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-keep");
    on_command(&mut ui, "Rename").press("enter alt-c escape");
    assert_eq!(ui.key_row("Rename"), format!("Rename: {RENAME_KEYS}"));
    assert_eq!(ui.settings_file(), "");
}

#[gpui_kit::test]
fn a_key_that_cant_be_changed_is_refused(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-fixed");
    on_command(&mut ui, "Rename").press("enter up");
    assert_eq!(
        ui.key_row("Rename"),
        format!(
            "Rename: {} can't be changed here \u{b7} press another",
            shown_key("up")
        )
    );
    ui.press("f6");
    assert_eq!(ui.key_row("Rename"), "Rename: F6");
}

#[gpui_kit::test]
fn clicking_another_row_stops_waiting(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-click");
    ui.press("f1 down enter");
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.click(("key", 1usize), cx);
        })
        .unwrap();
    ui.press("f6");
    let rows = ui.key_rows();
    assert!(rows[0].starts_with("Open: "), "{rows:?}");
    assert!(!rows.iter().any(|r| r.ends_with(": F6")), "{rows:?}");
}

#[gpui_kit::test]
fn a_clash_written_by_hand_shows_on_the_losing_row(cx: &mut TestAppContext) {
    let mut ui = with_keys(cx, "set-key-lost", "rename = \"F6\"\nnew_folder = \"F6\"");
    ui.press("f1");
    assert_eq!(ui.key_row("Rename"), "Rename: F6 (now New folder's)");
    assert_eq!(ui.key_row("New folder"), "New folder: F6");
}

#[gpui_kit::test]
fn the_footer_says_how_to_change_a_commands_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-hint");
    ui.press("f1");
    assert_eq!(ui.settings_hint(), "");
    ui.press("down");
    assert_eq!(
        ui.settings_hint(),
        format!(
            "{} replace \u{b7} {} add \u{b7} {} default",
            shown_key("enter"),
            shown_key("shift-enter"),
            shown_key(if cfg!(target_os = "macos") {
                "backspace"
            } else {
                "delete"
            })
        )
    );
    ui.press("enter");
    assert_eq!(ui.settings_hint(), "", "the waiting row says");
    ui.press("escape secondary-up");
    assert_eq!(ui.settings_hint(), "", "not on a setting");
}

#[gpui_kit::test]
fn a_question_mark_types_in_a_name_field(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "help-question-field");
    ui.press("down f2").type_text("?");
    assert_eq!(ui.key_rows(), Vec::<String>::new());
}

#[gpui_kit::test]
fn a_key_used_only_in_the_jobs_drawer_is_free_in_the_file_list(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-jobs-only");
    on_command(&mut ui, "Rename").press("enter o");
    assert_eq!(ui.key_row("Rename"), "Rename: o");
}

#[gpui_kit::test]
fn a_key_another_jobs_command_has_asks_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-jobs-clash");
    on_command(&mut ui, "Skip").press("enter o");
    assert_eq!(
        ui.key_row("Skip"),
        "Skip: o is Overwrite's. Enter take it \u{b7} Esc keep"
    );
}

#[gpui_kit::test]
fn a_window_wide_command_asks_for_a_key_the_file_list_uses(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-window");
    on_command(&mut ui, "Undo").press("enter f2");
    assert_eq!(
        ui.key_row("Undo"),
        "Undo: F2 is Rename's. Enter take it \u{b7} Esc keep"
    );
}

#[gpui_kit::test]
fn a_key_lost_in_one_place_but_working_in_another_isnt_struck(cx: &mut TestAppContext) {
    // Settings works in the file list and the jobs drawer; Rename takes F6 in the list only.
    let mut ui = with_keys(
        cx,
        "set-key-half-lost",
        "settings = \"F6\"\nrename = \"F6\"",
    );
    ui.press("f1");
    assert_eq!(ui.key_row("Settings"), "Settings: F6");
}

#[gpui_kit::test]
fn a_key_another_command_has_in_one_place_asks_even_where_this_one_has_it(cx: &mut TestAppContext) {
    // Settings keeps F6 in the jobs drawer; in the file list Rename has it.
    let mut ui = with_keys(cx, "set-key-half-own", "settings = \"F6\"\nrename = \"F6\"");
    on_command(&mut ui, "Settings").press("shift-enter f6");
    assert_eq!(
        ui.key_row("Settings"),
        "Settings: F6 is Rename's. Enter take it \u{b7} Esc keep"
    );
}

#[gpui_kit::test]
fn a_key_added_to_a_command_bound_in_two_places_writes_its_key_once(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-two-places");
    on_command(&mut ui, "Command palette").press("shift-enter f6");
    let file = ui.settings_file();
    assert!(
        file.contains("command_palette = [\"Mod+Shift+P\", \"F6\"]"),
        "{file}"
    );
}

#[gpui_kit::test]
fn turning_the_page_stops_waiting(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-page");
    ui.press("f1 down enter");
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.click(("settings-page", 0usize), cx);
        })
        .unwrap();
    ui.press("f6");
    assert_eq!(ui.settings_file(), "");
}

#[gpui_kit::test]
fn typing_in_the_search_stops_waiting(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-key-search");
    ui.press("f1 down enter");
    let search = ui.label_bounds("settings-search");
    ui.click_at(search.center());
    ui.type_text("ren");
    assert_eq!(ui.key_rows(), [format!("Rename: {RENAME_KEYS}")]);
    assert_eq!(ui.settings_file(), "");
}
