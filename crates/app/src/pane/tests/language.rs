//! spud in another language: the settings' pick applies at once, with no restart. These tests
//! switch the process's language, so each runs alone in a process of its own.

use super::*;
use spud_core::{
    i18n::{Language, text},
    settings::LANGUAGE,
};

impl Ui<'_> {
    /// The settings screen's first page's name, as it's shown.
    fn first_page(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let page = window.try_find(("settings-page", 0usize));
                page.and_then(|p| p.label().map(str::to_owned))
                    .unwrap_or_default()
            })
            .unwrap()
    }

    /// The hint the settings screen's search shows while it's empty.
    fn search_hint(&mut self) -> String {
        self.cx.read(|cx| {
            let workspace = self.workspace.read(cx);
            let (screen, _) = workspace.settings.as_ref().expect("the settings are open");
            screen
                .read(cx)
                .search
                .read(cx)
                .presentation()
                .placeholder()
                .to_string()
        })
    }

    /// Whether the in-window menu bar has a menu titled `title`.
    fn has_menu(&mut self, title: &str) -> bool {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                window
                    .within("app-menu-bar")
                    .try_find_by_label(title)
                    .is_some()
            })
            .unwrap()
    }
}

#[test]
fn a_language_pick_applies_at_once() {
    crate::run_alone("pane::tests::language::switching_the_language");
}

#[gpui_kit::test]
#[ignore = "switches the process's language; runs through a_language_pick_applies_at_once"]
fn switching_the_language(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "language");
    ui.press("secondary-,");
    // A problem in the file is worded again in the new language.
    ui.edit_settings("[files]\nshow_hidden = 3\n[general]\nlanguage = \"uk\"\n");
    assert!(
        ui.until(|ui| ui.first_page() == "Загальні"),
        "{}",
        ui.first_page()
    );
    let warning = ui.label_of("settings-warning");
    assert!(warning.contains("це true або false"), "{warning}");
    assert_eq!(
        ui.search_hint(),
        text(Language::Ukrainian, "settings-search", None)
    );
    let rows = ui.settings_rows();
    assert!(rows.iter().any(|r| r.starts_with("Мова: ")), "{rows:?}");
    ui.type_text("language");
    let rows = ui.settings_rows();
    assert!(
        rows.iter().any(|r| r.starts_with("Мова: ")),
        "the English name finds it: {rows:?}"
    );
    assert!(ui.has_menu("Файл"), "the menu bar is in Ukrainian");
    ui.press("escape escape");
    ui.press("secondary-shift-p").type_text("hidden");
    let wanted = text(Language::Ukrainian, "cmd-show-or-hide-hidden-files", None);
    let found = ui.command(0).unwrap_or_default();
    assert!(
        found.starts_with(&wanted),
        "the English name finds {wanted}: {found}"
    );
    // The first Esc clears what's typed.
    ui.press("escape escape");
    ui.edit_settings("[general]\nlanguage = \"en\"\n");
    assert!(ui.until(|ui| ui.has_menu("File")), "back in English");
    ui.press("secondary-,");
    assert_eq!(ui.first_page(), "General");
}

#[test]
fn the_panes_and_jobs_speak_the_language_picked() {
    crate::run_alone("pane::tests::language::panes_and_jobs_in_ukrainian");
}

#[gpui_kit::test]
#[ignore = "switches the process's language; runs through the_panes_and_jobs_speak_the_language_picked"]
fn panes_and_jobs_in_ukrainian(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "language-panes");
    ui.edit_settings("[general]\nlanguage = \"uk\"\n");
    assert!(ui.until(|ui| ui.has_menu("Файл")), "in Ukrainian");
    assert_eq!(ui.icons()[0], "папка", "what a screen reader says of dir");
    let files = ui.files_elsewhere(&["x.txt", "y.txt", "z.txt"]);
    let at = ui.on_row(0);
    ui.drop_files(&files, at);
    let note = ui.note();
    assert!(note.starts_with("Скопійовано 3 елементи до dir"), "{note}");
    // A file copied onto a folder of its name waits in the conflict list.
    fs::create_dir(ui.other.join("a.txt")).unwrap();
    ui.press("down alt-c enter secondary-j");
    let row = ui.conflict(0).unwrap_or_default();
    assert!(row.contains("папка"), "{row}");
}

#[test]
fn names_follow_the_alphabet_of_the_language_picked() {
    crate::run_alone("pane::tests::language::names_in_ukrainian_order");
}

#[gpui_kit::test]
#[ignore = "switches the process's language; runs through names_follow_the_alphabet_of_the_language_picked"]
fn names_in_ukrainian_order(cx: &mut TestAppContext) {
    let dir = sample_dir("language-order");
    for name in ["Ґава.txt", "Гора.txt"] {
        fs::write(dir.join(name), "").unwrap();
    }
    let mut ui = Ui::open_in(cx, dir);
    // Ґ is a kind of Г in English, its own letter after Г in Ukrainian, where Cyrillic goes first.
    let english = [
        "dir",
        "a.txt",
        "b.txt",
        "c.txt",
        "d.txt",
        "e.txt",
        "Ґава.txt",
        "Гора.txt",
    ];
    assert_eq!(ui.listed(), english);
    // Picked in the app, as the settings screen does; with the clock standing still, the folder
    // watcher can't list the folder again in the new order.
    let ukrainian = Value::Choice(2);
    ui.cx.update(|cx| Store::set(&LANGUAGE, ukrainian, cx));
    ui.cx.run_until_parked();
    let ukrainian = [
        "dir",
        "Гора.txt",
        "Ґава.txt",
        "a.txt",
        "b.txt",
        "c.txt",
        "d.txt",
        "e.txt",
    ];
    assert_eq!(ui.listed(), ukrainian);
}
