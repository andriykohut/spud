//! What the pane does for the vim keys that plain bindings can't: moves that
//! take a count typed before them, such as `5j` or `12G`.

use gpui_kit::base::actions::{SelectPageDown, SelectPageUp};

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
        Last
    ]
);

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

    /// `list` answering the vim moves.
    pub(super) fn vim_moves(list: Div, cx: &Context<Self>) -> Div {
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
    }
}
