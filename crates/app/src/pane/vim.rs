//! What the pane does for the vim keys that plain bindings can't: moves that
//! take a count typed before them, such as `5j` or `12G`; visual mode, a
//! range of rows from where it started to the cursor that commands act on in
//! place of the marks; and the `/` line, which finds a name in the folder as
//! it is typed, for `n` and `N` to find again.

use gpui_kit::base::actions::{
    SelectDown, SelectFirst, SelectLast, SelectPageDown, SelectPageUp, SelectUp,
};

use super::*;

actions!(
    vim,
    [
        Down,
        Up,
        HalfPageDown,
        HalfPageUp,
        PageDown,
        PageUp,
        First,
        Last,
        Visual,
        ToggleMarkUp,
        Find,
        NextMatch,
        PreviousMatch,
        ConfirmFind,
        CancelFind,
        Escape,
        CancelKeys
    ]
);

/// The context of the `/` line's field, where Enter and Esc close it.
pub(crate) const FIND_LINE: &str = "FindLine";

/// The `/` line while it's open.
pub(crate) struct FindLine {
    pub(super) input: Entity<InputState>,
    /// The cursor's row when the line opened, where Esc puts it back.
    start: Option<usize>,
}

/// Whether `name` holds `typed`, as [`match_range`] finds it.
pub(super) fn matches(name: &str, typed: &str) -> bool {
    match_range(name, typed).is_some()
}

/// Where in `name` the first copy of `typed` is, in bytes. Case counts only
/// when `typed` has a capital, as with vim's `smartcase`.
pub(super) fn match_range(name: &str, typed: &str) -> Option<Range<usize>> {
    let ignore_case = !typed.chars().any(char::is_uppercase);
    let same = |a: char, b: char| {
        if ignore_case {
            a.to_lowercase().eq(b.to_lowercase())
        } else {
            a == b
        }
    };
    name.char_indices().find_map(|(start, _)| {
        let mut rest = name[start..].char_indices();
        let mut end = start;
        for wanted in typed.chars() {
            let (at, c) = rest.next()?;
            if !same(c, wanted) {
                return None;
            }
            end = start + at + c.len_utf8();
        }
        Some(start..end)
    })
}

/// `base`, a name's one faded part if it has one, with `found` laid over it:
/// the runs in order, none overlapping, as GPUI draws them.
pub(super) fn with_match(
    base: Option<(Range<usize>, HighlightStyle)>,
    found: Option<(Range<usize>, HighlightStyle)>,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let Some((lit, lit_style)) = found else {
        return base.into_iter().collect();
    };
    let mut runs = Vec::new();
    if let Some((faded, style)) = &base
        && faded.start < lit.start
    {
        runs.push((faded.start..faded.end.min(lit.start), *style));
    }
    runs.push((lit.clone(), lit_style));
    if let Some((faded, style)) = base
        && faded.end > lit.end
    {
        runs.push((faded.start.max(lit.end)..faded.end, style));
    }
    runs
}

/// Whether `action` finds the last search again, which keeps what it found
/// on the `/` line.
pub(super) fn finds_again(action: &dyn Action) -> bool {
    action.as_any().is::<NextMatch>() || action.as_any().is::<PreviousMatch>()
}

/// Whether `action` leaves visual mode on: the moves that take the range's
/// end along, Visual, which turns it off itself, and CancelKeys, which only
/// drops keys typed towards a command.
pub(super) fn keeps_visual(action: &dyn Action) -> bool {
    let action = action.as_any();
    action.is::<CancelKeys>()
        || action.is::<Down>()
        || action.is::<Up>()
        || action.is::<HalfPageDown>()
        || action.is::<HalfPageUp>()
        || action.is::<PageDown>()
        || action.is::<PageUp>()
        || action.is::<First>()
        || action.is::<Last>()
        || action.is::<Visual>()
        || action.is::<SelectUp>()
        || action.is::<SelectDown>()
        || action.is::<SelectFirst>()
        || action.is::<SelectLast>()
        || action.is::<SelectPageUp>()
        || action.is::<SelectPageDown>()
}

/// The digit `keystroke` types with no modifier held; `None` for any other key.
pub(super) fn digit(keystroke: &Keystroke) -> Option<usize> {
    let m = keystroke.modifiers;
    if m.control || m.alt || m.platform || m.shift || m.function {
        return None;
    }
    let mut chars = keystroke.key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c.to_digit(10).map(|d| d as usize),
        _ => None,
    }
}

impl Pane {
    /// Adds `keystroke` to the count when it's a digit that counts: 1 to 9,
    /// or 0 after another digit, as in vim, where 0 alone is a motion. The
    /// count stops growing at 9999.
    pub(super) fn count_digit(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        match (self.count, digit(keystroke)) {
            (None, Some(0)) | (_, None) => {}
            (count, Some(digit)) => {
                self.count = Some((count.unwrap_or(0) * 10 + digit).min(9999));
                cx.notify();
            }
        }
    }

    /// The count typed before the command now running, cleared.
    pub(super) fn take_count(&mut self) -> Option<usize> {
        self.count.take()
    }

    /// Puts the cursor on row `row`, or the last row past the end, and
    /// scrolls it into view; nothing in an empty folder.
    fn go_to_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            let Some(last) = t.delegate().entries.len().checked_sub(1) else {
                return;
            };
            let row = row.min(last);
            t.set_selected_row(row, cx);
            t.scroll_to_row(row, cx);
        });
    }

    /// Moves the cursor `by` rows, stopping at either end.
    fn move_by(&mut self, by: isize, cx: &mut Context<Self>) {
        let from = self.table.read(cx).selected_row().unwrap_or(0);
        self.go_to_row(from.saturating_add_signed(by), cx);
    }

    /// Half the rows the list shows, at least one.
    fn half_page(&self, cx: &App) -> isize {
        (self.table.read(cx).visible_range().rows().len() / 2).max(1) as isize
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.take_count().unwrap_or(1);
        self.move_by(count as isize, cx);
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.take_count().unwrap_or(1);
        self.move_by(-(count as isize), cx);
    }

    fn half_page_down(&mut self, _: &HalfPageDown, _: &mut Window, cx: &mut Context<Self>) {
        let half = self.half_page(cx);
        self.move_by(half, cx);
    }

    fn half_page_up(&mut self, _: &HalfPageUp, _: &mut Window, cx: &mut Context<Self>) {
        let half = self.half_page(cx);
        self.move_by(-half, cx);
    }

    /// Goes to row `count`, counted from 1, or without a count to the first row.
    fn first(&mut self, _: &First, _: &mut Window, cx: &mut Context<Self>) {
        let row = self.take_count().map_or(0, |n| n.saturating_sub(1));
        self.go_to_row(row, cx);
    }

    /// Goes to row `count`, counted from 1, or without a count to the last row.
    fn last(&mut self, _: &Last, _: &mut Window, cx: &mut Context<Self>) {
        let row = self
            .take_count()
            .map_or(usize::MAX, |n| n.saturating_sub(1));
        self.go_to_row(row, cx);
    }

    /// Leaves visual mode; whether it was on.
    pub(super) fn end_visual(&mut self, cx: &mut Context<Self>) -> bool {
        self.table.update(cx, |t, cx| {
            let was_on = t.delegate_mut().visual.take().is_some();
            if was_on {
                cx.notify();
            }
            was_on
        })
    }

    /// In visual mode, marks every row of the range, or unmarks them when all
    /// are marked already, and leaves visual mode; whether it was on.
    pub(super) fn mark_range(&mut self, cx: &mut Context<Self>) -> bool {
        let marked = self.table.update(cx, |t, _| {
            let cursor = t.selected_row();
            let files = t.delegate_mut();
            let range = files.range(cursor)?;
            let mark = !range.clone().all(|row| files.marks.is_marked(row));
            files.marks.set_range(range, mark);
            Some(())
        });
        marked.is_some() && self.end_visual(cx)
    }

    /// Starts visual mode at the cursor, or leaves it.
    fn visual(&mut self, _: &Visual, _: &mut Window, cx: &mut Context<Self>) {
        if self.end_visual(cx) {
            return;
        }
        self.table.update(cx, |t, cx| {
            if let Some(row) = t.selected_row() {
                t.delegate_mut().visual = Some(row);
                cx.notify();
            }
        });
    }

    /// Marks or unmarks the cursor row, then moves the cursor up; in visual
    /// mode, marks the range instead, as Tab does.
    fn toggle_mark_up(&mut self, _: &ToggleMarkUp, _: &mut Window, cx: &mut Context<Self>) {
        if self.mark_range(cx) {
            return;
        }
        self.table.update(cx, |t, cx| {
            let Some(row) = t.selected_row() else {
                return;
            };
            t.delegate_mut().marks.toggle(row);
            t.set_selected_row(row.saturating_sub(1), cx);
            cx.notify();
        });
    }

    /// The rows whose names hold `typed`.
    fn matching_rows(&self, typed: &str, cx: &App) -> Vec<usize> {
        let entries = &self.table.read(cx).delegate().entries;
        (0..entries.len())
            .filter(|&ix| matches(&entries[ix].name, typed))
            .collect()
    }

    /// What the `/` line is looking for: the text being typed in it, or
    /// what `n` or `N` just looked for; `None` while it isn't shown.
    pub(super) fn find_text(&self, cx: &App) -> Option<String> {
        match &self.find_line {
            Some(line) => Some(line.input.read(cx).value().to_string()),
            None => self.found.clone(),
        }
    }

    /// Opens the `/` line, starting from the cursor row.
    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx));
        input.update(cx, |input, cx| input.focus(window, cx));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| match ev {
            InputEvent::Change => this.find_typed(cx),
            // A click elsewhere leaves the cursor where the line put it.
            InputEvent::Blur => {
                this.find_line = None;
                cx.notify();
            }
            _ => {}
        })
        .detach();
        let start = self.table.read(cx).selected_row();
        self.found = None;
        self.find_line = Some(FindLine { input, start });
        cx.notify();
    }

    /// Puts the cursor on the first match at or after the row the line
    /// started from, wrapping; on no match it stays, and with nothing typed
    /// it goes back to that row.
    fn find_typed(&mut self, cx: &mut Context<Self>) {
        let (Some(typed), Some(line)) = (self.find_text(cx), &self.find_line) else {
            return;
        };
        let start = line.start;
        let row = if typed.is_empty() {
            start
        } else {
            let rows = self.matching_rows(&typed, cx);
            let from = start.unwrap_or(0);
            rows.iter()
                .find(|&&row| row >= from)
                .or(rows.first())
                .copied()
        };
        if let Some(row) = row {
            self.go_to_row(row, cx);
        }
        cx.notify();
    }

    /// Closes the `/` line, keeping the cursor on what it found.
    fn confirm_find(&mut self, _: &ConfirmFind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(typed) = self.find_text(cx) else {
            return;
        };
        self.find_line = None;
        if !typed.is_empty() {
            self.last_find = Some(typed);
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Closes the `/` line and puts the cursor back where it started.
    fn cancel_find(&mut self, _: &CancelFind, window: &mut Window, cx: &mut Context<Self>) {
        let Some(line) = self.find_line.take() else {
            return;
        };
        if let Some(start) = line.start {
            self.go_to_row(start, cx);
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    /// Goes to the next match of the last search after the cursor, or with
    /// `back` the one before it, wrapping; nothing before a first search.
    fn find_again(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(typed) = self.last_find.clone() else {
            return;
        };
        let rows = self.matching_rows(&typed, cx);
        let at = self.table.read(cx).selected_row();
        let row = if back {
            let before = rows.iter().rev().find(|&&row| at.is_none_or(|at| row < at));
            before.or(rows.last())
        } else {
            let after = rows.iter().find(|&&row| at.is_none_or(|at| row > at));
            after.or(rows.first())
        };
        if let Some(&row) = row {
            self.go_to_row(row, cx);
        }
        self.found = Some(typed);
        cx.notify();
    }

    /// Esc in the file list: drops the count if one is typed, else leaves
    /// visual mode, else clears the marks.
    fn escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if self.take_count().is_some() {
            cx.notify();
        } else if !self.end_visual(cx) {
            self.clear_marks(&ClearMarks, window, cx);
        }
    }

    /// Whether the keys go to this pane: to its file list or its `/` line.
    fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.focus_handle(cx).contains_focused(window, cx)
            || (self.find_line.as_ref())
                .is_some_and(|line| line.input.focus_handle(cx).is_focused(window))
    }

    /// What the footer says about the vim keys in this pane: "VISUAL" in
    /// visual mode, and the keys typed so far towards a command, the count
    /// first, as vim writes them (`3g`, `Space f`); `None` when there's
    /// neither.
    pub fn mode_words(&self, window: &Window, cx: &App) -> Option<(Option<&'static str>, String)> {
        let visual = self.table.read(cx).delegate().visual.map(|_| "VISUAL");
        let pending = window.pending_input_keystrokes().unwrap_or_default();
        let pending: Vec<String> = pending.iter().map(keys::show).collect();
        let count = self.count.map(|n| n.to_string()).unwrap_or_default();
        let typed = count + &pending.join(" ");
        (visual.is_some() || !typed.is_empty()).then_some((visual, typed))
    }

    /// What the footer shows at its left for the pane `this` while it has
    /// the keys: the mode, the keys typed so far, and the `/` line; `None`
    /// when there's nothing to show.
    pub fn footer_words(this: &Entity<Self>, window: &Window, cx: &App) -> Option<AnyElement> {
        let pane = this.read(cx);
        if !pane.has_keys(window, cx) {
            return None;
        }
        let (mode, typed) = pane.mode_words(window, cx).unwrap_or_default();
        let line = Self::find_line_view(this, cx);
        if mode.is_none() && typed.is_empty() && line.is_none() {
            return None;
        }
        let theme = cx.theme();
        let mode = mode.map(|mode| {
            div()
                .id("mode-word")
                .aria_label(mode)
                .text_color(theme.yellow)
                .font_weight(FontWeight::BOLD)
                .child(mode)
                .test_support()
        });
        let typed = (!typed.is_empty()).then(|| {
            div()
                .id("typed-keys")
                .aria_label(typed.clone())
                .text_color(theme.foreground)
                .child(typed)
                .test_support()
        });
        let words = h_flex()
            .gap_3()
            .children(mode)
            .children(typed)
            .children(line);
        Some(words.into_any_element())
    }

    /// The `/` line of the pane `this`, drawn in the footer: the field while
    /// typing, or what `n` or `N` found until the next key; `None` when
    /// neither.
    fn find_line_view(this: &Entity<Self>, cx: &App) -> Option<AnyElement> {
        let pane = this.read(cx);
        let typed = pane.find_text(cx)?;
        let matched = pane.matching_rows(&typed, cx);
        let cursor = pane.table.read(cx).selected_row();
        let count = match cursor.and_then(|c| matched.iter().position(|&row| row == c)) {
            _ if typed.is_empty() => String::new(),
            Some(k) => t!("find-line-at", at = k + 1, count = matched.len()),
            None => t!("find-line-no-match"),
        };
        let label = match count.as_str() {
            "" => "/".to_owned(),
            count => format!("/{typed}  {count}"),
        };
        let theme = cx.theme();
        let text = match &pane.find_line {
            Some(line) => div()
                .w(ink::scaled(140.))
                .child(ink::field(&line.input, cx))
                .into_any_element(),
            None => div().child(typed).into_any_element(),
        };
        // The footer is outside the pane, where the pane's own listeners aren't.
        let (confirm, cancel) = (this.downgrade(), this.downgrade());
        Some(
            h_flex()
                .id("find-line")
                .key_context(FIND_LINE)
                .on_action(move |_: &ConfirmFind, window, cx| {
                    (confirm.update(cx, |pane, cx| pane.confirm_find(&ConfirmFind, window, cx)))
                        .ok();
                })
                .on_action(move |_: &CancelFind, window, cx| {
                    (cancel.update(cx, |pane, cx| pane.cancel_find(&CancelFind, window, cx))).ok();
                })
                .aria_label(label)
                .min_w_0()
                .gap_1()
                .text_color(theme.foreground)
                .child("/")
                .child(text)
                .child(div().text_color(theme.muted_foreground).child(count))
                .test_support()
                .into_any_element(),
        )
    }

    /// `list` answering the vim keys' own commands.
    pub(super) fn vim_actions(list: Div, cx: &Context<Self>) -> Div {
        list.on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::half_page_down))
            .on_action(cx.listener(Self::half_page_up))
            // A page is what Page Down and Page Up move.
            .on_action(cx.listener(|_, _: &PageDown, window, cx| {
                window.dispatch_action(Box::new(SelectPageDown), cx);
            }))
            .on_action(cx.listener(|_, _: &PageUp, window, cx| {
                window.dispatch_action(Box::new(SelectPageUp), cx);
            }))
            .on_action(cx.listener(Self::first))
            .on_action(cx.listener(Self::last))
            .on_action(cx.listener(Self::visual))
            .on_action(cx.listener(Self::toggle_mark_up))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(|_, _: &CancelKeys, _, _| {}))
            .on_action(cx.listener(|this, _: &NextMatch, _, cx| this.find_again(false, cx)))
            .on_action(cx.listener(|this, _: &PreviousMatch, _, cx| this.find_again(true, cx)))
    }
}
