//! The text search, which looks inside the files under a pane's folder.

use super::*;

/// A small project: `size` is in three of its files, one of them left out
/// by its `.gitignore`.
fn project_dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("spud-search-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let filler: String = (1..=20).map(|n| format!("// {n}\n")).collect();
    for (path, text) in [
        (
            "src/main.rs",
            format!("{filler}\tlet size = Size::of(1);\n{filler}"),
        ),
        ("notes.md", "The size.\nNothing.\nThe size again.\n".into()),
        ("build.log", "size(1)\n".into()),
        (".gitignore", "*.log\n".into()),
    ] {
        let at = root.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }
    root
}

/// The rows for `size` in a [`project_dir`]; which file comes first differs
/// from run to run.
const MAIN: &str = "src/main.rs:21 let size = Size::of(1);";
/// [`MAIN`] as the preview shows it.
const MAIN_LINE: &str = "21 \tlet size = Size::of(1);";
const NOTES: [&str; 2] = ["notes.md:1 The size.", "notes.md:3 The size again."];

impl Ui<'_> {
    /// Opens a text search and waits for what `text` finds, counted as
    /// `count`.
    fn search(&mut self, text: &str, count: &str) -> &mut Self {
        self.press("secondary-shift-f").type_text(text);
        self.counts_lines(count)
    }

    /// Waits until the text search's count line reads `count`.
    fn counts_lines(&mut self, count: &str) -> &mut Self {
        let counted = self.until(|ui| ui.label_of("search-count") == count);
        assert!(counted, "{}", self.label_of("search-count"));
        self
    }

    /// The text search's rows drawn, with `/` in the paths.
    fn line_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                (0usize..)
                    .map_while(|ix| window.try_find(("line", ix)))
                    .map(|row| row.label().unwrap_or_default().replace('\\', "/"))
                    .collect()
            })
            .unwrap()
    }

    /// The line numbers and lines in the preview.
    fn preview_lines(&mut self) -> Vec<String> {
        let lines = self.label_of("search-preview");
        lines.lines().map(Into::into).collect()
    }
}

#[gpui_kit::test]
fn typing_lists_the_lines_with_the_text_by_file(cx: &mut TestAppContext) {
    let dir = project_dir("list");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.search("size", "3 lines in 2 files");
    let name = dir.file_name().unwrap().to_string_lossy();
    assert_eq!(ui.label_of("text-search"), format!("Search in {name}"));
    let rows = ui.line_rows();
    let [one, two] = NOTES;
    assert!(
        rows == [MAIN, one, two] || rows == [one, two, MAIN],
        "{rows:?}"
    );
    ui.type_text("zz").counts_lines("no match");
    assert_eq!(ui.line_rows(), Vec::<String>::new());
    assert!(ui.shows("search-blank"));
}

#[gpui_kit::test]
fn the_preview_shows_the_lines_around_the_highlighted_one(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("preview"));
    ui.search("size", "3 lines in 2 files");
    let main_first = ui.line_rows()[0] == MAIN;
    let lines = ui
        .press(if main_first { "home" } else { "down down" })
        .preview_lines();
    // The test window has room for two lines on each side.
    let around = ["19 // 19", "20 // 20", MAIN_LINE, "22 // 1", "23 // 2"];
    assert_eq!(lines, around);
    let lines = ui.press(if main_first { "down" } else { "up" });
    assert_eq!(
        lines.preview_lines(),
        ["1 The size.", "2 Nothing.", "3 The size again."]
    );
}

#[gpui_kit::test]
fn enter_puts_the_cursor_on_the_file(cx: &mut TestAppContext) {
    let dir = project_dir("enter");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.search("size::of", "1 line in 1 file").press("enter");
    assert!(!ui.shows("text-search"));
    assert_eq!(ui.left("pane-path"), dir.join("src").display().to_string());
    assert_eq!(ui.targets(), ["main.rs"]);
}

#[gpui_kit::test]
fn clicking_a_line_puts_the_cursor_on_its_file(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("click"));
    ui.activate().search("size::of", "1 line in 1 file");
    let at = ui.label_bounds(("line", 0usize)).center();
    ui.press_mouse(at).release_mouse(at);
    assert_eq!(ui.targets(), ["main.rs"]);
}

#[gpui_kit::test]
fn typing_goes_on_after_a_press_on_a_line_that_isnt_a_click(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("press"));
    ui.activate().search("size", "3 lines in 2 files");
    let at = ui.label_bounds(("line", 0usize)).center();
    let away = ui.label_bounds("search-count").center();
    ui.press_mouse(at).release_mouse(away);
    ui.type_text("::of").counts_lines("1 line in 1 file");
}

#[gpui_kit::test]
fn opening_it_again_goes_on_with_the_next_line(cx: &mut TestAppContext) {
    let dir = project_dir("again");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.search("size", "3 lines in 2 files");
    let rows = ui.line_rows();
    let main = rows.iter().position(|row| row == MAIN).unwrap();
    // On the line in src/main.rs, whose folder isn't the one searched.
    ui.press(["home", "down down"][usize::from(main > 0)]);
    ui.press("enter");
    assert_eq!(ui.left("pane-path"), dir.join("src").display().to_string());
    ui.press("secondary-shift-f");
    assert_eq!(ui.line_rows(), rows);
    assert_eq!(ui.label_of("search-count"), "3 lines in 2 files");
    assert_eq!(ui.preview_lines()[2], MAIN_LINE);
    ui.press(["down", "up"][usize::from(main > 0)])
        .press("enter");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["notes.md"]);
    // What was typed is selected, so typing starts anew.
    ui.search("nothing", "1 line in 1 file");
}

#[gpui_kit::test]
fn a_search_in_another_folder_or_pane_starts_empty(cx: &mut TestAppContext) {
    let dir = project_dir("elsewhere");
    let mut ui = Ui::open_pair(cx, dir.clone(), dir.clone());
    ui.search("size", "3 lines in 2 files");
    ui.press("escape").press("tab").press("secondary-shift-f");
    assert_eq!(ui.label_of("search-text"), "");
    ui.press("escape").press("tab").go(&dir.join("src"));
    ui.press("secondary-shift-f");
    assert_eq!(ui.label_of("text-search"), "Search in src");
    assert_eq!(ui.line_rows(), Vec::<String>::new());
}

#[gpui_kit::test]
fn tab_moves_to_the_field_for_which_files_and_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("files"));
    ui.search("size", "3 lines in 2 files");
    ui.press("tab").type_text("*.log");
    // Named, the log is read although .gitignore leaves it out.
    ui.counts_lines("1 line in 1 file");
    assert_eq!(ui.line_rows(), ["build.log:1 size(1)"]);
    ui.type_text(", [a")
        .counts_lines("\"[a\" isn't a file pattern");
    ui.press("backspace backspace backspace backspace")
        .press("tab")
        .type_text(" ")
        .counts_lines("no match");
}

#[gpui_kit::test]
fn the_regex_key_reads_the_text_as_a_regular_expression(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("regex"));
    ui.search(r"size\.$", "no match").press("secondary-r");
    ui.counts_lines("1 line in 1 file · regex");
    assert_eq!(ui.line_rows(), [NOTES[0]]);
    ui.type_text("(")
        .counts_lines("not a regex: unclosed group · regex");
    ui.press("secondary-r").counts_lines("no match");
}

#[gpui_kit::test]
fn the_all_files_key_reads_what_was_skipped(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("all"));
    ui.search("size", "3 lines in 2 files").press("secondary-i");
    ui.counts_lines("4 lines in 3 files · all files");
    ui.press("secondary-i").counts_lines("3 lines in 2 files");
}

#[gpui_kit::test]
fn f5_searches_the_files_as_they_are_now(cx: &mut TestAppContext) {
    let dir = project_dir("f5");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.search("size", "3 lines in 2 files");
    fs::write(dir.join("notes.md"), "None.\n").unwrap();
    ui.press("f5").counts_lines("1 line in 1 file");
    assert_eq!(ui.line_rows(), [MAIN]);
}

#[gpui_kit::test]
fn a_new_search_highlights_its_first_line(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("first"));
    ui.search("size", "3 lines in 2 files").press("down down");
    ui.press("secondary-a").type_text("//");
    ui.counts_lines("40 lines in 1 file");
    // Around the third line there would be five.
    assert_eq!(ui.preview_lines(), ["1 // 1", "2 // 2", "3 // 3"]);
}

#[gpui_kit::test]
fn a_search_with_too_many_lines_says_it_stopped(cx: &mut TestAppContext) {
    let dir = project_dir("many");
    fs::write(dir.join("many"), "word\n".repeat(1500)).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.search("word", "first 1,000 lines");
}

#[gpui_kit::test]
fn escape_closes_the_search_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("escape"));
    ui.search("size", "3 lines in 2 files").press("escape");
    assert!(!ui.shows("text-search"));
    assert_eq!(ui.press("down").targets(), ["build.log"]);
}

#[gpui_kit::test]
fn the_search_key_does_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("field"));
    for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
        ui.press(opens).press("secondary-shift-f");
        assert!(!ui.shows("text-search"), "{opens}");
        ui.press("escape");
    }
}

#[gpui_kit::test]
fn searching_can_be_given_a_key_and_run_from_the_palette(cx: &mut TestAppContext) {
    let settings = "[keys]\nsearch_inside_files = \"F9\"\n";
    let mut ui = Ui::open_in_set(cx, project_dir("commands"), settings);
    ui.press("f9");
    assert!(ui.shows("text-search"));
    ui.press("escape").press("secondary-shift-p");
    ui.type_text("search inside").press("enter");
    assert!(ui.shows("text-search"));
}

#[gpui_kit::test]
fn the_search_fits_a_small_window_with_its_match_in_the_preview(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("small"));
    // As low as `resize` makes it.
    let window = size(px(700.), px(400.));
    ui.resize(700.).search("//", "40 lines in 1 file");
    let popup = ui.label_bounds("text-search");
    assert!(popup.right() <= window.width, "{popup:?}");
    assert!(popup.bottom() <= window.height, "{popup:?}");
    let count = ui.label_bounds("search-count");
    assert!(count.bottom() <= popup.bottom(), "{count:?} in {popup:?}");
    ui.press("escape").press("secondary-shift-f");
    ui.type_text("size::of").counts_lines("1 line in 1 file");
    assert!(ui.preview_lines().contains(&MAIN_LINE.into()));
}

#[gpui_kit::test]
fn a_click_in_a_pane_closes_the_search_and_opening_it_again_brings_it_back(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open_in(cx, project_dir("outside"));
    ui.activate().search("size", "3 lines in 2 files");
    // In the pane, left of the popup.
    ui.click_at(point(px(30.), px(200.)));
    assert!(!ui.shows("text-search"));
    ui.press("secondary-shift-f");
    assert_eq!(ui.label_of("search-text"), "size");
    assert_eq!(ui.label_of("search-count"), "3 lines in 2 files");
}

#[gpui_kit::test]
fn a_search_closed_before_it_ran_comes_back_without_the_lines_before_it(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("early"));
    ui.search("size", "3 lines in 2 files");
    ui.press("secondary-a").type_text("nothing").press("escape");
    ui.press("secondary-shift-f");
    assert_eq!(ui.label_of("search-text"), "nothing");
    assert_eq!(ui.line_rows(), Vec::<String>::new());
    assert_eq!(ui.label_of("search-count"), "stopped");
    ui.press("f5").counts_lines("1 line in 1 file");
}

#[gpui_kit::test]
fn the_search_stays_open_while_spud_is_in_the_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("back"));
    ui.activate().search("size", "3 lines in 2 files");
    ui.switch_away_and_back();
    assert!(ui.shows("text-search"));
    ui.type_text("::of").counts_lines("1 line in 1 file");
}
