//! The order a pane lists its folder in. Folders always come first; within
//! each group, items go by name, size or modified date, either way round.
//! Names compare in natural order, so `file2` comes before `file10`.

use std::cmp::Ordering;

use crate::Entry;

/// What a listing is ordered by: one of a pane's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    #[default]
    Name,
    Size,
    Modified,
}

/// The names of the six orders, as the settings and state files write them:
/// each column the way round it starts, then reversed.
pub const NAMES: [&str; 6] = [
    "name",
    "name-reversed",
    "size",
    "size-reversed",
    "modified",
    "modified-reversed",
];

/// A listing's order: the column, which way round, and whether folders
/// come before the files. The default is names A→Z, folders first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub by: SortBy,
    /// Z→A, largest first or newest first.
    pub descending: bool,
    pub folders_first: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self::by(SortBy::Name)
    }
}

impl Sort {
    /// The order's name in [`NAMES`].
    pub fn name(self) -> &'static str {
        let column = match self.by {
            SortBy::Name => 0,
            SortBy::Size => 2,
            SortBy::Modified => 4,
        };
        let reversed = self.descending != Self::by(self.by).descending;
        NAMES[column + usize::from(reversed)]
    }

    /// The order named `name` in [`NAMES`], folders first; `None` for any other name.
    pub fn from_name(name: &str) -> Option<Self> {
        let (column, reversed) = match name.strip_suffix("-reversed") {
            Some(column) => (column, true),
            None => (name, false),
        };
        let by = match column {
            "name" => SortBy::Name,
            "size" => SortBy::Size,
            "modified" => SortBy::Modified,
            _ => return None,
        };
        let sort = Self::by(by);
        Some(if reversed { sort.reversed() } else { sort })
    }

    /// The same order with folders first, or sorted in among the files.
    pub fn with_folders_first(self, folders_first: bool) -> Self {
        Self {
            folders_first,
            ..self
        }
    }

    /// Sorting by `by` the way round it starts: names A→Z, sizes largest
    /// first, dates newest first.
    pub fn by(by: SortBy) -> Self {
        Self {
            by,
            descending: by != SortBy::Name,
            folders_first: true,
        }
    }

    /// The order after picking the column `by`, as a click on its header
    /// does: the same column reversed, or another column the way it starts.
    pub fn pick(self, by: SortBy) -> Self {
        if self.by == by {
            self.reversed()
        } else {
            Self::by(by)
        }
    }

    /// The same column the other way round.
    pub fn reversed(self) -> Self {
        Self {
            descending: !self.descending,
            ..self
        }
    }

    /// Puts `entries` in this order. Items with the same size or date go by
    /// name A→Z either way round; an item with no date counts as the oldest,
    /// and a folder counts as empty.
    pub fn apply(self, entries: &mut [Entry]) {
        entries.sort_by(|a, b| self.compare(a, b));
    }

    fn compare(self, a: &Entry, b: &Entry) -> Ordering {
        // Names that natural order can't tell apart, such as `a` and `A`, fall back to plain
        // character order so that the listing doesn't depend on the order the OS gave.
        let by_name = || natural(&a.lower, &b.lower).then_with(|| a.name.cmp(&b.name));
        // Folders show no size, so they count as empty: among themselves they keep to name
        // order, A→Z either way round.
        let size = |e: &Entry| if e.is_dir { 0 } else { e.size };
        let key = match self.by {
            SortBy::Name => by_name(),
            SortBy::Size => size(a).cmp(&size(b)),
            SortBy::Modified => a.modified.cmp(&b.modified),
        };
        let key = if self.descending { key.reverse() } else { key };
        let folders = if self.folders_first {
            b.is_dir.cmp(&a.is_dir)
        } else {
            Ordering::Equal
        };
        folders.then(key).then_with(by_name)
    }
}

/// Compares `a` and `b` character by character, except that runs of ASCII
/// digits compare by the number they spell, of any length; `1`, `01` and
/// `001` are equal.
fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        let (Some(x), Some(y)) = (a.first(), b.first()) else {
            return a.len().cmp(&b.len());
        };
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let (number_a, rest_a) = split_number(a);
            let (number_b, rest_b) = split_number(b);
            // Without leading zeros, a longer number is a bigger one.
            let order = number_a
                .len()
                .cmp(&number_b.len())
                .then(number_a.cmp(number_b));
            if order.is_ne() {
                return order;
            }
            (a, b) = (rest_a, rest_b);
        } else if x != y {
            return x.cmp(y);
        } else {
            (a, b) = (&a[1..], &b[1..]);
        }
    }
}

/// Splits the digits `s` starts with off the rest, dropping their leading zeros.
fn split_number(s: &[u8]) -> (&[u8], &[u8]) {
    let digits = s.iter().take_while(|c| c.is_ascii_digit()).count();
    let zeros = s[..digits].iter().take_while(|&&c| c == b'0').count();
    (&s[zeros..digits], &s[digits..])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        path::PathBuf,
        time::{Duration, SystemTime},
    };

    fn file(name: &str, size: u64, modified: Option<u64>) -> Entry {
        Entry {
            name: name.into(),
            lower: name.to_lowercase(),
            path: PathBuf::from(name),
            is_dir: false,
            hidden: false,
            size,
            modified: modified.map(|s| SystemTime::UNIX_EPOCH + Duration::from_secs(s)),
        }
    }

    /// A folder whose size, as the OS reports it, grows with its name's length.
    fn folder(name: &str, modified: u64) -> Entry {
        Entry {
            is_dir: true,
            ..file(name, 1000 * name.len() as u64, Some(modified))
        }
    }

    fn sorted(sort: Sort, mut entries: Vec<Entry>) -> Vec<String> {
        sort.apply(&mut entries);
        entries.into_iter().map(|e| e.name).collect()
    }

    fn names(entries: &[&str]) -> Vec<Entry> {
        entries.iter().map(|n| file(n, 0, None)).collect()
    }

    #[test]
    fn numbers_in_names_go_by_their_value() {
        let entries = names(&["file10.txt", "File9.txt", "file2.txt", "File1.txt"]);

        assert_eq!(
            sorted(Sort::default(), entries),
            ["File1.txt", "file2.txt", "File9.txt", "file10.txt"]
        );
    }

    #[test]
    fn numbers_longer_than_any_integer_still_go_by_their_value() {
        let entries = names(&["v100000000000000000000000", "v99999999999999999999999"]);

        assert_eq!(
            sorted(Sort::default(), entries),
            ["v99999999999999999999999", "v100000000000000000000000"]
        );
    }

    #[test]
    fn leading_zeros_keep_a_number_its_value() {
        let entries = names(&["file10", "file002", "file1"]);

        assert_eq!(
            sorted(Sort::default(), entries),
            ["file1", "file002", "file10"]
        );
    }

    #[test]
    fn a_name_comes_before_the_longer_names_it_starts_whatever_their_case() {
        let entries = names(&["Notes.txt.bak", "notes.txt"]);

        assert_eq!(
            sorted(Sort::default(), entries),
            ["notes.txt", "Notes.txt.bak"]
        );
    }

    #[test]
    fn names_equal_in_natural_order_still_have_a_fixed_order() {
        for entries in [
            names(&["a.txt", "A.txt", "file1", "file01"]),
            names(&["file01", "file1", "A.txt", "a.txt"]),
        ] {
            assert_eq!(
                sorted(Sort::default(), entries),
                ["A.txt", "a.txt", "file01", "file1"]
            );
        }
    }

    #[test]
    fn names_reversed_go_z_to_a_with_folders_still_on_top() {
        let entries = vec![
            file("x.txt", 0, None),
            folder("assets", 0),
            file("y.txt", 0, None),
            folder("build", 0),
        ];

        assert_eq!(
            sorted(Sort::default().reversed(), entries),
            ["build", "assets", "y.txt", "x.txt"]
        );
    }

    #[test]
    fn sizes_start_largest_first_with_folders_on_top_by_name() {
        let entries = vec![
            file("a-small", 1, None),
            folder("tests", 0),
            file("x-large", 300, None),
            file("mid-b", 20, None),
            folder("app", 0),
            file("mid-a", 20, None),
        ];

        assert_eq!(
            sorted(Sort::by(SortBy::Size), entries),
            ["app", "tests", "x-large", "mid-a", "mid-b", "a-small"]
        );
    }

    #[test]
    fn sizes_reversed_go_smallest_first_and_leave_folders_by_name() {
        let entries = vec![
            file("big", 300, None),
            folder("assets", 0),
            file("small", 1, None),
            folder("src", 0),
        ];

        assert_eq!(
            sorted(Sort::by(SortBy::Size).reversed(), entries),
            ["assets", "src", "small", "big"]
        );
    }

    #[test]
    fn dates_start_newest_first_for_folders_and_files() {
        let entries = vec![
            file("old", 0, Some(100)),
            folder("old-dir", 100),
            file("new", 0, Some(300)),
            file("undated", 0, None),
            folder("new-dir", 300),
            file("same-b", 0, Some(200)),
            file("same-a", 0, Some(200)),
        ];

        assert_eq!(
            sorted(Sort::by(SortBy::Modified), entries),
            [
                "new-dir", "old-dir", "new", "same-a", "same-b", "old", "undated"
            ]
        );
    }

    #[test]
    fn dates_reversed_go_oldest_first_with_undated_ones_oldest() {
        let entries = vec![
            file("new", 0, Some(300)),
            file("old", 0, Some(100)),
            file("undated", 0, None),
        ];

        assert_eq!(
            sorted(Sort::by(SortBy::Modified).reversed(), entries),
            ["undated", "old", "new"]
        );
    }

    #[test]
    fn picking_the_sorted_column_reverses_it() {
        let by_size = Sort::by(SortBy::Size);

        assert_eq!(by_size.pick(SortBy::Size), by_size.reversed());
        assert_eq!(by_size.reversed().pick(SortBy::Size), by_size);
    }

    #[test]
    fn picking_another_column_starts_it_its_own_way() {
        assert_eq!(Sort::default().pick(SortBy::Size), Sort::by(SortBy::Size));
        assert_eq!(
            Sort::by(SortBy::Modified).pick(SortBy::Name),
            Sort::default()
        );
    }

    #[test]
    fn each_column_starts_its_own_way_round() {
        assert!(!Sort::by(SortBy::Name).descending);
        assert!(Sort::by(SortBy::Size).descending);
        assert!(Sort::by(SortBy::Modified).descending);
        assert_eq!(Sort::by(SortBy::Name), Sort::default());
    }

    fn mixed(sort: Sort) -> Sort {
        Sort {
            folders_first: false,
            ..sort
        }
    }

    #[test]
    fn folders_can_sort_in_among_the_files() {
        let entries = vec![
            file("b.txt", 0, None),
            folder("a-dir", 0),
            file("c.txt", 0, None),
            folder("d-dir", 0),
        ];

        assert_eq!(
            sorted(mixed(Sort::default()), entries),
            ["a-dir", "b.txt", "c.txt", "d-dir"]
        );
    }

    #[test]
    fn folders_among_the_files_count_as_empty_under_size() {
        let entries = vec![
            folder("src", 0),
            file("big", 300, None),
            file("a-empty", 0, None),
        ];

        assert_eq!(
            sorted(mixed(Sort::by(SortBy::Size)), entries),
            ["big", "a-empty", "src"]
        );
    }

    #[test]
    fn folders_among_the_files_go_by_their_dates_under_modified() {
        let entries = vec![
            file("old", 0, Some(100)),
            folder("dir", 200),
            file("new", 0, Some(300)),
        ];

        assert_eq!(
            sorted(mixed(Sort::by(SortBy::Modified)), entries),
            ["new", "dir", "old"]
        );
    }

    #[test]
    fn folders_go_first_unless_asked_otherwise() {
        assert!(Sort::default().folders_first);
        assert!(Sort::by(SortBy::Size).folders_first);
    }

    #[test]
    fn each_order_has_a_name_it_is_found_by() {
        for name in NAMES {
            assert_eq!(Sort::from_name(name).map(Sort::name), Some(name));
        }
        assert_eq!(Sort::from_name("size"), Some(Sort::by(SortBy::Size)));
        assert_eq!(
            Sort::from_name("size-reversed"),
            Some(Sort::by(SortBy::Size).reversed())
        );
        assert_eq!(
            Sort::from_name("name-reversed").map(|s| s.descending),
            Some(true)
        );
        assert_eq!(Sort::from_name("sideways"), None);
    }
}
