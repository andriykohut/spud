//! Hidden items: showing and hiding them, and the notes about hidden names.

use super::*;

/// A [`sample_dir`] with a hidden file and a hidden folder in it as well.
fn with_hidden(name: &str) -> PathBuf {
    let dir = sample_dir(name);
    fs::write(dir.join(".profile"), "").unwrap();
    fs::create_dir(dir.join(".git")).unwrap();
    dir
}

#[gpui_kit::test]
fn hidden_items_stay_hidden_until_ctrl_h_shows_them(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-key"));
    assert_eq!(
        ui.listed(),
        ["dir", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
    );
    ui.press("ctrl-h");
    assert_eq!(
        ui.listed(),
        [
            ".git", "dir", ".profile", "a.txt", "b.txt", "c.txt", "d.txt", "e.txt"
        ]
    );
    assert!(
        ui.settings_file().contains("[files]\nshow_hidden = true\n"),
        "{}",
        ui.settings_file()
    );
    ui.press("ctrl-h");
    assert_eq!(ui.listed()[0], "dir");
    assert!(!ui.settings_file().contains("show_hidden"));
}

#[cfg(target_os = "macos")]
#[gpui_kit::test]
fn cmd_shift_period_shows_hidden_items_as_in_finder(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-mac-key"));
    // macOS reports Cmd+Shift+. as Cmd+>.
    ui.press("cmd->");
    assert_eq!(ui.listed()[0], ".git");
}

#[gpui_kit::test]
fn panes_start_showing_hidden_items_when_the_settings_say_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(
        cx,
        with_hidden("hidden-start"),
        "[files]\nshow_hidden = true\n",
    );
    assert_eq!(ui.listed()[0], ".git");
}

#[gpui_kit::test]
fn both_panes_follow_the_hidden_files_setting(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-both"));
    fs::write(ui.other.join(".hidden-there"), "").unwrap();
    ui.press("ctrl-h");
    assert!(
        ui.until(|ui| ui.other_listed() == [".hidden-there"]),
        "{:?}",
        ui.other_listed()
    );
}

#[gpui_kit::test]
fn hidden_items_shown_are_labelled_hidden(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-look"));
    ui.press("ctrl-h");
    assert_eq!(ui.hidden_rows(), [".git", ".profile"]);
}

#[gpui_kit::test]
fn showing_and_hiding_keep_the_cursor_and_the_marks_on_their_items(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-keep"));
    ui.press("down insert ctrl-h");
    assert_eq!(ui.targets(), ["a.txt"], "a.txt stays marked");
    assert_eq!(
        ui.press("escape").targets(),
        ["b.txt"],
        "the cursor stays on b.txt"
    );
    assert_eq!(ui.press("ctrl-h").targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn hiding_the_cursors_item_leaves_the_cursor_on_its_row(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-row"));
    // Shown: .git dir .profile a.txt b.txt ...
    assert_eq!(ui.press("ctrl-h").press("down").targets(), [".profile"]);
    // Hidden: dir a.txt b.txt ...
    assert_eq!(ui.press("ctrl-h").targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn a_hidden_file_another_app_adds_stays_hidden(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-added"));
    ui.watching();
    fs::write(ui.dir.join(".new"), "").unwrap();
    fs::write(ui.dir.join("new.txt"), "").unwrap();
    assert!(ui.until(|ui| ui.listed().contains(&"new.txt".to_owned())));
    assert!(!ui.listed().contains(&".new".to_owned()));
}

#[gpui_kit::test]
fn show_hidden_files_comes_first_on_the_files_page(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-screen"));
    ui.press("secondary-, down secondary-down");
    assert_eq!(ui.settings_rows()[0], "Show hidden files: off");
    ui.press("space escape");
    assert_eq!(ui.listed()[0], ".git");
}

#[gpui_kit::test]
fn the_find_page_has_the_gitignore_switch_and_names_the_skip_list(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "find-page");
    ui.press("secondary-, down secondary-down secondary-down secondary-down");
    assert_eq!(ui.settings_rows(), ["Skip what .gitignore skips: on"]);
    assert_eq!(
        ui.label_of("find-skip-note"),
        "More to skip: skip under [find] in the settings file"
    );
    ui.press("space");
    assert!(
        ui.settings_file()
            .contains("[find]\nuse_gitignore = false\n"),
        "{}",
        ui.settings_file()
    );
}

#[gpui_kit::test]
fn the_settings_search_finds_hidden_files_as_dotfiles(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hidden-search");
    ui.press("secondary-,").type_text("dotfiles");
    assert_eq!(ui.settings_rows(), ["Show hidden files: off"]);
}

#[gpui_kit::test]
fn the_palette_shows_and_hides_hidden_files(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-palette"));
    ui.press("secondary-shift-p").type_text("hidden");
    let command = ui.command(0).unwrap_or_default();
    assert!(
        command.starts_with("Show or hide hidden files"),
        "{command}"
    );
    ui.press("enter");
    assert_eq!(ui.listed()[0], ".git");
}

#[gpui_kit::test]
fn a_new_folder_with_a_hidden_name_says_it_is_hidden(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hidden-new");
    ui.press("secondary-shift-n")
        .type_text(".config")
        .press("enter");
    assert!(ui.dir.join(".config").is_dir());
    assert!(!ui.listed().contains(&".config".to_owned()));
    assert_eq!(ui.note(), ".config is hidden");
}

#[gpui_kit::test]
fn a_new_folder_with_a_plain_name_needs_no_note(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hidden-new-plain");
    ui.press("secondary-shift-n")
        .type_text("plain")
        .press("enter");
    assert_eq!(ui.targets(), ["plain"]);
    assert_eq!(ui.note(), "");
}

#[gpui_kit::test]
fn renaming_to_a_hidden_name_says_it_is_hidden(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hidden-rename");
    ui.press("down f2").type_text(".a").press("enter");
    assert!(ui.exists(".a.txt"));
    assert_eq!(ui.note(), ".a.txt is hidden");
}

#[gpui_kit::test]
fn a_hidden_name_needs_no_note_while_hidden_items_are_shown(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hidden-new-shown");
    ui.press("ctrl-h secondary-shift-n")
        .type_text(".config")
        .press("enter");
    assert_eq!(ui.targets(), [".config"]);
    assert_eq!(ui.note(), "");
}

#[gpui_kit::test]
fn the_hidden_files_key_in_a_name_field_stays_in_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, with_hidden("hidden-field"));
    let keys = if cfg!(target_os = "macos") {
        "f2 ctrl-h cmd-> escape"
    } else {
        "f2 ctrl-h escape"
    };
    ui.press(keys);
    assert_eq!(ui.listed()[0], "dir");
    assert_eq!(ui.settings_file(), "");
}
