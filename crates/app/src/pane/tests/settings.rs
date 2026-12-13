//! The settings screen and the settings file.

use super::*;

#[gpui_kit::test]
fn the_jobs_key_leaves_the_settings_screen_the_keyboard(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "set-jobs");
    ui.press("secondary-,").press("secondary-j").press("escape");
    assert!(!ui.shows("settings"));
}

#[gpui_kit::test]
fn the_settings_key_opens_the_screen_and_esc_goes_back_to_the_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-open");
    ui.press("secondary-,");
    assert!(ui.shows("settings"));
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: on",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
    ui.press("escape");
    assert!(!ui.shows("settings"));
    assert_eq!(
        ui.press("down").targets(),
        ["a.txt"],
        "keys reach the list again"
    );
}

#[gpui_kit::test]
fn the_palette_opens_the_settings(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-palette");
    ui.press("secondary-shift-p")
        .type_text("settings")
        .press("enter");
    assert!(ui.shows("settings"));
}

#[gpui_kit::test]
fn space_flips_a_switch_and_the_file_holds_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-flip");
    ui.press("secondary-, down space");
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: off",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
    assert!(
        ui.settings_file().contains("[general]\nreopen = false\n"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn left_and_right_step_through_a_choice(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-step");
    ui.press("secondary-, down secondary-down down down right");
    assert_eq!(ui.settings_rows()[2], "Default sort: Name Z→A");
    assert!(
        ui.settings_file()
            .contains("default_sort = \"name-reversed\"")
    );
    ui.press("left left");
    assert_eq!(ui.settings_rows()[2], "Default sort: Modified oldest first");
}

#[gpui_kit::test]
fn delete_puts_a_setting_back_and_takes_its_line_out(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-reset");
    ui.press("secondary-, down space delete");
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: on",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
    assert!(
        !ui.settings_file().contains("reopen"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn clicking_a_value_changes_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-click");
    ui.press("secondary-,");
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            window.click_with_modifiers(("setting", 0usize), NONE, cx);
        })
        .unwrap();
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: off",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
}

#[gpui_kit::test]
fn the_search_finds_settings_on_every_page_and_esc_clears_it_then_closes(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-search");
    ui.press("secondary-,").type_text("on top");
    assert_eq!(ui.settings_rows(), ["Folders on top: on"]);
    ui.press("escape");
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: on",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
    assert!(!ui.press("escape").shows("settings"));
}

#[gpui_kit::test]
fn the_search_finds_settings_by_the_start_of_a_word(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-start");
    ui.press("secondary-,").type_text("font");
    assert_eq!(
        ui.settings_rows(),
        [
            "Font: JetBrains Mono NL",
            "Monospaced font: JetBrains Mono NL",
            "Text size: 12"
        ],
        "not Folders on top, which has f, o, n, t only here and there"
    );
    ui.press("escape").type_text("look siz");
    assert_eq!(
        ui.settings_rows(),
        ["Monospaced font: JetBrains Mono NL", "Text size: 12"],
        "each word typed, by the page or the setting's own words"
    );
}

#[gpui_kit::test]
fn a_letter_typed_in_the_list_goes_to_the_search(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-letter");
    ui.press("secondary-, down d o t f");
    assert_eq!(ui.settings_rows(), ["Show hidden files: off"]);
}

#[gpui_kit::test]
fn up_from_the_first_setting_goes_back_to_the_search(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-up");
    // Space in the search types a space; in the list it would flip the setting.
    ui.press("secondary-, down up space");
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: on",
            "Keys: Default",
            "Check for updates: on"
        ])
    );
    ui.type_text("default");
    assert_eq!(ui.settings_rows(), ["Default sort: Name A→Z"]);
}

#[gpui_kit::test]
fn turning_folders_on_top_off_sorts_them_in_at_once(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-folders");
    ui.press("secondary-, down secondary-down down space escape");
    assert_eq!(
        ui.listed(),
        ["a.txt", "b.txt", "c.txt", "d.txt", "dir", "e.txt"]
    );
}

#[gpui_kit::test]
fn a_hand_edit_to_the_settings_file_applies_at_once(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-edit");
    ui.edit_settings("[files]\nfolders_on_top = false\n");
    assert!(ui.until(|ui| ui.listed()[4] == "dir"), "{:?}", ui.listed());
}

#[gpui_kit::test]
fn a_broken_settings_file_is_told_of_and_left_alone(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-broken");
    ui.edit_settings("[files\n");
    assert!(
        ui.until(|ui| ui.note().starts_with("settings.toml line 1")),
        "{}",
        ui.note()
    );
    ui.press("secondary-, down space");
    assert_eq!(
        ui.settings_rows(),
        general([
            "Reopen where I left off: off",
            "Keys: Default",
            "Check for updates: on"
        ]),
        "applies unsaved"
    );
    assert!(ui.label_of("settings-warning").contains("aren't saved"));
    assert_eq!(ui.settings_file(), "[files\n");
}

#[gpui_kit::test]
fn an_unknown_setting_in_the_file_is_named(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-unknown");
    ui.edit_settings("[files]\nwhatever = 1\n");
    assert!(ui.until(|ui| ui.note() == "settings.toml line 2: unknown setting `files.whatever`"));
    ui.press("secondary-,");
    assert_eq!(
        ui.label_of("settings-warning"),
        "settings.toml line 2: unknown setting `files.whatever`"
    );
}

#[gpui_kit::test]
fn the_note_about_a_settings_problem_goes_once_it_is_fixed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-fixed");
    ui.edit_settings("[files]\nwhatever = 1\n");
    assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 2")));
    ui.edit_settings("[files]\nfolders_on_top = false\n");
    assert!(ui.until(|ui| ui.note().is_empty()), "{}", ui.note());
}

#[gpui_kit::test]
fn a_note_told_since_a_settings_problem_stays_when_it_is_fixed(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "settings-fixed-later");
    ui.edit_settings("[files]\nwhatever = 1\n");
    assert!(ui.until(|ui| ui.note().starts_with("settings.toml line 2")));
    ui.press("secondary-z");
    let newer = ui.note();
    assert_eq!(newer, "Nothing to undo");
    ui.edit_settings("[files]\nfolders_on_top = false\n");
    assert!(ui.until(|ui| ui.listed()[4] == "dir"), "{:?}", ui.listed());
    assert_eq!(ui.note(), newer);
}

#[gpui_kit::test]
fn the_settings_file_is_made_with_its_header_when_asked_for(cx: &mut TestAppContext) {
    let ui = Ui::open(cx, "settings-made");
    let made = ui.cx.update(|cx| Store::file_made(cx)).unwrap();
    assert_eq!(
        fs::read_to_string(made).unwrap(),
        spud_core::settings::HEADER
    );
}
