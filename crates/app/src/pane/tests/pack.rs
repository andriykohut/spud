//! Packing items into a new archive: the pack bar, its format and its name,
//! and undoing a pack.

use super::*;

#[gpui_kit::test]
fn alt_p_packs_the_cursor_item_into_a_zip_in_the_other_pane(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-alt-p");
    let zip = ui.other.join("dir.zip");
    ui.press("alt-p");
    assert_eq!(ui.label_of("pane-pack"), "Pack dir into");
    assert_eq!(field_text(&mut ui), ui.other_folder(&[]) + "dir.zip");
    ui.type_text("x");
    assert_eq!(field_text(&mut ui), ui.other_folder(&[]) + "x.zip");
    ui.press("escape").press("alt-p enter");
    let names: Vec<String> = archive::list(&zip.join("dir"), Sort::default(), true)
        .unwrap()
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["inner.txt"]);
    assert_eq!(
        ui.label_of("job-said"),
        format!("pack dir into {}: done", zip.display())
    );
}

#[gpui_kit::test]
fn alt_p_inside_an_archive_gives_the_read_only_note(cx: &mut TestAppContext) {
    let mut ui = inside_photos(cx, "pack-inside");
    ui.press("alt-p");
    assert_eq!(ui.note(), "photos.zip can't be changed; extract first");
    assert!(!ui.shows("pane-bar"));
}

#[gpui_kit::test]
fn several_marked_items_are_named_after_the_folder(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-several");
    ui.press("insert down insert alt-p");
    let folder = ui.dir.file_name().unwrap().to_string_lossy().into_owned();
    let text = field_text(&mut ui);
    assert!(text.ends_with(&format!("{folder}.zip")), "{text}");
}

#[gpui_kit::test]
fn tab_cycles_the_format_by_rewriting_the_ending(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-tab");
    ui.press("alt-p");
    for ending in ["dir.tar.gz", "dir.tar.zst", "dir.7z", "dir.zip"] {
        ui.press("tab");
        let text = field_text(&mut ui);
        assert!(text.ends_with(ending), "{text}");
        if ending == "dir.tar.gz" {
            assert_eq!(ui.label_of("pane-format"), "format: tar.gz");
        }
    }
    ui.press("shift-tab");
    let text = field_text(&mut ui);
    assert!(text.ends_with("dir.7z"), "{text}");
}

#[gpui_kit::test]
fn a_name_that_isnt_a_pack_format_is_refused_until_tab(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-rar");
    let to = ui.other_folder(&[]) + "x.rar";
    ui.press("alt-p secondary-a").type_text(&to);
    assert_eq!(
        ui.label_of("name-problem"),
        "Pick zip, tar.gz, tar.zst or 7z (Tab)"
    );
    assert!(
        !ui.shows("pane-format"),
        "no format while the name has none"
    );
    ui.press("enter");
    assert!(ui.shows("pane-bar"), "the bar stays");
    assert_eq!(
        fs::read_dir(&ui.other).unwrap().count(),
        0,
        "nothing written"
    );
    ui.press("tab");
    let text = field_text(&mut ui);
    assert!(text.ends_with("x.rar.zip"), "{text}");
    assert!(!ui.shows_problem());
}

#[gpui_kit::test]
fn a_taken_name_is_refused_in_the_bar(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-taken");
    fs::write(ui.other.join("dir.zip"), "old").unwrap();
    ui.press("alt-p");
    assert_eq!(
        ui.label_of("name-problem"),
        "It's already there; type a new name"
    );
    ui.press("enter");
    assert!(ui.shows("pane-bar"), "the bar stays");
    assert_eq!(ui.other_says("dir.zip"), "old");
}

#[gpui_kit::test]
fn alt_p_into_a_pane_inside_an_archive_gives_the_read_only_note(cx: &mut TestAppContext) {
    let other = empty_dir("pack-into-archive-to");
    zip_in(&other, "more.zip", &[("x.txt", b"x")]);
    let mut ui = Ui::open_pair(cx, sample_dir("pack-into-archive"), other);
    ui.press("tab enter tab");
    assert_eq!(ui.other_listed(), ["x.txt"]);
    ui.press("alt-p");
    assert_eq!(ui.note(), "more.zip can't be changed; extract first");
    assert!(!ui.shows("pane-bar"));
    assert_eq!(
        fs::read_dir(&ui.other).unwrap().count(),
        1,
        "nothing packed"
    );
}

#[gpui_kit::test]
fn undo_sends_the_new_archive_to_the_bin(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-undo");
    let _cleanup = BinCleanup(ui.other.clone());
    let zip = ui.other.join("dir.zip");
    ui.press("alt-p enter").wait();
    assert!(zip.is_file());
    ui.press("secondary-z");
    assert!(!zip.exists());
    assert!(binned_names(&ui.other).contains(&"dir.zip".to_string()));
    assert_eq!(
        ui.note(),
        format!("Undid pack of dir into {}", zip.display())
    );
}

#[gpui_kit::test]
fn tab_keeps_the_name_selected(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-tab-selection");
    ui.press("alt-p tab").type_text("x");
    assert_eq!(field_text(&mut ui), ui.other_folder(&[]) + "x.tar.gz");
    assert!(!ui.shows_problem());
}

#[gpui_kit::test]
fn a_name_that_is_only_an_ending_or_names_a_folder_is_refused(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "pack-no-name");
    ui.press("alt-p");
    for name in [".zip".into(), format!("a.zip{}", std::path::MAIN_SEPARATOR)] {
        let to = ui.other_folder(&[]) + &name;
        ui.press("secondary-a").type_text(&to);
        assert_eq!(ui.label_of("name-problem"), "Type a name", "{to}");
    }
}
