//! The vim set of keys, as someone using it meets it in the file list.

use super::*;
use spud_core::settings::KeySet;

/// Settings that turn the vim keys on.
const VIM: &str = "[general]\nkeys = \"vim\"\n";

/// [`Ui::open`] with the vim keys on.
fn vim<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    Ui::open_in_set(cx, sample_dir(name), VIM)
}

/// [`Ui::open_pair`] with the vim keys on, both panes on sample folders.
fn vim_in_pair<'a>(cx: &'a mut TestAppContext, name: &str) -> Ui<'a> {
    let other = sample_dir(&format!("{name}-other"));
    Ui::open_pair_set(cx, sample_dir(name), other, VIM)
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

    /// Whether the right pane has the keys.
    fn other_has_focus(&mut self) -> bool {
        let other = self.other_pane.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                other.focus_handle(cx).contains_focused(window, cx)
            })
            .unwrap()
    }

    /// Which of the left pane's tabs is shown, counted from 0.
    pub(super) fn shown_tab(&mut self) -> usize {
        self.cx.update(|cx| self.pane.read(cx).shown)
    }

    /// The numbers in the gutter of `pane`'s rows, top row first.
    fn numbers_in(&mut self, pane: EntityId) -> Vec<String> {
        (0usize..)
            .map_while(|ix| {
                self.bounds_in(pane, ("number", ix))?;
                Some(self.label_in(pane, ("number", ix)))
            })
            .collect()
    }

    /// The numbers in the left pane's gutter.
    fn numbers(&mut self) -> Vec<String> {
        self.numbers_in(self.pane.entity_id())
    }

    /// The numbers in the right pane's gutter.
    fn other_numbers(&mut self) -> Vec<String> {
        self.numbers_in(self.other_pane.entity_id())
    }

    /// Whether the left pane's row `ix` shows the mark dot.
    fn dotted(&mut self, ix: usize) -> bool {
        self.bounds_in(self.pane.entity_id(), ("mark-dot", ix))
            .is_some()
    }

    /// The label of the command list's selected row; empty when none is.
    fn selected_command(&mut self) -> String {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                let row = elements.iter().find(|e| {
                    e.role() == Some(Role::ListBoxOption) && e.selected() == Some(true)
                })?;
                Some(row.label().unwrap_or_default().to_string())
            })
            .unwrap()
            .unwrap_or_default()
    }

    /// Whether the left pane's path field is open.
    fn path_field_open(&mut self) -> bool {
        self.cx.update(|cx| self.pane.read(cx).go_to.is_some())
    }

    /// Lets `time` pass, and what it starts run.
    fn advance(&mut self, time: Duration) -> &mut Self {
        self.cx.executor().advance_clock(time);
        self.cx.run_until_parked();
        self
    }

    /// The key popup's rows, each its key and what it does.
    fn key_menu_rows(&mut self) -> Vec<String> {
        self.cx
            .update_window(self.window, |_, window, cx| {
                window.render_frame(cx);
                let elements = window.elements();
                (0usize..)
                    .map_while(|ix| {
                        let id = ElementId::from(("key-menu-row", ix));
                        let row = elements.iter().find(|e| e.path().last() == Some(&id))?;
                        Some(row.label().unwrap_or_default().to_string())
                    })
                    .collect()
            })
            .unwrap()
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

#[gpui_kit::test]
fn tab_marks_and_moves_down_shift_tab_up(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-tab");
    ui.press("j tab tab");
    assert!(ui.left("pane-summary").starts_with("2 marked"));
    ui.press("shift-tab");
    assert_eq!(ui.cursor_row(), Some(2));
}

#[gpui_kit::test]
fn a_visual_range_is_what_commands_act_on(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("j shift-v j j");
    assert_eq!(ui.targets(), ["a.txt", "b.txt", "c.txt"]);
    assert!(ui.left("pane-summary").starts_with("3 in range"));
    ui.press("d");
    assert!(ui.until(|ui| !ui.listed().contains(&"b.txt".to_owned())));
    assert_eq!(ui.targets().len(), 1, "visual mode ended with the command");
}

#[gpui_kit::test]
fn v_again_leaves_visual_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-v");
    ui.press("j v j");
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    ui.press("v j");
    assert_eq!(ui.targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn tab_turns_a_range_into_marks(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-tab");
    ui.press("j v j tab");
    assert!(ui.left("pane-summary").starts_with("2 marked"));
}

#[gpui_kit::test]
fn marks_wait_out_a_visual_range(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-marks");
    ui.press("shift-g tab g g shift-v j");
    assert_eq!(ui.targets(), ["dir", "a.txt"]);
    ui.press("escape");
    assert_eq!(ui.targets(), ["e.txt"]);
}

#[gpui_kit::test]
fn r_on_a_range_opens_the_rename_list(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-r");
    ui.press("j shift-v j r");
    assert_eq!(ui.names(), "a.txt\nb.txt");
}

#[gpui_kit::test]
fn other_keys_end_visual_mode_first(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-end");
    ui.press("j shift-v j");
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    ui.press("shift-p");
    assert!(ui.viewer_title().starts_with("b.txt"));
    assert_eq!(ui.targets(), ["b.txt"], "the preview ended visual mode");
}

#[gpui_kit::test]
fn a_click_on_the_list_ends_visual_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-click");
    ui.press("j shift-v j");
    assert_eq!(ui.targets(), ["a.txt", "b.txt"]);
    ui.click(4, Modifiers::none());
    assert_eq!(ui.targets(), ["d.txt"]);
}

#[gpui_kit::test]
fn arrows_move_a_visual_range_too(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-arrows");
    ui.press("j shift-v down end");
    assert_eq!(ui.targets(), ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]);
}

#[gpui_kit::test]
fn a_range_shrinks_with_the_listing(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-shrink");
    // The folder watcher refreshes the listing: R would end visual mode.
    ui.press("shift-g shift-v k k");
    fs::remove_file(ui.dir.join("e.txt")).unwrap();
    assert!(ui.until(|ui| !ui.listed().contains(&"e.txt".to_owned())));
    assert_eq!(ui.targets(), ["c.txt", "d.txt"]);
}

#[gpui_kit::test]
fn ctrl_l_and_ctrl_h_pick_a_pane(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-panes");
    ui.press("ctrl-l");
    assert!(ui.other_has_focus());
    ui.press("ctrl-h");
    assert!(!ui.other_has_focus());
    ui.press("ctrl-w w");
    assert!(ui.other_has_focus());
}

#[gpui_kit::test]
fn y_and_p_copy_to_the_other_pane(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-yank");
    ui.press("j y ctrl-l p");
    assert!(ui.until(|ui| ui.other.join("a.txt").exists()));
}

#[gpui_kit::test]
fn the_leader_reaches_tabs_and_a_count_picks_one(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-tabs");
    ui.press("space tab tab space tab tab");
    assert_eq!(ui.tabs().len(), 3);
    ui.press("2 g t");
    assert_eq!(ui.shown_tab(), 1);
    ui.press("g t");
    assert_eq!(ui.shown_tab(), 2);
    ui.press("space tab d");
    assert_eq!(ui.tabs().len(), 2);
}

#[gpui_kit::test]
fn the_leader_moves_the_shown_tab(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-move-tab");
    let name = ui.name();
    ui.press("t space tab <");
    assert_eq!(ui.tabs(), ["dir (shown)".to_string(), name.clone()]);
    ui.press("space tab >");
    assert_eq!(ui.tabs(), [name, "dir (shown)".to_string()]);
}

#[gpui_kit::test]
fn the_leader_and_g_open_the_places(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-places");
    ui.press("space space");
    assert!(ui.shows("finder"));
    for search in ["space /", "space s g"] {
        ui.press("escape").press(search);
        assert!(ui.shows("text-search"), "{search}");
    }
    ui.press("escape").press("'");
    assert!(ui.shows("bookmark-picker"));
    ui.press("escape g l");
    assert!(ui.path_field_open());
}

#[gpui_kit::test]
fn space_starts_the_leader_keys_instead_of_previewing(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-space");
    ui.press("j space z");
    assert!(!ui.shows("viewer"));
}

#[test]
fn smartcase_ignores_case_until_a_capital_is_typed() {
    use crate::pane::vim::matches;
    assert!(matches("Budget 2026.xlsx", "budget"));
    assert!(matches("Budget 2026.xlsx", "get 20"));
    assert!(matches("Budget 2026.xlsx", "Bud"));
    assert!(!matches("budget.xlsx", "Bud"));
}

#[gpui_kit::test]
fn slash_jumps_as_you_type_and_enter_keeps_it(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-find");
    ui.press("/").type_text("c.t");
    assert_eq!(ui.targets(), ["c.txt"]);
    assert_eq!(ui.label_of("find-line"), "/c.t  1 of 1");
    ui.press("enter");
    assert!(!ui.shows("find-line"));
    assert_eq!(ui.targets(), ["c.txt"]);
}

#[gpui_kit::test]
fn escape_puts_the_cursor_back(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-find-esc");
    ui.press("j /").type_text("d.");
    assert_eq!(ui.targets(), ["d.txt"]);
    ui.press("escape");
    assert_eq!(ui.targets(), ["a.txt"]);
}

#[gpui_kit::test]
fn n_and_shift_n_step_through_matches_wrapping(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-find-n");
    ui.press("/").type_text("txt").press("enter");
    assert_eq!(ui.targets(), ["a.txt"]);
    ui.press("n n");
    assert_eq!(ui.targets(), ["c.txt"]);
    assert_eq!(ui.label_of("find-line"), "/txt  3 of 5");
    ui.press("shift-n shift-n shift-n");
    assert_eq!(ui.targets(), ["e.txt"], "wraps to the last");
    ui.press("n");
    assert_eq!(ui.targets(), ["a.txt"], "wraps to the first");
    ui.press("j");
    assert!(!ui.shows("find-line"), "the next key puts it away");
}

#[gpui_kit::test]
fn the_find_line_takes_letters_as_text(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-find-text");
    ui.press("/ d j k");
    assert_eq!(ui.label_of("find-line"), "/djk  no match");
    assert_eq!(ui.targets(), ["dir"]);
}

#[test]
fn a_match_splits_the_faded_part_around_it() {
    use crate::pane::vim::with_match;
    let faded = HighlightStyle {
        fade_out: Some(0.45),
        ..Default::default()
    };
    let lit = HighlightStyle {
        background_color: Some(gpui_kit::red()),
        ..Default::default()
    };
    let runs = |base, found| -> Vec<Range<usize>> {
        with_match(base, found)
            .into_iter()
            .map(|(r, _)| r)
            .collect()
    };
    // "budget.xlsx", its extension faded
    assert_eq!(runs(Some((6..11, faded)), Some((3..8, lit))), [3..8, 8..11]);
    assert_eq!(
        runs(Some((6..11, faded)), Some((7..9, lit))),
        [6..7, 7..9, 9..11]
    );
    assert_eq!(runs(Some((6..11, faded)), Some((0..3, lit))), [0..3, 6..11]);
    assert_eq!(runs(None, Some((0..3, lit))), vec![(0..3)]);
}

#[gpui_kit::test]
fn esc_drops_pending_keys_before_anything_else(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-esc-pending");
    ui.press("tab space escape");
    assert!(
        ui.left("pane-summary").starts_with("1 marked"),
        "marks stay"
    );
    ui.press("3 escape");
    assert!(
        ui.left("pane-summary").starts_with("1 marked"),
        "Esc took the count only"
    );
    ui.press("j");
    assert_eq!(ui.cursor_row(), Some(2), "the count went");
}

#[gpui_kit::test]
fn esc_leaves_visual_mode_then_clears_marks(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-esc-order");
    ui.press("tab shift-v j escape");
    assert!(ui.left("pane-summary").starts_with("1 marked"));
    ui.press("escape");
    assert!(ui.left("pane-summary").starts_with("6 items"));
}

#[gpui_kit::test]
fn the_footer_says_visual_and_shows_keys_typed(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-words");
    assert!(!ui.shows("mode-word"), "nothing in Normal mode");
    ui.press("shift-v");
    assert_eq!(ui.label_of("mode-word"), "VISUAL");
    ui.press("escape 3 g");
    assert_eq!(ui.label_of("typed-keys"), "3g");
}

#[gpui_kit::test]
fn esc_still_cancels_a_rename_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-esc-rename");
    ui.press("j r").type_text("zz").press("escape j");
    assert_eq!(ui.targets(), ["b.txt"], "the field closed and j moved");
    assert!(ui.exists("a.txt"));
}

#[gpui_kit::test]
fn space_shows_the_leader_keys_after_a_moment(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-menu");
    ui.press("space");
    assert!(!ui.shows("key-menu"), "not before the delay");
    ui.advance(Duration::from_millis(200));
    assert_eq!(ui.label_of("key-menu"), "SPACE");
    assert_eq!(ui.key_menu_rows()[0], "\u{2423} Find a file");
    assert!(ui.key_menu_rows().contains(&"Tab +tabs".to_string()));
    ui.press("f");
    assert_eq!(ui.label_of("key-menu"), "SPACE F");
    ui.press("escape");
    assert!(!ui.shows("key-menu"));
}

#[gpui_kit::test]
fn space_z_x_extracts_in_vim_keys(cx: &mut TestAppContext) {
    let dir = empty_dir("vim-extract");
    zip_in(&dir, "photos.zip", &[("notes.txt", b"hi")]);
    let mut ui = Ui::open_pair_set(cx, dir, sample_dir("vim-extract-other"), VIM);
    ui.press("space").advance(Duration::from_millis(200));
    assert!(ui.key_menu_rows().contains(&"z +archive".to_string()));
    ui.press("z");
    assert_eq!(ui.label_of("key-menu"), "SPACE Z");
    ui.press("escape space z x");
    assert!(ui.label_of("pane-transfer").starts_with("Extract"));
}

#[gpui_kit::test]
fn space_z_p_opens_the_pack_bar(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-pack");
    ui.press("space z p");
    assert!(ui.label_of("pane-pack").starts_with("Pack"));
}

#[gpui_kit::test]
fn shift_tab_still_steps_the_clash_policy_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-clash-back");
    let _cleanup = BinCleanup(ui.other.clone());
    fs::write(ui.dir.join("a.txt"), "new").unwrap();
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui.press("j c shift-tab enter");
    assert_eq!(
        ui.other_says("a (2).txt"),
        "new",
        "ask wraps back to keep both"
    );
}

#[gpui_kit::test]
fn esc_after_a_prefix_keeps_visual_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-cancel");
    ui.press("shift-v j g escape j");
    assert_eq!(ui.targets(), ["dir", "a.txt", "b.txt"]);
}

#[gpui_kit::test]
fn the_footer_speaks_for_the_pane_with_the_keys(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-words-pane");
    fs::write(ui.other.join("x.txt"), "").unwrap();
    ui.press("shift-v");
    let right = ui.other_pane.entity_id();
    assert!(ui.until(|ui| ui.bounds_in(right, ("row", 0usize)).is_some()));
    let row = ui.bounds_in(right, ("row", 0usize)).unwrap();
    ui.click_at(row.center());
    assert!(ui.other_has_focus());
    assert!(!ui.shows("mode-word"));
}

#[gpui_kit::test]
fn rows_count_from_the_cursor_and_the_cursor_row_shows_its_place(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-numbers");
    ui.press("j j");
    assert_eq!(ui.numbers(), ["2", "1", "3", "1", "2", "3"]);
}

#[gpui_kit::test]
fn the_other_pane_counts_from_its_own_cursor(cx: &mut TestAppContext) {
    let mut ui = vim_in_pair(cx, "vim-numbers-other");
    ui.press("j j");
    assert_eq!(ui.other_numbers()[..3], ["1", "1", "2"]);
}

#[gpui_kit::test]
fn a_marked_row_shows_by_colour_alone(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-numbers-marked");
    ui.press("tab");
    assert!(!ui.dotted(0));
}

#[gpui_kit::test]
fn the_numbers_sit_clear_of_the_icons(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-numbers-room");
    let pane = ui.pane.entity_id();
    let number = ui.bounds_in(pane, ("number", 0usize)).unwrap();
    let icon = ui.bounds_in(pane, ("icon", 0usize)).unwrap();
    assert!(number.right() <= icon.left(), "{number:?} {icon:?}");
}

#[gpui_kit::test]
fn default_mode_has_no_numbers_and_keeps_the_mark_dot(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "vim-numbers-default");
    ui.press("insert");
    assert!(ui.numbers().is_empty());
    assert!(ui.dotted(0));
}

#[gpui_kit::test]
fn the_preview_scrolls_and_closes_with_vim_keys(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-preview");
    let text: Vec<String> = (1..=300).map(|n| format!("Paragraph {n}.")).collect();
    fs::write(ui.dir.join("a.md"), text.join("\n\n")).unwrap();
    ui.pane.update(ui.cx, Pane::reload);
    ui.wait().press("j shift-p").press("j j j j");
    let shown = ui.painted();
    assert!(!shown.iter().any(|t| t == "Paragraph 1."), "{shown:?}");
    assert!(
        shown.iter().any(|t| t == "Paragraph 3."),
        "j moves by lines"
    );
    ui.press("g g ctrl-d ctrl-d");
    let two_halves = ui.painted();
    ui.press("g").advance(Duration::from_millis(200));
    assert!(
        !ui.shows("key-menu"),
        "no popup where no next key has a name"
    );
    ui.press("escape");
    assert!(ui.shows("viewer"), "Esc after g drops the g only");
    ui.press("g g ctrl-f");
    assert_eq!(ui.painted(), two_halves, "half a page twice is a page");
    ui.press("g g ctrl-d");
    assert_ne!(ui.painted(), two_halves);
    ui.press("q");
    assert!(!ui.shows("viewer"));
}

#[gpui_kit::test]
fn b_keeps_both_in_the_conflict_list(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-conflict-b");
    fs::write(ui.dir.join("a.txt"), "new").unwrap();
    fs::write(ui.other.join("a.txt"), "old file").unwrap();
    ui.press("j c enter").press("secondary-j");
    assert!(ui.label_of("conflict-keys").contains("b keep both"));
    ui.press("shift-k");
    assert!(!ui.other.join("a (2).txt").exists(), "K settles nothing");
    ui.press("b");
    assert_eq!(ui.other_says("a (2).txt"), "new");
    assert_eq!(ui.other_says("a.txt"), "old file");
    ui.press("q");
    assert!(!ui.shows("jobs-drawer"));
}

#[gpui_kit::test]
fn ctrl_j_and_ctrl_k_move_in_the_palette(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-picker");
    ui.press(": down");
    let second = ui.selected_command();
    ui.press("down");
    let third = ui.selected_command();
    assert_ne!(second, third, "{second:?}");
    ui.press("escape").press(":").press("ctrl-j ctrl-j ctrl-k");
    assert_eq!(ui.selected_command(), second);
    ui.press("ctrl-n");
    assert_eq!(ui.selected_command(), third);
    ui.press("ctrl-p");
    assert_eq!(ui.selected_command(), second);
}

#[gpui_kit::test]
fn ctrl_j_and_ctrl_k_pick_a_suggested_folder(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-suggest");
    fs::create_dir(ui.dir.join("docs")).unwrap();
    ui.press("g l").type_text("d");
    ui.press("ctrl-j ctrl-n ctrl-k ctrl-j enter");
    let docs = ui.dir.join("docs").display().to_string();
    assert_eq!(ui.left("pane-path"), docs);
}

#[gpui_kit::test]
fn the_settings_list_takes_vim_keys(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-settings");
    ui.press("secondary-, down secondary-down j j l");
    assert_eq!(ui.settings_rows()[2], "Default sort: Name Z→A");
    ui.press("k j h h");
    assert_eq!(ui.settings_rows()[2], "Default sort: Modified oldest first");
    ui.press("shift-g l");
    assert_eq!(ui.settings_rows()[3], "Tabs: off");
    ui.press("g g l");
    assert_eq!(ui.settings_rows()[0], "Show hidden files: on");
    ui.press("x");
    assert_eq!(
        ui.settings_rows().len(),
        4,
        "a letter does nothing in the list"
    );
    ui.press("/").type_text("dotf");
    assert_eq!(ui.settings_rows(), ["Show hidden files: on"]);
    ui.press("enter q");
    assert!(ui.settings_rows().is_empty(), "q closes the settings");
}

#[gpui_kit::test]
fn the_keys_page_edits_vim_keys_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-keys-page");
    ui.press("space s k")
        .type_text("rename")
        .press("enter enter");
    ui.press("g r");
    assert!(ui.key_row("Rename").contains("g r"), "shown as they come");
    assert!(
        !ui.settings_file().contains("rename"),
        "a pause ends the keys"
    );
    ui.advance(Duration::from_secs(1));
    assert!(ui.settings_file().contains("[vim_keys]\nrename = \"g r\""));
    assert!(!ui.settings_file().contains("[keys]"));
}

#[gpui_kit::test]
fn a_key_that_starts_another_commands_sequence_asks_first(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-keys-prefix");
    ui.press("space s k")
        .type_text("rename")
        .press("enter enter g");
    ui.advance(Duration::from_secs(1));
    let row = ui.key_row("Rename");
    assert!(row.contains("(and 4 more). Enter take it"), "{row}");
    ui.press("enter");
    let file = ui.settings_file();
    assert!(file.contains("rename = \"g\""), "{file}");
    assert!(!file.contains("\"g "), "the keys g started go: {file}");
    assert!(file.contains("Tab ]"), "the other keys stay: {file}");
}

#[gpui_kit::test]
fn the_keys_page_lists_vim_commands_only_in_vim_mode(cx: &mut TestAppContext) {
    let mut ui = Ui::open(cx, "vim-keys-rows-default");
    ui.press("f1");
    assert!(!ui.key_rows().iter().any(|r| r.starts_with("Visual mode")));
}

#[gpui_kit::test]
fn a_key_that_follows_no_binding_after_a_prefix_is_dropped(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-stray-key");
    let _bin = BinCleanup(ui.dir.clone());
    ui.press("j space d");
    assert!(
        ui.dir.join("a.txt").exists(),
        "d after Space deletes nothing"
    );
    ui.press("g j");
    assert_eq!(ui.cursor_row(), Some(1), "j after g doesn't move");
    ui.press("j");
    assert_eq!(ui.cursor_row(), Some(2), "the g went with it");
}

#[gpui_kit::test]
fn the_pane_keys_leave_the_palette_and_the_rename_list_the_keyboard(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-pane-keys-over");
    let _bin = BinCleanup(ui.dir.clone());
    // Ending on the left pane, so a d that got past the palette bins a.txt.
    ui.press("j :").press("ctrl-l ctrl-w l ctrl-h").press("d");
    assert!(ui.shows("palette"));
    assert!(ui.dir.join("a.txt").exists());
    // The first Esc clears the d typed in the palette.
    ui.press("escape escape")
        .press("shift-v j r")
        .press("ctrl-w l");
    assert!(ui.shows("rename-list"));
    // The l typed in the names, so the first Esc asks before dropping them.
    ui.press("escape escape");
    assert!(!ui.shows("rename-list"), "the list still has the keyboard");
}

#[gpui_kit::test]
fn the_pane_keys_stay_out_of_text_fields(cx: &mut TestAppContext) {
    let mut ui = vim_in_pair(cx, "vim-pane-keys-field");
    ui.press("a").type_text("new").press("ctrl-l ctrl-w w");
    ui.type_text("er").press("enter");
    // Ctrl+W does nothing there, and the w after it types.
    assert!(ui.dir.join("newwer").is_dir(), "{:?}", ui.listed());
}

#[gpui_kit::test]
fn a_letter_given_a_command_still_types_in_a_name(cx: &mut TestAppContext) {
    let keys = "[general]\nkeys = \"vim\"\n\n[vim_keys]\nshow_keys = \"q\"\n";
    let mut ui = Ui::open_in_set(cx, sample_dir("vim-given-letter"), keys);
    ui.press("j r").type_text("q").press("enter");
    assert!(ui.dir.join("q.txt").exists(), "{:?}", ui.listed());
    let text: Vec<String> = (1..=300).map(|n| format!("Line {n}")).collect();
    fs::write(ui.dir.join("b.txt"), text.join("\n")).unwrap();
    ui.press("j shift-p").press("q");
    assert!(!ui.shows("viewer"), "q still closes the preview");
}

#[gpui_kit::test]
fn the_range_follows_its_items_when_the_folder_changes(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-follow");
    ui.press("j j j shift-v j");
    assert_eq!(ui.targets(), ["c.txt", "d.txt"]);
    fs::write(ui.dir.join("0.txt"), "").unwrap();
    assert!(ui.until(|ui| ui.listed().contains(&"0.txt".to_owned())));
    assert_eq!(ui.targets(), ["c.txt", "d.txt"]);
}

#[gpui_kit::test]
fn another_folder_ends_visual_mode(cx: &mut TestAppContext) {
    let mut ui = vim(cx, "vim-visual-away");
    fs::write(ui.dir.join("dir").join("more.txt"), "").unwrap();
    ui.press("j shift-v j");
    let inner = ui.dir.join("dir");
    ui.pane
        .update(ui.cx, |pane, cx| pane.go_to_place(inner, false, cx));
    assert!(ui.until(|ui| ui.listed().contains(&"inner.txt".to_owned())));
    assert_eq!(ui.targets().len(), 1, "{:?}", ui.targets());
}
