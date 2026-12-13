//! How the window fits in what it shows: the title bar, the footer's hints, and
//! columns and text that give way when room runs out.

use super::*;

/// Test windows report a system frame, and on Linux spud then draws no bar of its own.
#[gpui_kit::test]
fn the_window_draws_its_own_title_bar_unless_linux_gives_a_frame(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "title-bar");
    assert_eq!(ui.shows("title-bar"), !cfg!(target_os = "linux"));
}

#[gpui_kit::test]
fn the_footer_hints_at_five_commands_with_their_keys(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hints");
    let (alt, palette) = if cfg!(target_os = "macos") {
        ("⌥", "⇧⌘P")
    } else {
        ("Alt+", "Ctrl+Shift+P")
    };
    let hints: Vec<String> = (0..6usize).map(|ix| ui.left(("hint", ix))).collect();
    assert_eq!(
        hints,
        [
            "preview Space".to_string(),
            format!("copy {alt}C"),
            format!("move {alt}M"),
            format!("commands {palette}"),
            format!("keys {}", shown_key("?")),
            String::new(),
        ]
    );
}

#[gpui_kit::test]
fn the_hints_stay_while_the_jobs_drawer_has_the_focus(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "hints-drawer");
    ui.press("secondary-j");
    assert!(ui.shows("jobs-drawer"));
    assert_eq!(ui.left(("hint", 0usize)), "preview Space");
}

#[gpui_kit::test]
fn a_narrow_pane_drops_the_modified_column_then_the_size_column(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "narrow");
    assert_eq!(ui.columns(), [0, 1, 2]);
    assert_eq!(ui.resize(500.).columns(), [0, 1]);
    assert_eq!(ui.resize(300.).columns(), [0]);
    assert_eq!(ui.resize(1000.).columns(), [0, 1, 2]);
}

#[gpui_kit::test]
fn bigger_text_drops_columns_sooner(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "narrow-zoom");
    assert_eq!(ui.resize(800.).columns(), [0, 1, 2]);
    ui.press("secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-=");
    assert_eq!(ui.columns(), [0, 1]);
}

#[gpui_kit::test]
fn the_size_and_date_columns_grow_with_the_text(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "columns-grow");
    let widths = |ui: &mut Ui| {
        let mut width = |n: usize| ui.left_bounds(("sort-by", n)).unwrap().size.width;
        (width(1), width(2))
    };
    let (size, date) = widths(&mut ui);
    ui.press("secondary-= secondary-= secondary-= secondary-= secondary-= secondary-= secondary-=")
        .resize(2000.);
    let (bigger_size, bigger_date) = widths(&mut ui);
    assert!(bigger_size > size * 1.4, "{size:?} -> {bigger_size:?}");
    assert!(bigger_date > date * 1.4, "{date:?} -> {bigger_date:?}");
}

#[gpui_kit::test]
fn no_column_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "narrow-sizes");
    ui.press("secondary-- secondary-- secondary--");
    for size in 10..=20 {
        assert!(ui.settings_file().contains(&format!("text_size = {size}")) || size == 12);
        for width in [1000., 800., 600., 500., 400., 300.] {
            let last = *ui.resize(width).columns().last().unwrap();
            let header = ui.left_bounds(("sort-by", last)).unwrap();
            assert!(
                header.right() <= px(width / 2.),
                "text size {size}, window {width}: column {last} ends at {:?}",
                header.right()
            );
        }
        ui.press("secondary-=");
    }
}

#[gpui_kit::test]
fn a_pane_sorted_by_a_dropped_column_keeps_its_order(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "narrow-sort");
    for (name, size) in [("a.txt", 3), ("b.txt", 1), ("c.txt", 2)] {
        fs::write(ui.dir.join(name), "x".repeat(size)).unwrap();
    }
    ui.press("secondary-r").click_header(1);
    let by_size = ui.listed();
    ui.resize(300.).press("secondary-r");
    assert_eq!(ui.columns(), [0]);
    assert_eq!(ui.listed(), by_size);
}

#[gpui_kit::test]
fn the_footer_gives_up_hints_from_the_first_keeping_keys_and_commands_last(
    cx: &mut TestAppContext,
) {
    let mut ui = Ui::open(cx, "footer-narrow");
    let mut shown = Vec::new();
    for width in (60..=1000).rev().step_by(20) {
        shown.push(ui.resize(width as f32).hints());
    }
    assert_eq!(shown.first().unwrap(), &[0, 1, 2, 3, 4]);
    assert!(shown.last().unwrap().is_empty());
    for (wider, narrower) in shown.iter().zip(&shown[1..]) {
        assert!(
            narrower.len() <= wider.len() && wider.ends_with(narrower),
            "{wider:?} -> {narrower:?}"
        );
    }
}

#[gpui_kit::test]
fn no_hint_runs_past_the_window_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "footer-sizes");
    ui.press("secondary-- secondary-- secondary--");
    for size in 10..=20 {
        for width in [1000., 800., 600., 450., 300.] {
            let shown = ui.resize(width).hints();
            assert!(shown.iter().copied().eq(5 - shown.len()..5), "{shown:?}");
            for hint in shown {
                let right = ui.bounds_of(("hint", hint)).unwrap().right();
                assert!(
                    right <= px(width),
                    "text size {size}, window {width}: hint {hint} ends at {right:?}"
                );
            }
        }
        ui.press("secondary-=");
    }
}

#[gpui_kit::test]
fn no_name_or_position_runs_past_the_pane_at_any_text_size(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "names-sizes");
    let long = "a-long-file-name-that-no-narrow-pane-has-room-for-at-all.txt";
    fs::write(ui.dir.join(long), "x").unwrap();
    ui.press("secondary-r secondary-- secondary-- secondary--");
    let row = ui.listed().iter().position(|name| name == long).unwrap();
    for size in 10..=20 {
        for width in [1000., 600., 450., 350.] {
            ui.resize(width);
            let edge = px(width / 2.);
            let name = ui.left_bounds(("name", row)).unwrap().right();
            let position = ui.left_bounds("pane-position").unwrap().right();
            assert!(
                name <= edge,
                "text size {size}, window {width}: the name ends at {name:?}"
            );
            assert!(
                position <= edge,
                "text size {size}, window {width}: the position ends at {position:?}"
            );
        }
        ui.press("secondary-=");
    }
}

#[gpui_kit::test]
fn a_note_is_cut_only_once_the_summary_and_the_free_space_are_gone(cx: &mut TestAppContext) {
    let dir = sample_dir("note-narrow");
    let drives = drives_in(&dir, &["alpha"]);
    crate::drives::source::set_volumes(drives.clone());
    crate::drives::source::hold_eject(&drives[0].root);
    let mut ui = Ui::open_in(cx, dir);
    ui.press("secondary-shift-d").press("secondary-e");
    crate::drives::source::finish_eject(
        &drives[0].root,
        Err("a program has a file open on it".into()),
    );
    ui.wait();
    let whole = ui
        .resize(2000.)
        .left_bounds("pane-note")
        .unwrap()
        .size
        .width;
    let mut cut = false;
    for width in (200..=2000).rev().step_by(50) {
        ui.resize(width as f32);
        let note = ui.left_bounds("pane-note").unwrap().size.width;
        let rest = ["pane-summary", "pane-free"]
            .map(|id| ui.left_bounds(id).map_or(px(0.), |b| b.size.width));
        let position = ui.left_bounds("pane-position").unwrap();
        assert!(position.right() <= px(width as f32 / 2.), "window {width}");
        if note < whole - px(1.) {
            cut = true;
            assert!(
                rest.iter().all(|&w| w < px(1.)),
                "window {width}: the note is cut to {note:?} of {whole:?} beside {rest:?}"
            );
        }
    }
    assert!(cut, "the narrowest window cuts it");
}
