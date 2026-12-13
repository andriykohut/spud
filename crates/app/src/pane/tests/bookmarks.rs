//! Bookmarks and their picker.

use super::*;

/// The key that bookmarks the folder shown, and the one that opens the
/// bookmark picker, as spud shows them.
const BOOKMARK_KEY: &str = if cfg!(target_os = "macos") {
    "⌘D"
} else {
    "Ctrl+D"
};
const PICK_KEY: &str = if cfg!(target_os = "macos") {
    "⌘B"
} else {
    "Ctrl+B"
};

impl Ui<'_> {
    /// What row `ix` of the open bookmark picker says, if it shows.
    fn bookmark(&mut self, ix: usize) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(("bookmark", ix))?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// The rows of the open bookmark picker.
    fn bookmark_rows(&mut self) -> Vec<String> {
        (0..).map_while(|ix| self.bookmark(ix)).collect()
    }

    /// The bookmarks the settings file lists, each as its name and folder.
    fn bookmarks_in_file(&self) -> Vec<(String, PathBuf)> {
        let text = self.settings_file();
        let (settings, _) = Settings::load(&text, &Settings::default(), &|_| true).unwrap();
        settings
            .bookmarks()
            .iter()
            .map(|b| (b.name.clone(), b.path.clone()))
            .collect()
    }
}

/// A picker row as it reads: the name, the folder as bookmarks show it,
/// and whether it's missing.
fn picker_row(name: &str, dir: &Path, missing: bool) -> String {
    let row = format!("{name} {}", short_path(dir));
    if missing {
        format!("{row} missing")
    } else {
        row
    }
}

#[gpui_kit::test]
fn the_bookmark_key_lists_the_folder_shown_and_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "bookmark-add");
    let inner = ui.dir.join("dir");
    ui.press("enter").press("secondary-d");
    assert_eq!(
        ui.note(),
        format!("Bookmarked dir · {PICK_KEY} lists bookmarks")
    );
    assert_eq!(ui.bookmarks_in_file(), [("dir".to_string(), inner)]);
}

#[gpui_kit::test]
fn a_folder_bookmarked_already_is_only_named(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-again");
    let settings = bookmarks_table(&[("mine", &dir)]);
    let mut ui = Ui::open_in_set(cx, dir, &settings);
    ui.press("secondary-d");
    assert_eq!(ui.note(), "Already bookmarked as mine");
    assert_eq!(ui.settings_file(), settings);
}

#[gpui_kit::test]
fn a_bookmark_name_taken_by_another_folder_gets_a_number(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-clash");
    let mut other = dir.clone().into_os_string();
    other.push("-to");
    let other = PathBuf::from(other);
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("dir", &other)]));
    ui.press("enter").press("secondary-d");
    assert_eq!(
        ui.note(),
        format!("Bookmarked dir 2 · {PICK_KEY} lists bookmarks")
    );
    assert_eq!(
        ui.bookmarks_in_file(),
        [
            ("dir".to_string(), other),
            ("dir 2".to_string(), dir.join("dir"))
        ]
    );
}

#[gpui_kit::test]
fn bookmarking_with_a_broken_settings_file_lasts_the_session(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-broken");
    let mut ui = Ui::open_in_set(cx, dir, "[files\n");
    ui.press("enter").press("secondary-d");
    assert_eq!(
        ui.note(),
        "Bookmarked dir (not saved: settings.toml has a problem)"
    );
    assert_eq!(ui.settings_file(), "[files\n");
    ui.press("secondary-b");
    assert_eq!(
        ui.bookmark_rows(),
        [picker_row("dir", &ui.dir.join("dir"), false)]
    );
}

#[gpui_kit::test]
fn the_picker_lists_bookmarks_in_the_files_order_for_the_focused_pane(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-list");
    let inner = dir.join("dir");
    let settings = bookmarks_table(&[("zed", &inner), ("ada", &dir)]);
    let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
    ui.press("secondary-b");
    assert_eq!(
        ui.bookmark_rows(),
        [
            picker_row("zed", &inner, false),
            picker_row("ada", &dir, false)
        ]
    );
    assert_eq!(
        ui.label_of("bookmark-picker"),
        "Go to a bookmark in the left pane"
    );
    let hint = if cfg!(target_os = "macos") {
        "⏎ go · ⌘⏎ new tab · ⌦ remove"
    } else {
        "Enter go · Ctrl+Enter new tab · Del remove"
    };
    assert_eq!(ui.label_of("bookmark-keys"), hint);
    // Esc closes the picker once its update is over, as between two real key presses.
    ui.press("escape").press("tab secondary-b");
    assert_eq!(
        ui.label_of("bookmark-picker"),
        "Go to a bookmark in the right pane"
    );
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    let right = ui.cx.read(|cx| ui.other_pane.read(cx).dir().to_path_buf());
    assert_eq!(right, inner);
}

#[gpui_kit::test]
fn typing_in_the_picker_keeps_the_bookmarks_it_matches(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-filter");
    let inner = dir.join("dir");
    let settings = bookmarks_table(&[("alpha", &dir), ("fjörd", &inner)]);
    let mut ui = Ui::open_in_set(cx, dir, &settings);
    ui.press("secondary-b").type_text("ö");
    assert_eq!(ui.bookmark_rows(), [picker_row("fjörd", &inner, false)]);
}

#[gpui_kit::test]
fn enter_in_the_picker_goes_to_the_bookmark_and_back_returns(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-go");
    let inner = dir.join("dir");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
    ui.press("down down secondary-b enter");
    assert_eq!(ui.left("pane-path"), inner.display().to_string());
    assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
    assert_eq!(
        ui.targets(),
        ["inner.txt"],
        "the cursor is on the first row"
    );
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn the_new_tab_key_in_the_picker_opens_the_bookmark_in_a_new_tab(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-tab");
    let inner = dir.join("dir");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
    ui.press("secondary-b secondary-enter");
    assert_eq!(ui.tabs().len(), 2);
    assert_eq!(ui.left("pane-path"), inner.display().to_string());
    ui.press("secondary-w");
    ui.cx
        .update(|cx| Store::set(&TABS, Value::Switch(false), cx));
    ui.press("secondary-b");
    let hint = if cfg!(target_os = "macos") {
        "⏎ go · ⌦ remove"
    } else {
        "Enter go · Del remove"
    };
    assert_eq!(ui.label_of("bookmark-keys"), hint);
    ui.press("secondary-enter");
    assert_eq!(ui.left("pane-path"), inner.display().to_string());
}

#[gpui_kit::test]
fn a_tab_shown_while_a_bookmark_is_looked_for_stays_where_it_is(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-race");
    let inner = dir.join("dir");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("in", &inner)]));
    ui.press("secondary-t secondary-b").press_now("enter");
    ui.press("ctrl-tab");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn delete_at_the_end_of_the_typed_text_removes_the_bookmark(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-remove");
    let inner = dir.join("dir");
    let settings = bookmarks_table(&[("one", &dir), ("two", &inner)]);
    let mut ui = Ui::open_in_set(cx, dir.clone(), &settings);
    ui.press("secondary-b delete");
    assert_eq!(ui.bookmark_rows(), [picker_row("two", &inner, false)]);
    assert_eq!(ui.bookmarks_in_file(), [("two".to_string(), inner.clone())]);
    // Inside the typed text, Delete deletes a letter.
    ui.type_text("t").press("left delete");
    assert_eq!(ui.bookmarks_in_file(), [("two".to_string(), inner.clone())]);
    ui.type_text("w").press("delete");
    assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
    assert_eq!(ui.bookmarks_in_file(), []);
    assert!(ui.settings_file().starts_with("[bookmarks]\n"));
}

#[gpui_kit::test]
fn escape_closes_the_picker_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-escape");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("here", &dir)]));
    let targets = ui.press("secondary-b escape down").targets();
    assert_eq!(ui.bookmark_rows(), Vec::<String>::new());
    assert_eq!(targets, ["a.txt"]);
}

#[gpui_kit::test]
fn a_missing_bookmark_is_marked_and_going_there_says_so(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-missing");
    let gone = dir.join("gone");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("gone", &gone)]));
    ui.press("secondary-b");
    assert_eq!(ui.bookmark_rows(), [picker_row("gone", &gone, true)]);
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.note(), format!("{} isn't there", short_path(&gone)));
}

#[gpui_kit::test]
fn editing_the_bookmarks_in_the_file_updates_an_open_picker(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-edit");
    let inner = dir.join("dir");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("one", &dir)]));
    ui.press("secondary-b");
    ui.edit_settings(&bookmarks_table(&[("one", &dir), ("two", &inner)]));
    assert!(ui.until(|ui| ui.bookmark_rows().len() == 2));
}

#[gpui_kit::test]
fn with_no_bookmarks_the_picker_says_how_to_make_one(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "bookmark-none");
    ui.press("secondary-b");
    assert_eq!(
        ui.label_of("bookmarks-none"),
        format!("No bookmarks yet · {BOOKMARK_KEY} bookmarks the folder you're in")
    );
    assert_eq!(
        ui.label_of("bookmark-keys"),
        "",
        "nothing to go to or remove"
    );
}

#[gpui_kit::test]
fn the_bookmark_keys_do_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-field");
    let mut ui = Ui::open_in_set(cx, dir.clone(), &bookmarks_table(&[("here", &dir)]));
    ui.press("enter");
    for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
        ui.press(opens).press("secondary-d secondary-b");
        assert_eq!(ui.bookmark_rows(), Vec::<String>::new(), "{opens}");
        ui.press("escape");
        assert_eq!(ui.bookmarks_in_file().len(), 1, "{opens}");
    }
}

#[gpui_kit::test]
fn the_bookmark_commands_can_be_given_keys_and_run_from_the_palette(cx: &mut TestAppContext) {
    let dir = sample_dir("bookmark-commands");
    let mut ui = Ui::open_in_set(cx, dir.clone(), "[keys]\nbookmark_this_folder = \"F9\"\n");
    ui.press("f9");
    assert_eq!(ui.bookmarks_in_file().len(), 1);
    ui.press("secondary-shift-p")
        .type_text("go to a bookmark")
        .press("enter");
    assert_eq!(ui.bookmark_rows().len(), 1);
}
