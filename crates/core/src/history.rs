//! A tab's history: the places it showed before the one it shows now, and
//! the ones after it once it has gone back, as a browser tab keeps them.

use std::path::PathBuf;

/// A place a tab showed: its folder, and the cursor's item and row there.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub dir: PathBuf,
    pub select: Option<PathBuf>,
    pub row: Option<usize>,
}

/// Which way through a [`History`] to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Back,
    Forward,
}

/// How many steps behind a tab are kept; going somewhere new past that
/// drops the oldest.
pub const KEPT: usize = 50;

#[derive(Debug, Default)]
pub struct History {
    /// Oldest first.
    behind: Vec<Step>,
    /// Furthest first, so the nearest step ahead is the last.
    ahead: Vec<Step>,
}

impl History {
    /// Records leaving `from` for somewhere new: `from` becomes the nearest
    /// step behind, the oldest goes once there are more than [`KEPT`], and
    /// nothing is ahead any more.
    pub fn left(&mut self, from: Step) {
        self.behind.push(from);
        if self.behind.len() > KEPT {
            self.behind.remove(0);
        }
        self.ahead.clear();
    }

    /// The steps `way`, nearest first.
    pub fn steps(&self, way: Way) -> impl Iterator<Item = &Step> {
        match way {
            Way::Back => self.behind.iter().rev(),
            Way::Forward => self.ahead.iter().rev(),
        }
    }

    /// Goes `way` from `from`, past the `skip` nearest steps, which are
    /// dropped. Returns the step gone to, with `from` now the nearest step
    /// the other way; or `None` when no step is left past the skipped ones,
    /// and `from` isn't recorded.
    pub fn go(&mut self, way: Way, skip: usize, from: Step) -> Option<Step> {
        let (there, other) = match way {
            Way::Back => (&mut self.behind, &mut self.ahead),
            Way::Forward => (&mut self.ahead, &mut self.behind),
        };
        there.truncate(there.len().saturating_sub(skip));
        let step = there.pop()?;
        other.push(from);
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(dir: &str) -> Step {
        Step {
            dir: PathBuf::from(dir),
            select: Some(PathBuf::from(dir).join("item")),
            row: Some(3),
        }
    }

    fn dirs<'a>(steps: impl Iterator<Item = &'a Step>) -> Vec<String> {
        steps.map(|s| s.dir.display().to_string()).collect()
    }

    #[test]
    fn back_returns_to_the_place_left_and_forward_to_the_place_gone_back_from() {
        let mut history = History::default();
        history.left(at("a"));
        assert_eq!(history.go(Way::Back, 0, at("b")), Some(at("a")));
        assert_eq!(history.go(Way::Forward, 0, at("a")), Some(at("b")));
        assert_eq!(history.go(Way::Back, 0, at("b")), Some(at("a")));
    }

    #[test]
    fn going_somewhere_new_after_going_back_leaves_nothing_ahead() {
        let mut history = History::default();
        history.left(at("a"));
        history.left(at("b"));
        history.go(Way::Back, 0, at("c"));
        history.left(at("b"));
        assert_eq!(history.steps(Way::Forward).count(), 0);
        assert_eq!(dirs(history.steps(Way::Back)), ["b", "a"]);
    }

    #[test]
    fn only_the_newest_fifty_steps_behind_are_kept() {
        let mut history = History::default();
        for ix in 0..=50 {
            history.left(at(&ix.to_string()));
        }
        let behind = dirs(history.steps(Way::Back));
        assert_eq!(behind.len(), 50);
        assert_eq!(behind.first().map(String::as_str), Some("50"));
        assert_eq!(behind.last().map(String::as_str), Some("1"));
    }

    #[test]
    fn skipped_steps_are_dropped_and_the_next_one_gone_to() {
        let mut history = History::default();
        for dir in ["a", "b", "c"] {
            history.left(at(dir));
        }
        assert_eq!(history.go(Way::Back, 2, at("d")), Some(at("a")));
        assert_eq!(history.steps(Way::Back).count(), 0);
        assert_eq!(dirs(history.steps(Way::Forward)), ["d"]);
    }

    #[test]
    fn skipping_every_step_drops_them_and_goes_nowhere() {
        let mut history = History::default();
        history.left(at("a"));
        history.left(at("b"));
        assert_eq!(history.go(Way::Back, 2, at("c")), None);
        assert_eq!(history.steps(Way::Back).count(), 0);
        assert_eq!(history.steps(Way::Forward).count(), 0);
    }

    #[test]
    fn with_nothing_that_way_nothing_changes() {
        let mut history = History::default();
        history.left(at("a"));
        assert_eq!(history.go(Way::Forward, 0, at("b")), None);
        assert_eq!(dirs(history.steps(Way::Back)), ["a"]);
        assert_eq!(history.steps(Way::Forward).count(), 0);
    }

    #[test]
    fn forward_skips_and_drops_steps_ahead_as_back_does_behind() {
        let mut history = History::default();
        for dir in ["a", "b", "c"] {
            history.left(at(dir));
        }
        // Back to "a": "d", "c" and "b" are ahead, nearest first.
        history.go(Way::Back, 0, at("d"));
        history.go(Way::Back, 0, at("c"));
        history.go(Way::Back, 0, at("b"));
        assert_eq!(history.go(Way::Forward, 1, at("a")), Some(at("c")));
        assert_eq!(dirs(history.steps(Way::Forward)), ["d"]);
        assert_eq!(dirs(history.steps(Way::Back)), ["a"]);
    }
}
