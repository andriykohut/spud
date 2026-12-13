//! Comparing two files side by side.

use super::*;

#[gpui_kit::test]
fn two_marked_files_are_compared_and_escape_goes_back(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "compare-marks");
    fs::write(
        ui.dir.join("a.txt"),
        "one
two
three
",
    )
    .unwrap();
    fs::write(
        ui.dir.join("b.txt"),
        "one
2
three
",
    )
    .unwrap();
    ui.press("down insert insert").compare();
    assert_eq!(
        ui.label_of("compare-title"),
        "a.txt ↔ b.txt · 14 B ↔ 12 B · +1 −1"
    );
    ui.press("escape");
    assert!(!ui.shows("compare"));
    ui.press("insert");
    assert_eq!(ui.targets(), ["a.txt", "b.txt", "c.txt"]);
}

#[gpui_kit::test]
fn without_two_marks_the_files_under_both_cursors_are_compared(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "compare-cursors");
    fs::write(
        ui.dir.join("b.txt"),
        "same
",
    )
    .unwrap();
    fs::write(
        ui.other.join("x.txt"),
        "same
",
    )
    .unwrap();
    ui.other_pane.update(ui.cx, Pane::reload);
    ui.wait().press("down down tab").compare();
    assert_eq!(ui.label_of("compare-title"), "b.txt ↔ x.txt · 5 B ↔ 5 B");
    assert_eq!(ui.label_of("compare-said"), "The files are identical");
}

#[gpui_kit::test]
fn a_folder_under_a_cursor_is_not_compared(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "compare-folder");
    fs::write(ui.other.join("x.txt"), "").unwrap();
    ui.other_pane.update(ui.cx, Pane::reload);
    ui.wait().compare();
    assert!(!ui.shows("compare"));
    assert_eq!(
        ui.note(),
        "Mark two files to compare, or put each pane's cursor on one"
    );
}

#[gpui_kit::test]
fn f7_and_shift_f7_go_to_the_next_and_previous_change(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "compare-changes");
    let old: String = (1..=1000)
        .map(|n| {
            format!(
                "line {n}
"
            )
        })
        .collect();
    let new = (1..=9).fold(old.clone(), |text, n| {
        text.replace(
            &format!(
                "line {}
",
                n * 100
            ),
            "changed
",
        )
    });
    fs::write(ui.dir.join("a.txt"), old).unwrap();
    fs::write(ui.dir.join("b.txt"), new).unwrap();
    ui.press("down insert insert").compare().press("f7");
    assert_eq!(ui.top_compared_line(), Some(100));
    ui.press("f7");
    assert_eq!(ui.top_compared_line(), Some(200));
    ui.press("shift-f7");
    assert_eq!(ui.top_compared_line(), Some(100));
}
