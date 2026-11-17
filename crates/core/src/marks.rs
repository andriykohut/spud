//! Marking: which rows of a listing are selected for an operation. Marks are
//! separate from the cursor row, so moving the cursor never changes what is
//! marked.

use std::ops::RangeInclusive;

/// The marked rows of one listing.
#[derive(Debug, Default)]
pub struct Marks {
    marked: Vec<bool>,
    count: usize,
    range: Option<ShiftRange>,
}

/// A Shift selection in progress: rows between `anchor` and `at` are marked
/// on top of `base`, the marks that existed when it started.
#[derive(Debug)]
struct ShiftRange {
    anchor: usize,
    at: usize,
    base: Vec<bool>,
}

impl Marks {
    /// No rows marked, for a listing of `len` rows.
    pub fn new(len: usize) -> Self {
        Self {
            marked: vec![false; len],
            count: 0,
            range: None,
        }
    }

    /// Whether row `ix` is marked; `false` for rows outside the listing.
    pub fn is_marked(&self, ix: usize) -> bool {
        self.marked.get(ix).copied().unwrap_or(false)
    }

    pub fn count(&self) -> usize {
        self.count
    }

    /// The marked row indices in ascending order.
    pub fn marked(&self) -> impl Iterator<Item = usize> + '_ {
        self.marked
            .iter()
            .enumerate()
            .filter_map(|(ix, &marked)| marked.then_some(ix))
    }

    pub fn toggle(&mut self, ix: usize) {
        self.range = None;
        self.set(ix, !self.is_marked(ix));
    }

    /// Sets every row in `range` to `mark`, leaving other rows as they are.
    pub fn set_range(&mut self, range: RangeInclusive<usize>, mark: bool) {
        self.range = None;
        let len = self.marked.len();
        for ix in range.take_while(|&ix| ix < len) {
            self.set(ix, mark);
        }
    }

    pub fn set_all(&mut self, mark: bool) {
        self.range = None;
        self.marked.fill(mark);
        self.count = if mark { self.marked.len() } else { 0 };
    }

    pub fn invert(&mut self) {
        self.range = None;
        for marked in &mut self.marked {
            *marked = !*marked;
        }
        self.count = self.marked.len() - self.count;
    }

    /// Extends a Shift selection as the cursor moves from `from` to `to`:
    /// marks every row between the selection's anchor and `to`, on top of the
    /// marks that existed when the selection started, so moving back shrinks
    /// the range without losing those earlier marks.
    ///
    /// A new selection, anchored at `from`, starts whenever `from` isn't the
    /// row where the previous call left the cursor, or after any other change
    /// to the marks.
    pub fn extend(&mut self, from: usize, to: usize) {
        let range = match self.range.take() {
            Some(range) if range.at == from => range,
            _ => ShiftRange {
                anchor: from,
                at: from,
                base: self.marked.clone(),
            },
        };
        let span = |end: usize| range.anchor.min(end)..=range.anchor.max(end);
        let (old, new) = (span(range.at), span(to));
        let (first, last) = (*old.start().min(new.start()), *old.end().max(new.end()));
        for (ix, &was) in range.base.iter().enumerate().take(last + 1).skip(first) {
            self.set(ix, was || new.contains(&ix));
        }
        self.range = Some(ShiftRange { at: to, ..range });
    }

    /// The rows an operation applies to: the marked rows in ascending order,
    /// or `cursor` alone when nothing is marked. Empty when neither exists.
    pub fn targets(&self, cursor: Option<usize>) -> Vec<usize> {
        if self.count > 0 {
            self.marked().collect()
        } else {
            cursor.into_iter().collect()
        }
    }

    fn set(&mut self, ix: usize, mark: bool) {
        if let Some(slot) = self.marked.get_mut(ix)
            && *slot != mark
        {
            *slot = mark;
            if mark {
                self.count += 1;
            } else {
                self.count -= 1;
            }
        }
    }
}
