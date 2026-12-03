//! The vim set of keys, as someone using it meets it in the file list.

use super::*;
use spud_core::settings::KeySet;

/// Settings that turn the vim keys on.
const VIM: &str = "[general]\nkeys = \"vim\"\n";

/// [`Ui::open`] with the vim keys on.
fn vim<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    Ui::open_in_set(cx, sample_dir(name), VIM)
}

/// [`Ui::open_in`] with the vim keys on.
fn vim_in(cx: &mut TestAppContext, dir: PathBuf) -> Ui<'_> {
    Ui::open_in_set(cx, dir, VIM)
}

/// A fresh folder holding `count` empty files, `f00.txt` on.
fn many_items(name: &str, count: usize) -> PathBuf {
    let root = empty_dir(name);
    for n in 0..count {
        fs::write(root.join(format!("f{n:02}.txt")), "").unwrap();
    }
    root
}

/// A fresh empty folder, removed with the [`Ui`] that shows it.
fn empty_dir(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("spud-pane-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).unwrap();
    root
}

impl Ui<'_> {
    /// The set of keys the settings have on.
    fn key_set(&mut self) -> KeySet {
        self.cx.update(|cx| Store::get(cx).key_set())
    }

    /// The folder the pane shows.
    fn dir_shown(&mut self) -> PathBuf {
        self.cx.update(|cx| self.pane.read(cx).dir.clone())
    }

    /// How many rows the list shows at once.
    fn rows_shown(&mut self) -> usize {
        self.cx.update(|cx| {
            let pane = self.pane.read(cx);
            pane.table.read(cx).visible_range().rows().len()
        })
    }
}

#[gpui_kit::test]
fn r_renames_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-r");
    ui.press("down r").type_text("x").press("enter");
    assert!(ui.until(|ui| ui.exists("x.txt")));
}

#[gpui_kit::test]
fn the_explorer_letters_run_their_commands(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-letters");
    ui.press("down d");
    assert!(ui.until(|ui| !ui.exists("a.txt")), "d bins without asking");
    ui.press("u");
    assert!(ui.until(|ui| ui.exists("a.txt")), "u brings it back");
    ui.press("home down x");
    assert_eq!(ui.cut_rows(), ["a.txt"]);
    ui.press("a").type_text("made").press("enter");
    assert!(ui.until(|ui| ui.dir.join("made").is_dir()));
    ui.press("shift-d");
    assert!(!ui.prompt().is_empty(), "D asks first");
}

#[gpui_kit::test]
fn shift_p_previews_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-preview");
    ui.press("down shift-p");
    assert!(ui.shows("viewer"));
}

#[gpui_kit::test]
fn vim_letters_type_into_the_rename_field(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-field");
    ui.press("down r s j k d enter");
    assert!(ui.until(|ui| ui.exists("sjkd.txt")));
}

#[gpui_kit::test]
fn switching_back_to_default_puts_type_to_find_back(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-switch");
    ui.edit_settings("");
    assert!(ui.until(|ui| ui.key_set() == KeySet::Default));
    ui.press("c");
    assert_eq!(ui.targets(), ["c.txt"]);
    ui.edit_settings(VIM);
    assert!(ui.until(|ui| ui.key_set() == KeySet::Vim));
    ui.press("r").type_text("x").press("enter");
    assert!(ui.until(|ui| ui.exists("x.txt")), "r renames again");
}

#[gpui_kit::test]
fn an_unknown_vim_keys_name_is_a_problem(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(cx, sample_dir("vim-unknown"), "[vim_keys]\nfly = \"f\"\n");
    assert_eq!(
        ui.note(),
        "settings.toml line 2: `vim_keys.fly` isn't a command"
    );
}

#[gpui_kit::test]
fn the_footer_hints_the_vim_keys(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-hints");
    let hints: Vec<String> = (0..5usize).map(|i| ui.left(("hint", i))).collect();
    assert_eq!(
        hints,
        ["preview P", "copy c", "move m", "commands :", "keys ?"]
    );
}

#[gpui_kit::test]
fn the_palette_shows_sequences_whole(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-palette");
    ui.press(":").type_text("sort by size");
    assert_eq!(ui.command(0).unwrap(), "Sort by size s s");
}

#[gpui_kit::test]
fn j_and_k_move_and_take_a_count(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-jk");
    ui.press("j j");
    assert_eq!(ui.cursor_row(), Some(2));
    ui.press("3 j");
    assert_eq!(ui.cursor_row(), Some(5));
    ui.press("1 0 k");
    assert_eq!(ui.cursor_row(), Some(0));
    ui.press("0 j");
    assert_eq!(ui.cursor_row(), Some(1), "0 alone isn't a count");
}

#[gpui_kit::test]
fn gg_and_shift_g_go_to_the_ends_or_to_row_n(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-gg");
    ui.press("shift-g");
    assert_eq!(ui.cursor_row(), Some(5));
    ui.press("g g");
    assert_eq!(ui.cursor_row(), Some(0));
    ui.press("3 shift-g");
    assert_eq!(ui.cursor_row(), Some(2));
    ui.press("5 g g");
    assert_eq!(ui.cursor_row(), Some(4));
}

#[gpui_kit::test]
fn a_count_is_dropped_by_any_other_key(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-count-drop");
    ui.press("3 shift-r j");
    assert_eq!(ui.cursor_row(), Some(1));
}

#[gpui_kit::test]
fn h_and_minus_go_up_and_l_goes_in(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-hl");
    ui.press("l");
    assert!(ui.until(|ui| ui.dir_shown().ends_with("dir")));
    ui.press("h");
    assert!(ui.until(|ui| ui.targets() == ["dir"]));
    ui.press("l");
    assert!(ui.until(|ui| ui.dir_shown().ends_with("dir")));
    ui.press("-");
    assert!(ui.until(|ui| ui.targets() == ["dir"]));
}

#[gpui_kit::test]
fn half_pages_move_by_half_the_rows_shown(cx: &mut TestAppContext) {
    let mut ui = vim_in(cx, many_items("vim-half", 60));
    let shown = ui.rows_shown();
    assert!(shown > 4 && shown < 60, "{shown} rows shown");
    ui.press("ctrl-d");
    assert_eq!(ui.cursor_row(), Some(shown / 2));
    ui.press("ctrl-u");
    assert_eq!(ui.cursor_row(), Some(0));
}

#[gpui_kit::test]
fn a_page_moves_by_the_rows_shown(cx: &mut TestAppContext) {
    let mut ui = vim_in(cx, many_items("vim-page", 60));
    ui.press("ctrl-f");
    let down = ui.cursor_row().unwrap();
    assert!(down > 4, "moved {down}");
    ui.press("ctrl-b");
    assert_eq!(ui.cursor_row(), Some(0));
}

#[gpui_kit::test]
fn motions_do_nothing_in_an_empty_folder(cx: &mut TestAppContext) {
    let mut ui = vim_in(cx, empty_dir("vim-empty"));
    ui.press("j k g g shift-g ctrl-d ctrl-u 3 j");
    assert_eq!(ui.cursor_row(), None);
}

#[gpui_kit::test]
fn ctrl_o_goes_back_and_ctrl_i_forward(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-back");
    ui.press("l");
    assert!(ui.until(|ui| ui.dir_shown().ends_with("dir")));
    ui.press("ctrl-o");
    assert!(ui.until(|ui| !ui.dir_shown().ends_with("dir")));
    ui.press("ctrl-i");
    assert!(ui.until(|ui| ui.dir_shown().ends_with("dir")));
}

#[gpui_kit::test]
fn vim_keys_can_move_the_motions(cx: &mut TestAppContext) {
    let settings = format!("{VIM}[vim_keys]\ndown = \"e\"\n");
    let mut ui = Ui::open_in_set(cx, sample_dir("vim-own-motion"), &settings);
    ui.press("e");
    assert_eq!(ui.cursor_row(), Some(1));
    ui.press("j");
    assert_eq!(ui.cursor_row(), Some(1), "j no longer moves");
}

#[gpui_kit::test]
fn a_vim_command_in_keys_is_a_problem(cx: &mut TestAppContext) {
    let mut ui = Ui::open_in_set(cx, sample_dir("vim-name-in-keys"), "[keys]\ndown = \"j\"\n");
    assert_eq!(
        ui.note(),
        "settings.toml line 2: `keys.down` isn't a command"
    );
}

#[gpui_kit::test]
fn the_palette_offers_the_motions_only_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-palette-motion");
    ui.press(":").type_text("half a page down");
    assert!(ui.command(0).unwrap().starts_with("Half a page down"));
    drop(ui);
    let mut ui = Ui::open(cx, "vim-palette-motion-default");
    ui.press("secondary-shift-p").type_text("half a page down");
    assert_eq!(ui.command(0), None);
}

#[gpui_kit::test]
fn the_keys_page_lists_the_motions_only_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-keys-rows");
    ui.press("f1");
    assert!(
        ui.key_rows().iter().any(|r| r == "Down: j"),
        "{:?}",
        ui.key_rows()
    );
    drop(ui);
    let mut ui = Ui::open(cx, "vim-keys-rows-default");
    ui.press("f1");
    assert!(!ui.key_rows().iter().any(|r| r.starts_with("Down:")));
}
