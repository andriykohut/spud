//! The finder, which searches under a pane's folder.

use super::*;

/// The finder's key line, as spud shows it.
const FINDER_KEYS: &str = if cfg!(target_os = "macos") {
    "⏎ go to · ⌘⏎ show in pane · ⌘I all files"
} else {
    "Enter go to · Ctrl+Enter show in pane · Ctrl+I all files"
};

/// A small project: code, notes, a build folder its `.gitignore` skips,
/// and a hidden file.
fn project_dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("spud-finder-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for (path, text) in [
        ("crates/app/src/pane.rs", ""),
        ("crates/app/src/panes.rs", ""),
        ("docs/app/panel-notes.md", ""),
        ("target/debug/pane.rs", ""),
        (".gitignore", "target/\n"),
        (".env", ""),
    ] {
        let at = root.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }
    root
}

/// What the finder lists for a [`project_dir`] with nothing typed, as
/// written with `/`.
const PROJECT_ROWS: [&str; 8] = [
    "crates/",
    "crates/app/",
    "crates/app/src/",
    "crates/app/src/pane.rs",
    "crates/app/src/panes.rs",
    "docs/",
    "docs/app/",
    "docs/app/panel-notes.md",
];

/// `path`, written with `/`, with the OS's separators.
fn os_path(path: &str) -> String {
    path.replace('/', std::path::MAIN_SEPARATOR_STR)
}

fn folder_name(dir: &Path) -> String {
    dir.file_name().unwrap().to_string_lossy().into_owned()
}

impl Ui<'_> {
    /// The finder's row `ix` as its label says it, or `None` past the
    /// last one drawn.
    fn found(&mut self, ix: usize) -> Option<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let row = window.try_find(("found", ix))?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
    }

    /// The finder's rows drawn, best first.
    fn found_rows(&mut self) -> Vec<String> {
        (0..).map_while(|ix| self.found(ix)).collect()
    }
}

#[gpui_kit::test]
fn the_find_key_lists_whats_under_the_panes_folder(cx: &mut TestAppContext) {
    let dir = project_dir("list");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p");
    assert_eq!(
        ui.label_of("finder"),
        format!("Find in {}", folder_name(&dir))
    );
    assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
    let mut rows = ui.found_rows();
    rows.sort();
    assert_eq!(rows, PROJECT_ROWS.map(os_path));
}

#[gpui_kit::test]
fn the_usual_search_key_finds_a_file_too(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "find-f");
    ui.press("secondary-f");
    assert!(ui.shows("finder"));
}

#[gpui_kit::test]
fn the_finder_searches_the_focused_panes_folder(cx: &mut TestAppContext) {
    let (left, right) = (project_dir("left"), project_dir("right"));
    let mut ui = Ui::open_pair(cx, left, right.clone());
    ui.press("tab secondary-p");
    assert_eq!(
        ui.label_of("finder"),
        format!("Find in {}", folder_name(&right))
    );
}

#[gpui_kit::test]
fn typing_narrows_to_the_best_matches(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("narrow"));
    ui.press("secondary-p").type_text("srcpane");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    assert_eq!(
        ui.found_rows(),
        [
            os_path("crates/app/src/pane.rs"),
            os_path("crates/app/src/panes.rs")
        ]
    );
}

#[gpui_kit::test]
fn a_big_folder_is_counted_by_the_thousand(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("spud-finder-{}-many", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    for i in 0..5000 {
        let at = dir.join(format!("d{}", i % 50)).join(format!("f{i}"));
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, "").unwrap();
    }
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-p");
    assert!(ui.counts("5,050 files"), "{}", ui.label_of("finder-count"));
}

#[gpui_kit::test]
fn a_folder_with_nothing_to_find_says_so(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("spud-finder-{}-empty", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-p");
    assert!(
        ui.counts("Nothing here to find"),
        "{}",
        ui.label_of("finder-count")
    );
    // The list stays blank: the count line says it, not the Kit's own "No results found."
    assert!(ui.shows("finder-blank"));
}

#[gpui_kit::test]
fn escape_closes_the_finder_and_keys_reach_the_list_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("escape"));
    let targets = ui.press("secondary-p escape down").targets();
    assert!(!ui.shows("finder"));
    assert_eq!(targets, ["docs"]);
}

#[gpui_kit::test]
fn the_find_key_does_nothing_from_a_name_field_or_a_prompt(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("field"));
    for opens in ["f2", "secondary-l", "secondary-shift-n", "shift-delete"] {
        ui.press(opens).press("secondary-p");
        assert!(!ui.shows("finder"), "{opens}");
        ui.press("escape");
    }
}

#[gpui_kit::test]
fn find_a_file_can_be_given_a_key_and_run_from_the_palette(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(
        cx,
        project_dir("commands"),
        "[keys]\nfind_a_file = \"F9\"\n",
    );
    ui.press("f9");
    assert!(ui.shows("finder"));
    ui.press("escape");
    ui.press("secondary-shift-p")
        .type_text("find a file")
        .press("enter");
    assert!(ui.shows("finder"));
}

/// `dir`'s `crates/app/src`, as a [`project_dir`] has it.
fn src_of(dir: &Path) -> PathBuf {
    dir.join("crates").join("app").join("src")
}

#[gpui_kit::test]
fn enter_on_a_file_puts_the_cursor_on_it_in_its_folder(cx: &mut TestAppContext) {
    let dir = project_dir("file");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p").type_text("srcpane");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    ui.press("enter");
    assert!(!ui.shows("finder"));
    assert_eq!(ui.left("pane-path"), src_of(&dir).display().to_string());
    assert_eq!(ui.targets(), ["pane.rs"]);
    assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
}

#[gpui_kit::test]
fn clicking_a_found_file_puts_the_cursor_on_it_in_its_folder(cx: &mut TestAppContext) {
    let dir = project_dir("click");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p").type_text("srcpane");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    let at = ui.label_bounds(("found", 0usize)).center();
    ui.activate().press_mouse(at).release_mouse(at);
    assert_eq!(ui.left("pane-path"), src_of(&dir).display().to_string());
    assert_eq!(ui.targets(), ["pane.rs"]);
}

#[gpui_kit::test]
fn enter_on_a_folder_takes_the_pane_there_and_back_returns(cx: &mut TestAppContext) {
    let dir = project_dir("folder");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p").type_text("docs/app/");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    assert_eq!(ui.found(0), Some(os_path("docs/app/")));
    ui.press("enter");
    let docs_app = dir.join("docs").join("app");
    assert_eq!(ui.left("pane-path"), docs_app.display().to_string());
    ui.press(BACK);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["crates"]);
}

#[gpui_kit::test]
fn the_show_key_puts_the_cursor_on_the_item_in_its_folder(cx: &mut TestAppContext) {
    let dir = project_dir("show");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p").type_text("docs/app/");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    ui.press("secondary-enter");
    assert!(!ui.shows("finder"));
    assert_eq!(ui.left("pane-path"), dir.join("docs").display().to_string());
    assert_eq!(ui.targets(), ["app"]);
}

#[gpui_kit::test]
fn an_item_gone_since_the_walk_says_so(cx: &mut TestAppContext) {
    let dir = project_dir("gone");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-p").type_text("srcpane");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    fs::remove_file(src_of(&dir).join("pane.rs")).unwrap();
    ui.press("enter");
    assert_eq!(
        ui.note(),
        format!("{} isn't there anymore", os_path("crates/app/src/pane.rs"))
    );
    assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
}

#[gpui_kit::test]
fn a_tab_shown_while_a_found_item_is_looked_for_stays_where_it_is(cx: &mut TestAppContext) {
    let dir = project_dir("found-race");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("secondary-t secondary-p").type_text("docs/app/");
    assert!(ui.counts("2 of 8"), "{}", ui.label_of("finder-count"));
    ui.press_now("enter");
    ui.press("ctrl-tab");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
}

#[gpui_kit::test]
fn enter_goes_to_an_odd_name_by_its_real_path(cx: &mut TestAppContext) {
    let dir = project_dir("odd");
    fs::write(dir.join("a [b] ö.txt"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-p").type_text("'[b]");
    assert!(ui.counts("1 of 9"), "{}", ui.label_of("finder-count"));
    ui.press("enter");
    assert_eq!(ui.targets(), ["a [b] ö.txt"]);
}

#[gpui_kit::test]
fn the_all_files_key_brings_back_what_was_skipped(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("all"));
    ui.press("secondary-p").type_text("pane");
    assert!(ui.counts("3 of 8"), "{}", ui.label_of("finder-count"));
    ui.press("secondary-i");
    // Five more: the build folder's three, which .gitignore skips, and two hidden files.
    assert!(
        ui.counts("4 of 13 · all files"),
        "{}",
        ui.label_of("finder-count")
    );
    assert!(ui.found_rows().contains(&os_path("target/debug/pane.rs")));
}

#[gpui_kit::test]
fn the_all_files_key_again_goes_back_to_the_settings(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("all-again"));
    ui.press("secondary-p")
        .type_text("pane")
        .press("secondary-i");
    assert!(ui.counts("4 of 13 · all files"));
    ui.press("secondary-i");
    assert!(ui.counts("3 of 8"), "{}", ui.label_of("finder-count"));
}

#[gpui_kit::test]
fn a_new_finder_starts_from_the_settings_again(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("all-new"));
    ui.press("secondary-p secondary-i");
    assert!(ui.counts("13 files · all files"));
    ui.press("escape").press("secondary-p");
    assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
}

#[gpui_kit::test]
fn skip_settings_apply_to_the_finder(cx: &mut TestAppContext) {
    let settings = "[find]\nuse_gitignore = false\nskip = [\"docs\"]\n";
    let mut ui = Ui::open_in_set(cx, project_dir("skip-set"), settings);
    ui.press("secondary-p");
    assert!(ui.counts("8 files"), "{}", ui.label_of("finder-count"));
    let mut rows = ui.found_rows();
    rows.sort();
    let expected = [
        "crates/",
        "crates/app/",
        "crates/app/src/",
        "crates/app/src/pane.rs",
        "crates/app/src/panes.rs",
        "target/",
        "target/debug/",
        "target/debug/pane.rs",
    ];
    assert_eq!(rows, expected.map(os_path));
}

#[gpui_kit::test]
fn showing_a_hidden_item_found_in_all_files_says_its_hidden(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("all-hidden"));
    ui.press("secondary-p secondary-i").type_text("'.env");
    assert!(
        ui.counts("1 of 13 · all files"),
        "{}",
        ui.label_of("finder-count")
    );
    ui.press("secondary-enter");
    assert_eq!(ui.note(), ".env is hidden");
}

#[gpui_kit::test]
fn the_finder_fits_a_narrow_window_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(cx, project_dir("narrow-box"), "[look]\ntext_size = 20\n");
    ui.resize(600.).press("secondary-p");
    let finder = ui.label_bounds("finder");
    assert!(
        finder.left() >= px(0.) && finder.right() <= px(600.),
        "{finder:?}"
    );
}

#[gpui_kit::test]
fn the_key_line_names_the_finders_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, project_dir("keys"));
    ui.press("secondary-p");
    assert_eq!(ui.label_of("finder-keys"), FINDER_KEYS);
}
