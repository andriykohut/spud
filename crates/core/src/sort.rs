//! The order a pane lists its folder in. Folders always come first; within
//! each group, items go by name, size or modified date, either way round.
//! Names go by the alphabet of a language, the [`Collation`] the process
//! follows, with the numbers in them compared by their value, so `file2`
//! comes before `file10`.

use std::cmp::Ordering;
use std::sync::{Arc, LazyLock, RwLock};

use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences, options::CollatorOptions,
    preferences::CollationNumericOrdering,
};
use icu_locale_core::Locale;

use crate::Entry;

/// The alphabetical order of one language's names.
pub struct Collation {
    tag: String,
    collator: CollatorBorrowed<'static>,
}

impl Collation {
    /// The order of the language that `tag` names, a BCP 47 tag such as `uk-UA` or a POSIX one
    /// such as `sv_SE.UTF-8`. A tag naming no language, such as `C`, or one the collation data
    /// has no rules for, gets Unicode's default order.
    pub fn new(tag: &str) -> Self {
        let bcp47 = tag
            .split(['.', '@'])
            .next()
            .unwrap_or_default()
            .replace('_', "-");
        let locale = bcp47.parse().unwrap_or(Locale::UNKNOWN);
        let mut preferences = CollatorPreferences::from(&locale);
        preferences.numeric_ordering = Some(CollationNumericOrdering::True);
        let collator = Collator::try_new(preferences, CollatorOptions::default())
            .or_else(|_| Collator::try_new(Default::default(), CollatorOptions::default()))
            .expect("the built-in collation data has Unicode's default order");
        Self {
            tag: tag.to_owned(),
            collator,
        }
    }

    /// The bytes that put `name` in its place: names in this order are their keys in byte order.
    fn key(&self, name: &str) -> Vec<u8> {
        let mut key = Vec::new();
        let Ok(()) = self.collator.write_sort_key_to(name, &mut key);
        key
    }
}

static COLLATION: LazyLock<RwLock<Arc<Collation>>> =
    LazyLock::new(|| RwLock::new(Arc::new(Collation::new("und"))));

/// Makes listings order names by the language `tag` names (see [`Collation::new`]), for the whole
/// process. Returns whether that changed the order in use: `false` when it follows `tag` already.
pub fn set_collation(tag: &str) -> bool {
    let mut collation = COLLATION.write().unwrap();
    if collation.tag == tag {
        return false;
    }
    *collation = Arc::new(Collation::new(tag));
    true
}

/// The order names go in: Unicode's default until [`set_collation`] picks a language. Each pick
/// makes a new one, so the order a listing used is still in use while
/// [`Arc::ptr_eq`] finds this the same.
pub fn collation() -> Arc<Collation> {
    COLLATION.read().unwrap().clone()
}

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

    /// Puts `entries` in this order, names going by [`collation`]. Items with
    /// the same size or date go by name A→Z either way round; an item with no
    /// date counts as the oldest, and a folder counts as empty.
    pub fn apply(self, entries: &mut Vec<Entry>) {
        self.apply_in(&collation(), entries);
    }

    /// [`Sort::apply`] with names going by `collation`.
    pub fn apply_in(self, collation: &Collation, entries: &mut Vec<Entry>) {
        // A key per name, made once: comparing two names in their language takes far longer
        // than comparing their keys, about eight times as long to sort 100,000 names.
        let mut keyed: Vec<(Vec<u8>, Entry)> = entries
            .drain(..)
            .map(|e| (collation.key(&e.name), e))
            .collect();
        keyed.sort_by(|(key_a, a), (key_b, b)| self.compare(a, key_a, b, key_b));
        entries.extend(keyed.into_iter().map(|(_, e)| e));
    }

    fn compare(self, a: &Entry, key_a: &[u8], b: &Entry, key_b: &[u8]) -> Ordering {
        // Names the collation can't tell apart, such as `file1` and `file01`, fall back to plain
        // character order so that the listing doesn't depend on the order the OS gave.
        let by_name = || key_a.cmp(key_b).then_with(|| a.name.cmp(&b.name));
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
            size_known: true,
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
    fn letters_beyond_ascii_go_by_the_alphabet() {
        let entries = names(&["Яр", "Іра", "Єва", "Еней", "zoo", "école", "apple"]);

        assert_eq!(
            sorted(Sort::default(), entries),
            ["apple", "école", "zoo", "Еней", "Єва", "Іра", "Яр"]
        );
    }

    fn sorted_in(tag: &str, entries: Vec<Entry>) -> Vec<String> {
        let mut entries = entries;
        Sort::default().apply_in(&Collation::new(tag), &mut entries);
        entries.into_iter().map(|e| e.name).collect()
    }

    #[test]
    fn a_language_orders_names_by_its_own_alphabet() {
        let ukrainian = names(&["Їжак", "Іра", "Ґава", "Гора", "apple"]);
        let swedish = names(&["Åsa", "zoo", "apple"]);

        assert_eq!(
            sorted_in("uk", ukrainian),
            ["Гора", "Ґава", "Іра", "Їжак", "apple"]
        );
        assert_eq!(sorted_in("sv_SE.UTF-8", swedish), ["apple", "zoo", "Åsa"]);
    }

    #[test]
    fn a_tag_naming_no_language_gets_unicodes_order() {
        for tag in ["C", "", "not a tag"] {
            assert_eq!(
                sorted_in(tag, names(&["Åsa", "zoo", "apple"])),
                ["apple", "Åsa", "zoo"]
            );
        }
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
    fn names_alike_but_for_case_or_zeros_still_have_a_fixed_order() {
        for entries in [
            names(&["a.txt", "A.txt", "file1", "file01"]),
            names(&["file01", "file1", "A.txt", "a.txt"]),
        ] {
            assert_eq!(
                sorted(Sort::default(), entries),
                ["a.txt", "A.txt", "file01", "file1"]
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
