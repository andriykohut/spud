//! Inside an archive: going in and out, what's refused, passwords, preview and
//! opening copies.

use super::*;

/// A fresh folder holding only `photos.zip`, which holds `2024/beach.jpg` and `notes.txt`.
fn photos_dir(name: &str) -> PathBuf {
    let dir = empty_dir(name);
    zip_in(
        &dir,
        "photos.zip",
        &[("2024/beach.jpg", b"jpg"), ("notes.txt", b"hi")],
    );
    dir
}

#[gpui_kit::test]
fn enter_on_a_zip_lists_what_is_inside(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, photos_dir("zip-enter"));
    ui.press("enter");
    assert_eq!(ui.listed(), ["2024", "notes.txt"]);
    let status = ui.left("pane-summary");
    assert!(status.contains("inside photos.zip, read-only"), "{status}");
    assert_eq!(ui.left_bounds("pane-free"), None, "no free space is told");
}

#[gpui_kit::test]
fn the_status_line_inside_a_lone_bz2_leaves_out_the_size_it_does_not_know(cx: &mut TestAppContext) {
    let dir = empty_dir("status-lone-bz2");
    // A lone .bz2 records no size, and listing it reads none of it.
    fs::write(dir.join("notes.txt.bz2"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter");
    let inside = "inside notes.txt.bz2, read-only";
    assert_eq!(ui.left("pane-summary"), format!("1 item · {inside}"));
    ui.press("insert");
    assert_eq!(ui.left("pane-summary"), format!("1 marked · {inside}"));
}

#[gpui_kit::test]
fn backspace_at_the_top_of_an_archive_leaves_it_onto_the_archive(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-leave");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("backspace");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["photos.zip"]);
}

#[gpui_kit::test]
fn back_and_forward_go_in_and_out_of_an_archive(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-history");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("enter");
    assert_eq!(ui.listed(), ["beach.jpg"]);
    ui.press(BACK).press(BACK);
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    ui.press(FORWARD);
    assert_eq!(
        ui.left("pane-path"),
        dir.join("photos.zip").display().to_string()
    );
    assert_eq!(ui.note(), "", "nothing on the way counts as gone");
}

#[gpui_kit::test]
fn enter_on_an_archive_inside_an_archive_opens_it(cx: &mut TestAppContext) {
    let dir = empty_dir("zip-nested");
    let inner = zipped(&[("deep.txt", b"deep")]);
    zip_in(&dir, "photos.zip", &[("inner.zip", &inner)]);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("enter");
    assert_eq!(ui.listed(), ["deep.txt"]);
    let shown = ui.cx.read(|cx| ui.pane.read(cx).dir().to_path_buf());
    assert!(
        shown.ends_with("photos.zip/inner.zip"),
        "{}",
        shown.display()
    );
    let status = ui.left("pane-summary");
    assert!(status.contains("inside inner.zip, read-only"), "{status}");
}

#[gpui_kit::test]
fn enter_on_a_rar_still_opens_it_in_its_app(cx: &mut TestAppContext) {
    let dir = empty_dir("rar");
    fs::write(dir.join("x.rar"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter");
    assert_eq!(crate::opener::opened(), [dir.join("x.rar")]);
}

#[gpui_kit::test]
fn an_archive_removed_while_inside_sends_the_pane_up(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-removed");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("enter").watching();
    fs::remove_file(dir.join("photos.zip")).unwrap();
    assert!(ui.until(|ui| ui.left("pane-path") == dir.display().to_string()));
    assert_eq!(ui.note(), t!("note-archive-removed", name = "photos.zip"));
}

#[gpui_kit::test]
fn an_archive_rewritten_without_the_folder_names_the_folder(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-rewritten");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("enter").watching();
    zip_in(&dir, "photos.zip", &[("notes.txt", b"hi")]);
    let zip = dir.join("photos.zip").display().to_string();
    assert!(ui.until(|ui| ui.left("pane-path") == zip));
    assert_eq!(ui.note(), "2024 was removed");
}

#[gpui_kit::test]
fn a_folder_gone_from_a_changed_archive_sends_the_pane_up_inside_it(cx: &mut TestAppContext) {
    let dir = empty_dir("zip-folder-gone");
    let items: &[(&str, &[u8])] = &[("2024/beach.jpg", b"jpg"), ("2024/old/x.jpg", b"x")];
    zip_in(&dir, "photos.zip", items);
    let mut ui = Ui::open_in(cx, dir.clone());
    let year = dir.join("photos.zip").join("2024");
    ui.go(&year.join("old")).watching();
    zip_in(&dir, "photos.zip", &[("2024/beach.jpg", b"jpg")]);
    assert!(ui.until(|ui| ui.left("pane-path") == year.display().to_string()));
    assert_eq!(ui.listed(), ["beach.jpg"]);
    assert_eq!(ui.note(), "old was removed");
}

#[gpui_kit::test]
fn a_broken_archive_says_why(cx: &mut TestAppContext) {
    let dir = empty_dir("zip-broken");
    fs::write(dir.join("bad.zip"), "nope").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter");
    let why = ui.left("pane-error");
    assert!(why.starts_with("Couldn't read bad.zip"), "{why}");
    assert!(!ui.shows("pane-password"));
}

#[gpui_kit::test]
fn going_to_a_path_or_a_bookmark_inside_an_archive_lists_it(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-go-to");
    let mut ui = Ui::open_in(cx, dir.clone());
    let inside = dir.join("photos.zip").join("2024");
    ui.press("secondary-l")
        .type_text(&inside.display().to_string())
        .press("enter");
    assert_eq!(ui.listed(), ["beach.jpg"]);
    ui.go(&dir.join("photos.zip"));
    assert_eq!(ui.listed(), ["2024", "notes.txt"]);
    assert_eq!(ui.note(), "");
}

#[gpui_kit::test]
fn going_to_a_file_inside_an_archive_puts_the_cursor_on_it(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-go-to-file");
    let mut ui = Ui::open_in(cx, dir.clone());
    let folder = dir.join("photos.zip").join("2024");
    ui.press("secondary-l")
        .type_text(&folder.join("beach.jpg").display().to_string())
        .press("enter");
    assert_eq!(ui.left("pane-path"), folder.display().to_string());
    assert_eq!(ui.targets(), ["beach.jpg"]);
}

#[gpui_kit::test]
fn reveal_inside_an_archive_shows_the_archive_file(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "zip-reveal");
    ui.press(REVEAL_KEY);
    assert_eq!(crate::opener::revealed(), [ui.dir.join("photos.zip")]);
}

#[gpui_kit::test]
fn an_archive_opens_in_a_new_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, photos_dir("zip-new-tab"));
    let name = ui.name();
    ui.press("secondary-enter");
    assert_eq!(ui.tabs(), [name, "photos.zip (shown)".into()]);
    assert_eq!(ui.listed(), ["2024", "notes.txt"]);
}

#[gpui_kit::test]
fn a_place_under_a_broken_archive_still_says_it_is_inside_it(cx: &mut TestAppContext) {
    let dir = empty_dir("zip-broken-under");
    fs::write(dir.join("bad.zip"), "nope").unwrap();
    let mut ui = Ui::open_in(cx, dir.clone());
    let under = dir.join("bad.zip").join("inner.zip");
    ui.press("secondary-l")
        .type_text(&under.display().to_string())
        .press("enter");
    let why = ui.left("pane-error");
    assert!(why.starts_with("Couldn't read bad.zip"), "{why}");
    let status = ui.left("pane-summary");
    assert!(status.contains("inside bad.zip, read-only"), "{status}");
}

/// What a command that would change `photos.zip` says instead.
const READ_ONLY: &str = "photos.zip can't be changed; extract first";

#[gpui_kit::test]
fn keys_that_would_change_an_archive_say_so_and_change_nothing(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "zip-keys");
    let zip = ui.dir.join("photos.zip");
    let before = fs::read(&zip).unwrap();
    for key in [
        "delete",
        "shift-delete",
        "f2",
        "secondary-shift-n",
        "alt-m",
        "secondary-x",
        "secondary-v",
    ] {
        // Copying the paths, which works inside an archive, changes the note before each key.
        ui.press(workspace::COPY_PATHS).press(key);
        assert_eq!(ui.note(), READ_ONLY, "{key}");
        assert_eq!(ui.prompt(), "", "{key}");
        assert!(!ui.shows("pane-bar"), "{key}");
    }
    assert_eq!(fs::read(&zip).unwrap(), before);
}

/// Runs Extract here in the focused pane, as its key, menu item and palette command do.
fn extract_here(ui: &mut Ui) {
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.dispatch_action(Box::new(ExtractHere), cx)
        })
        .unwrap();
    ui.wait();
}

/// The text in the field that has the focus; empty if none has it.
fn field_text(ui: &mut Ui) -> String {
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            let elements = window.elements();
            let field = elements
                .iter()
                .find(|e| e.role().is_some() && e.focused() == Some(true))?;
            Some(field.value()?.to_owned())
        })
        .unwrap()
        .unwrap_or_default()
}

#[gpui_kit::test]
fn alt_c_inside_an_archive_extracts_to_the_other_pane(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "extract-alt-c");
    ui.press("alt-c");
    assert_eq!(ui.label_of("pane-transfer"), "Extract a.txt to");
    ui.press("enter");
    assert_eq!(ui.other_says("a.txt"), "a");
}

#[gpui_kit::test]
fn alt_x_inside_extracts_the_marked_items(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "extract-marked");
    ui.press("insert insert alt-x enter");
    assert_eq!(ui.other_says("a.txt"), "a");
    assert_eq!(ui.other_says("b.txt"), "b");
}

#[gpui_kit::test]
fn alt_x_on_an_archive_extracts_it_whole_into_the_folder_typed(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, photos_dir("extract-whole"));
    ui.press("alt-x");
    assert_eq!(field_text(&mut ui), ui.other_folder(&[]));
    ui.press("enter");
    let photos = ui.other.join("photos");
    assert_eq!(
        fs::read(photos.join("2024").join("beach.jpg")).unwrap(),
        b"jpg"
    );
    assert_eq!(fs::read(photos.join("notes.txt")).unwrap(), b"hi");
    let to = ui.other.display().to_string();
    assert_eq!(
        ui.label_of("job-said"),
        format!("extract photos.zip to {to}: done")
    );
}

#[gpui_kit::test]
fn extract_here_puts_one_top_level_item_straight_in(cx: &mut TestAppContext) {
    let dir = empty_dir("extract-here-one");
    zip_in(&dir, "web.zip", &[("site/index.html", b"<p>")]);
    let mut ui = Ui::open_in(cx, dir);
    extract_here(&mut ui);
    let page = ui.dir.join("site").join("index.html");
    assert_eq!(fs::read(page).unwrap(), b"<p>");
    assert!(!ui.exists("web"), "no folder named after the archive");
}

#[gpui_kit::test]
fn alt_x_on_a_file_that_isnt_an_archive_says_so(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "extract-not-archive");
    ui.press("down alt-x");
    assert_eq!(ui.note(), "a.txt isn't an archive spud can open");
    assert!(!ui.shows("pane-bar"));
}

#[gpui_kit::test]
fn a_destination_inside_an_archive_is_refused_in_the_extract_bar(cx: &mut TestAppContext) {
    let other = empty_dir("extract-into-archive-to");
    zip_in(&other, "more.zip", &[("x.txt", b"x")]);
    let mut ui = Ui::open_pair(cx, photos_dir("extract-into-archive"), other);
    ui.press("tab enter tab");
    assert_eq!(ui.other_listed(), ["x.txt"]);
    ui.press("alt-x");
    assert_eq!(ui.note(), "more.zip can't be changed; extract first");
    assert!(!ui.shows("pane-bar"));
    assert_eq!(
        fs::read_dir(&ui.other).unwrap().count(),
        1,
        "nothing extracted"
    );
}

#[gpui_kit::test]
fn extracting_from_a_locked_zip_asks_for_the_password_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, locked_zip_dir("extract-locked"));
    ui.press("alt-x enter");
    assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
    assert!(!ui.shows("jobs-strip"));
    assert_eq!(ui.other_says("s.txt"), "");
    ui.type_text("secret").press("enter");
    assert_eq!(ui.other_says("s.txt"), "hush");
}

#[gpui_kit::test]
fn escape_on_the_extract_password_queues_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, locked_zip_dir("extract-locked-escape"));
    ui.press("alt-x enter");
    assert!(ui.shows("pane-password"));
    ui.press("escape");
    assert!(!ui.shows("pane-password"));
    assert!(!ui.shows("jobs-strip"));
    assert_eq!(fs::read_dir(&ui.other).unwrap().count(), 0);
}

#[gpui_kit::test]
fn escape_on_a_later_extract_password_forgets_the_one_given(cx: &mut TestAppContext) {
    let dir = empty_dir("extract-password-abandoned");
    locked_7z_at(&dir.join("a.7z"), "a-secret", &[("a.txt", b"a")]);
    locked_7z_at(&dir.join("b.7z"), "b-secret", &[("b.txt", b"b")]);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("insert insert");
    extract_here(&mut ui);
    ui.type_text("a-secret").press("enter");
    assert_eq!(ui.label_of("pane-password"), "b.7z needs a password");
    ui.press("escape");
    ui.press("secondary-l")
        .type_text(&dir.join("a.7z").display().to_string())
        .press("enter");
    assert_eq!(ui.label_of("pane-password"), "a.7z needs a password");
}

#[gpui_kit::test]
fn extract_here_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "extract-here-inside");
    extract_here(&mut ui);
    assert_eq!(ui.note(), READ_ONLY);
    assert_eq!(ui.names_on_disk(), ["photos.zip"]);
}

#[gpui_kit::test]
fn a_clash_while_extracting_waits_in_the_conflict_list(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "extract-clash");
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("alt-c enter").press("secondary-j");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(row.starts_with("a.txt"), "{row}");
    ui.press("o");
    assert_eq!(ui.other_says("a.txt"), "a");
    assert_eq!(binned_names(&ui.other), ["a.txt"]);
}

#[gpui_kit::test]
fn a_clash_while_extracting_a_whole_archive_names_the_item_alone(cx: &mut TestAppContext) {
    let dir = empty_dir("extract-whole-clash");
    zip_in(&dir, "a.zip", &[("a.txt", b"new")]);
    let mut ui = Ui::open_in(cx, dir);
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui.press("secondary-a alt-x enter secondary-j");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(row.starts_with("a.txt: new"), "{row}");
}

#[gpui_kit::test]
fn the_row_menu_inside_an_archive_greys_out_what_would_change_it(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "zip-row-menu");
    let row = ui.on_row(0);
    ui.menu_at(row);
    assert_eq!(
        ui.disabled_items(),
        [
            "Move to the other pane",
            "Cut",
            "Paste",
            "Rename",
            &t!("cmd-delete"),
            "Delete permanently"
        ]
    );
    ui.press("escape");
    let below = ui.below_rows();
    ui.menu_at(below);
    assert_eq!(ui.disabled_items(), ["New folder", "Paste"]);
}

#[gpui_kit::test]
fn the_row_menu_on_an_archive_offers_both_extracts(cx: &mut TestAppContext) {
    let dir = photos_dir("extract-menu");
    fs::write(dir.join("a.txt"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    let row = ui.on_row(1);
    let items = ui.menu_at(row);
    assert_eq!(
        &items[items
            .iter()
            .position(|i| i == "Move to the other pane")
            .unwrap()
            + 1..][..2],
        ["Extract here", "Extract to\u{2026}"]
    );
}

#[gpui_kit::test]
fn the_row_menu_on_a_plain_file_offers_no_extract(cx: &mut TestAppContext) {
    let dir = photos_dir("extract-menu-plain");
    fs::write(dir.join("a.txt"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    let row = ui.on_row(0);
    let items = ui.menu_at(row);
    assert!(!items.iter().any(|i| i.starts_with("Extract")), "{items:?}");
}

#[gpui_kit::test]
fn the_row_menu_inside_an_archive_offers_extract_to_only(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "extract-menu-inside");
    let row = ui.on_row(0);
    let items = ui.menu_at(row);
    let extracts: Vec<_> = items.iter().filter(|i| i.starts_with("Extract")).collect();
    assert_eq!(extracts, ["Extract to\u{2026}"]);
}

#[gpui_kit::test]
fn copying_into_a_pane_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let other = empty_dir("zip-copy-in-to");
    zip_in(&other, "photos.zip", &[("a.txt", b"a"), ("b.txt", b"b")]);
    let mut ui = Ui::open_pair(cx, sample_dir("zip-copy-in"), other);
    ui.press("tab enter tab");
    assert_eq!(ui.other_listed(), ["a.txt", "b.txt"]);
    ui.press("down insert");
    for key in ["alt-c", "alt-m"] {
        ui.press(key);
        assert!(!ui.shows("pane-bar"), "{key}");
        assert_eq!(ui.left("pane-note"), READ_ONLY, "{key}");
    }
}

#[gpui_kit::test]
fn a_destination_typed_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "zip-copy-typed");
    zip_in(&ui.other, "photos.zip", &[("a.txt", b"a")]);
    let to = ui.other_folder(&["photos.zip", "2024"]);
    ui.press("down alt-c secondary-a").type_text(&to);
    assert_eq!(ui.label_of("name-problem"), READ_ONLY);
    ui.press("enter");
    assert!(!ui.shows("jobs-strip"));
}

#[gpui_kit::test]
fn a_new_folder_typed_inside_an_archive_is_refused(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, photos_dir("zip-new-folder-typed"));
    let zip = ui.dir.join("photos.zip");
    let before = fs::read(&zip).unwrap();
    ui.press("secondary-shift-n").type_text("photos.zip/2024");
    assert_eq!(ui.label_of("name-problem"), READ_ONLY);
    ui.press("enter");
    assert_eq!(fs::read(&zip).unwrap(), before);
}

#[gpui_kit::test]
fn files_dropped_inside_an_archive_are_refused(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "zip-drop");
    let zip = ui.dir.join("photos.zip");
    let before = fs::read(&zip).unwrap();
    let files = ui.files_elsewhere(&["x.txt"]);
    let at = ui.below_rows();
    ui.drop_files(&files, at);
    assert!(!ui.shows("jobs-strip"));
    assert_eq!(ui.note(), READ_ONLY);
    assert_eq!(fs::read(&zip).unwrap(), before);
}

#[gpui_kit::test]
fn files_over_a_pane_inside_an_archive_light_nothing_and_say_nothing(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, photos_dir("zip-drop-hover"));
    ui.press("enter");
    let files = ui.files_elsewhere(&["x.txt"]);
    let folder = ui.on_row(0);
    ui.hover_files(&files, folder);
    assert!(ui.lit_for_drop().is_empty());
    assert!(!ui.outlined());
    assert_eq!(ui.drop_hint(), "");
}

#[gpui_kit::test]
fn compare_inside_an_archive_says_to_extract_first(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "zip-compare");
    ui.press("insert insert").compare();
    assert!(!ui.shows("compare"));
    assert_eq!(ui.note(), "Extract them first to compare them");
}

#[gpui_kit::test]
fn two_archive_files_still_compare_as_files(cx: &mut TestAppContext) {
    let dir = photos_dir("zip-compare-files");
    zip_in(&dir, "more.zip", &[("x.txt", b"x")]);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("insert insert").compare();
    assert!(ui.shows("compare"));
}

/// Writes `dir/names-locked.7z`, whose names and contents are locked with the password
/// "secret"; it holds `hello.txt`.
fn locked_7z(dir: &Path) {
    locked_7z_at(
        &dir.join("names-locked.7z"),
        "secret",
        &[("hello.txt", b"hi")],
    );
}

/// Writes `path`, a 7z whose names and contents are locked with `password`, holding `items`,
/// each a path inside it and its bytes.
fn locked_7z_at(path: &Path, password: &str, items: &[(&str, &[u8])]) {
    let mut sz = sevenz_rust2::ArchiveWriter::create(path).unwrap();
    sz.set_content_methods(vec![
        sevenz_rust2::encoder_options::AesEncoderOptions::new(password.into()).into(),
        sevenz_rust2::EncoderMethod::LZMA2.into(),
    ]);
    for (name, bytes) in items {
        sz.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(*bytes))
            .unwrap();
    }
    sz.finish().unwrap();
}

/// A fresh folder holding only `outer.7z`, locked with "outer-secret", which holds
/// `inner.7z`, locked with "inner-secret", which holds `hello.txt`.
fn nested_locked_dir(name: &str) -> PathBuf {
    let dir = empty_dir(name);
    let inner = dir.join("inner.7z");
    locked_7z_at(&inner, "inner-secret", &[("hello.txt", b"hi")]);
    let bytes = fs::read(&inner).unwrap();
    fs::remove_file(&inner).unwrap();
    locked_7z_at(
        &dir.join("outer.7z"),
        "outer-secret",
        &[("inner.7z", &bytes)],
    );
    dir
}

#[gpui_kit::test]
fn going_from_a_locked_7z_to_another_asks_only_for_its_password(cx: &mut TestAppContext) {
    let dir = empty_dir("password-two");
    locked_7z_at(&dir.join("a.7z"), "a-secret", &[("a.txt", b"a")]);
    locked_7z_at(&dir.join("b.7z"), "b-secret", &[("b.txt", b"b")]);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").type_text("a-secret").press("enter");
    assert_eq!(ui.listed(), ["a.txt"]);
    ui.press("secondary-l")
        .type_text(&dir.join("b.7z").display().to_string())
        .press("enter");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["b.7z"]);
    assert_eq!(ui.label_of("pane-password"), "b.7z needs a password");
}

#[gpui_kit::test]
fn a_tab_switched_to_inside_a_locked_7z_asks_for_the_password_next_to_it(cx: &mut TestAppContext) {
    let dir = empty_dir("password-tab");
    let elsewhere = dir.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    locked_7z(&dir);
    let other = empty_dir("password-tab-to");
    let tabs = vec![
        tab_state(&elsewhere),
        tab_state(&dir.join("names-locked.7z")),
    ];
    let start = Start {
        panes: [PaneTabs { tabs, shown: 0 }, one(tab_state(&other))],
        focused: 0,
        window: None,
        hidden_update: None,
    };
    let mut ui = Ui::open_started(cx, dir.clone(), other, start, false, "");
    ui.press("ctrl-tab");
    assert_eq!(ui.left("pane-path"), dir.display().to_string());
    assert_eq!(ui.targets(), ["names-locked.7z"]);
    assert_eq!(
        ui.label_of("pane-password"),
        "names-locked.7z needs a password"
    );
}

#[gpui_kit::test]
fn a_locked_7z_inside_a_locked_7z_takes_both_passwords(cx: &mut TestAppContext) {
    let dir = nested_locked_dir("password-nested");
    let mut ui = Ui::open_in(cx, dir.clone());
    let inner = dir.join("outer.7z").join("inner.7z");
    ui.press("secondary-l")
        .type_text(&inner.display().to_string())
        .press("enter");
    assert_eq!(ui.label_of("pane-password"), "outer.7z needs a password");
    ui.type_text("outer-secret").press("enter");
    assert_eq!(ui.label_of("pane-password"), "inner.7z needs a password");
    ui.type_text("inner-secret").press("enter");
    assert_eq!(ui.listed(), ["hello.txt"]);
    assert_eq!(ui.note(), "", "the outer archive's password is still known");
}

#[gpui_kit::test]
fn going_to_a_file_inside_a_locked_archive_puts_the_cursor_on_it(cx: &mut TestAppContext) {
    let dir = empty_dir("password-go-to-file");
    let locked = dir.join("locked.7z");
    let items: &[(&str, &[u8])] = &[("docs/a.txt", b"a"), ("docs/secret.txt", b"hush")];
    locked_7z_at(&locked, "secret", items);
    let mut ui = Ui::open_in(cx, dir);
    let docs = locked.join("docs");
    ui.press("secondary-l")
        .type_text(&docs.join("secret.txt").display().to_string())
        .press("enter");
    assert_eq!(ui.label_of("pane-password"), "locked.7z needs a password");
    ui.type_text("secret").press("enter");
    assert_eq!(ui.left("pane-path"), docs.display().to_string());
    assert_eq!(ui.targets(), ["secret.txt"]);
}

#[gpui_kit::test]
fn going_to_a_path_inside_a_locked_7z_inside_a_locked_7z_lands_there(cx: &mut TestAppContext) {
    let dir = nested_locked_dir("password-nested-go-to");
    let mut ui = Ui::open_in(cx, dir.clone());
    let inner = dir.join("outer.7z").join("inner.7z");
    ui.press("secondary-l")
        .type_text(&inner.join("hello.txt").display().to_string())
        .press("enter");
    assert_eq!(ui.label_of("pane-password"), "outer.7z needs a password");
    ui.type_text("outer-secret").press("enter");
    assert_eq!(ui.label_of("pane-password"), "inner.7z needs a password");
    ui.type_text("inner-secret").press("enter");
    assert_eq!(ui.left("pane-path"), inner.display().to_string());
    assert_eq!(ui.targets(), ["hello.txt"]);
}

#[gpui_kit::test]
fn going_forward_into_a_locked_archive_puts_the_cursor_back_after_the_password(
    cx: &mut TestAppContext,
) {
    let dir = empty_dir("password-forward");
    let items: &[(&str, &[u8])] = &[("a.txt", b"a"), ("b.txt", b"b")];
    locked_7z_at(&dir.join("names-locked.7z"), "secret", items);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").type_text("secret").press("enter");
    ui.press("down").press(BACK).press(FORWARD);
    assert_eq!(
        ui.label_of("pane-password"),
        "names-locked.7z needs a password"
    );
    ui.type_text("secret").press("enter");
    assert_eq!(ui.targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn going_forward_again_after_escape_on_the_password_bar_keeps_the_cursor(cx: &mut TestAppContext) {
    let dir = empty_dir("password-forward-escape");
    let items: &[(&str, &[u8])] = &[("a.txt", b"a"), ("b.txt", b"b")];
    locked_7z_at(&dir.join("names-locked.7z"), "secret", items);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").type_text("secret").press("enter");
    ui.press("down").press(BACK).press(FORWARD).press("escape");
    ui.press(FORWARD).type_text("secret").press("enter");
    assert_eq!(ui.targets(), ["b.txt"]);
}

#[gpui_kit::test]
fn entering_a_7z_with_locked_names_asks_for_the_password(cx: &mut TestAppContext) {
    let dir = empty_dir("password-ask");
    locked_7z(&dir);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter");
    assert_eq!(
        ui.label_of("pane-password"),
        "names-locked.7z needs a password"
    );
    ui.type_text("secret").press("enter");
    assert_eq!(ui.listed(), ["hello.txt"]);
    assert!(!ui.shows("pane-password"));
}

#[gpui_kit::test]
fn a_wrong_password_keeps_the_bar_and_says_so(cx: &mut TestAppContext) {
    let dir = empty_dir("password-wrong");
    locked_7z(&dir);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").type_text("nope").press("enter");
    assert_eq!(ui.label_of("pane-password"), "That's not the password");
    assert_eq!(ui.listed(), ["names-locked.7z"], "the pane stays outside");
}

#[gpui_kit::test]
fn escape_on_the_password_bar_stays_outside(cx: &mut TestAppContext) {
    let dir = empty_dir("password-escape");
    let inner = dir.join("inner");
    fs::create_dir(&inner).unwrap();
    locked_7z(&inner);
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("enter").press("escape");
    assert_eq!(ui.left("pane-path"), inner.display().to_string());
    assert_eq!(ui.targets(), ["names-locked.7z"]);
    assert!(!ui.shows("pane-password"));
    ui.press(BACK);
    assert_eq!(
        ui.left("pane-path"),
        dir.display().to_string(),
        "back goes where it went before the archive"
    );
}

#[gpui_kit::test]
fn the_password_field_hides_what_is_typed(cx: &mut TestAppContext) {
    let dir = empty_dir("password-masked");
    locked_7z(&dir);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").type_text("secret");
    assert!(ui.shows("pane-password"));
    // The painted glyphs aren't recorded for tests; a masked field also keeps its text from
    // screen readers, which see it as a password field.
    let field = ui
        .cx
        .update_window(ui.window, |_, window, cx| {
            window.render_frame(cx);
            let elements = window.elements();
            let field = elements
                .iter()
                .find(|e| e.role().is_some() && e.focused() == Some(true))?;
            Some((field.role(), field.value().map(str::to_owned)))
        })
        .unwrap();
    assert_eq!(field, Some((Some(Role::PasswordInput), None)));
}

/// A fresh folder holding only `photos.zip`, which holds `docs` with two files of 3 B in all,
/// `notes.md` with "# Hi", and `pic.png`, a 1×1 picture.
fn previews_dir(name: &str) -> PathBuf {
    let dir = empty_dir(name);
    let mut png = Vec::new();
    image::RgbImage::new(1, 1)
        .write_to(&mut io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    zip_in(
        &dir,
        "photos.zip",
        &[
            ("docs/a.txt", b"1"),
            ("docs/b.txt", b"22"),
            ("notes.md", b"# Hi"),
            ("pic.png", &png),
        ],
    );
    dir
}

/// A fresh folder holding only `s.zip`, whose one file, `s.txt` holding "hush", is encrypted
/// with the password "secret".
fn locked_zip_dir(name: &str) -> PathBuf {
    use std::io::Write as _;
    let dir = empty_dir(name);
    let mut zip = zip::ZipWriter::new(fs::File::create(dir.join("s.zip")).unwrap());
    let options = zip::write::SimpleFileOptions::default()
        .with_aes_encryption(zip::AesMode::Aes256, "secret");
    zip.start_file("s.txt", options).unwrap();
    zip.write_all(b"hush").unwrap();
    zip.finish().unwrap();
    dir
}

/// Asserts that `opened` is one temporary copy of `photos.zip`'s `notes.md`, outside `dir`.
fn is_copy_of_notes(opened: &[PathBuf], dir: &Path) {
    let [copy] = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(copy.file_name().unwrap(), "notes.md");
    assert!(!copy.starts_with(dir), "{}", copy.display());
    assert_eq!(fs::read(copy).unwrap(), b"# Hi");
}

#[gpui_kit::test]
fn space_previews_a_text_file_inside_an_archive(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, previews_dir("preview-text"));
    ui.press("enter").press("down").press("space").press("tab");
    assert_eq!(ui.viewer_text("notes.md").as_deref(), Some("# Hi"));
    let title = ui.viewer_title();
    assert!(title.starts_with("notes.md · 4 B"), "{title}");
}

#[gpui_kit::test]
fn space_on_a_folder_inside_an_archive_shows_its_card_with_what_is_inside(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, previews_dir("preview-folder"));
    ui.press("enter").press("space");
    let card = ui.card();
    assert!(card.contains(&"Kind: Folder".to_string()), "{card:?}");
    assert_eq!(card.last().map(String::as_str), Some("2 items, 3 B"));
}

#[gpui_kit::test]
fn space_shows_a_picture_inside_an_archive(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, previews_dir("preview-picture"));
    ui.press("enter").press("down").press("down").press("space");
    assert!(ui.shows("viewer-picture"));
    let title = ui.viewer_title();
    assert!(title.starts_with("pic.png"), "{title}");
}

#[gpui_kit::test]
fn enter_opens_a_temporary_copy_and_says_so(cx: &mut TestAppContext) {
    let dir = previews_dir("open-copy");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("down").press("enter");
    is_copy_of_notes(&crate::opener::opened(), &dir);
    assert_eq!(
        ui.note(),
        "Opened a temporary copy; changes won't go back into photos.zip"
    );
}

#[gpui_kit::test]
fn enter_on_a_file_being_extracted_says_so_and_opens_it_once(cx: &mut TestAppContext) {
    let dir = previews_dir("open-copy-once");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter").press("down").press_now("enter");
    assert_eq!(ui.note(), "Extracting notes.md...");
    ui.press_now("enter").wait();
    is_copy_of_notes(&crate::opener::opened(), &dir);
    assert_eq!(
        ui.note(),
        "Opened a temporary copy; changes won't go back into photos.zip"
    );
}

#[gpui_kit::test]
fn space_on_a_huge_picture_inside_an_archive_shows_its_card_without_extracting_it(
    cx: &mut TestAppContext,
) {
    let dir = empty_dir("preview-huge-picture");
    // A picture the zip says is about 4 GiB unpacked: the size its central directory records,
    // 24 bytes into the file's record there.
    let mut zip = zipped(&[("huge.png", b"png")]);
    let record = zip.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    zip[record + 24..record + 28].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
    fs::write(dir.join("photos.zip"), zip).unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").press("space");
    assert!(!ui.shows("viewer-picture"));
    let card = ui.card();
    assert_eq!(
        card.last().map(String::as_str),
        Some("Extract it first to preview it"),
        "{card:?}"
    );
}

#[gpui_kit::test]
fn space_on_a_picture_of_unknown_size_inside_an_archive_shows_its_card(cx: &mut TestAppContext) {
    let dir = empty_dir("preview-unknown-picture");
    // A lone .gz records no size, and listing it reads none of it.
    fs::write(dir.join("pic.png.gz"), "").unwrap();
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").press("space");
    let card = ui.card();
    assert_eq!(
        card.last().map(String::as_str),
        Some("Extract it first to preview it"),
        "{card:?}"
    );
}

#[gpui_kit::test]
fn open_with_on_a_file_inside_an_archive_opens_a_temporary_copy(cx: &mut TestAppContext) {
    crate::opener::offer(vec![program("TextEdit", true)]);
    let dir = previews_dir("open-with-copy");
    let mut ui = Ui::open_in(cx, dir.clone());
    ui.press("enter");
    ui.menu_on(1);
    ui.pick("Open with…").press("enter");
    let opened = crate::opener::opened_with();
    let [(paths, app)] = &opened[..] else {
        panic!("{opened:?}");
    };
    assert_eq!(app, "/Apps/TextEdit");
    is_copy_of_notes(paths, &dir);
    assert_eq!(
        ui.note(),
        "Opened a temporary copy; changes won't go back into photos.zip"
    );
}

#[gpui_kit::test]
fn previewing_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, locked_zip_dir("preview-locked"));
    ui.press("enter").press("space");
    assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
    assert!(!ui.shows("viewer"));
    ui.type_text("secret").press("enter");
    assert_eq!(ui.viewer_text("s.txt").as_deref(), Some("hush"));
}

#[gpui_kit::test]
fn open_with_on_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
    crate::opener::offer(vec![program("TextEdit", true)]);
    let mut ui = Ui::open_in(cx, locked_zip_dir("open-with-locked"));
    ui.press("enter");
    ui.menu_on(0);
    ui.pick("Open with…").press("enter");
    assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
    assert!(crate::opener::opened_with().is_empty());
    ui.type_text("secret").press("enter");
    let opened = crate::opener::opened_with();
    let [(paths, app)] = &opened[..] else {
        panic!("{opened:?}");
    };
    assert_eq!(app, "/Apps/TextEdit");
    let [copy] = &paths[..] else {
        panic!("{paths:?}");
    };
    assert_eq!(fs::read(copy).unwrap(), b"hush");
}

#[gpui_kit::test]
fn opening_an_encrypted_file_asks_for_the_password_first(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in(cx, locked_zip_dir("open-locked"));
    ui.press("enter").press("enter");
    assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
    assert_eq!(crate::opener::opened(), Vec::<PathBuf>::new());
    ui.type_text("secret").press("enter");
    let opened = crate::opener::opened();
    let [copy] = &opened[..] else {
        panic!("{opened:?}");
    };
    assert_eq!(fs::read(copy).unwrap(), b"hush");
}

/// A pane inside `s.zip`, whose password was typed for an extraction that left its `s.txt`
/// waiting in the jobs drawer as a conflict with an `s.txt` in the right pane, and the pane left
/// the archive.
fn extraction_waiting_after_leaving<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    let mut ui = Ui::open_in(cx, locked_zip_dir(name));
    fs::write(ui.other.join("s.txt"), "old").unwrap();
    ui.press("enter").press("alt-c enter");
    ui.type_text("secret").press("enter");
    ui.press("secondary-j escape backspace");
    ui
}

#[gpui_kit::test]
fn a_job_keeps_the_password_after_the_pane_leaves_the_archive(cx: &mut TestAppContext) {
    let mut ui = extraction_waiting_after_leaving(cx, "extract-password-kept");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("secondary-j o");
    assert_eq!(ui.other_says("s.txt"), "hush");
}

#[gpui_kit::test]
fn a_password_is_forgotten_once_the_job_that_needed_it_is_done(cx: &mut TestAppContext) {
    let mut ui = extraction_waiting_after_leaving(cx, "extract-password-forgotten");
    let _cleanup = BinCleanup(ui.other.clone());
    ui.press("secondary-j o escape");
    assert_eq!(ui.other_says("s.txt"), "hush");
    ui.press("enter").press("alt-c enter");
    assert_eq!(ui.label_of("pane-password"), "s.zip needs a password");
}

#[cfg(any(windows, target_os = "linux"))]
#[gpui_kit::test]
fn ctrl_z_deletes_for_good_an_extracted_file_that_cant_go_to_the_bin(cx: &mut TestAppContext) {
    let dir = without_bin("extract-undo-no-bin");
    fs::remove_dir_all(&dir).unwrap();
    fs::create_dir(&dir).unwrap();
    zip_in(&dir, "photos.zip", &[("a.txt", b"a"), ("b.txt", b"b")]);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("enter").press("alt-c enter");
    assert_eq!(ui.other_says("a.txt"), "a");
    ui.press("secondary-z");
    assert!(!ui.other.join("a.txt").exists());
    assert!(ui.note().starts_with("Undid"), "{}", ui.note());
}
