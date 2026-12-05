//! Renaming several items of one folder at once, from a list of their names
//! edited as text: a name per line, in the items' order.

use std::{
    collections::{HashMap, HashSet},
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
};

use unicode_normalization::UnicodeNormalization as _;

use crate::{
    ops, t,
    transfer::{free_name, rename_no_replace},
};

/// Items of one folder being renamed, and the names in the folder they can't take.
pub struct Batch {
    paths: Vec<PathBuf>,
    taken: HashSet<OsString>,
}

/// What an edited list of names would do; see [`Batch::check`].
#[derive(Debug, Default, PartialEq)]
pub struct Checked {
    /// The lines that give their item another name, in order.
    pub changed: Vec<usize>,
    /// Why the list can't be used, each with the line that's in the way, in order.
    pub problems: Vec<(usize, String)>,
}

/// What [`rename`] did.
#[derive(Debug, Default)]
pub struct Renamed {
    /// The items that have their new names, as their old and new paths.
    pub done: Vec<(PathBuf, PathBuf)>,
    /// The items that have their old names still.
    pub failed: Vec<(PathBuf, io::Error)>,
}

impl Batch {
    /// `paths` are in one folder.
    pub fn new(paths: Vec<PathBuf>) -> Self {
        Self {
            paths,
            taken: HashSet::new(),
        }
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// The list to edit. A name that isn't text on one line is shown with
    /// what can't be shown replaced, and its line can't be changed.
    pub fn text(&self) -> String {
        let lines: Vec<String> = self.paths.iter().map(|p| shown(p).0).collect();
        lines.join("\n")
    }

    /// Tells the batch every name in its folder, its own items' included.
    pub fn set_folder(&mut self, names: &[OsString]) {
        let own: HashSet<OsString> = self.paths.iter().map(|p| key(file_name(p))).collect();
        self.taken = names.iter().map(|n| key(n)).collect();
        self.taken.retain(|name| !own.contains(name));
    }

    /// What renaming the items as `text` lists them would do.
    pub fn check(&self, text: &str) -> Checked {
        let lines = self.lines(text);
        let (count, items) = (lines.len(), self.paths.len());
        if count != items {
            let problem = t!("bulk-names-for-items", count = count, items = items);
            return Checked {
                changed: Vec::new(),
                problems: vec![(items.min(count - 1), problem)],
            };
        }
        let mut uses: HashMap<OsString, usize> = HashMap::new();
        for line in &lines {
            *uses.entry(key(OsStr::new(line))).or_default() += 1;
        }
        let mut checked = Checked::default();
        for (ix, (path, line)) in self.paths.iter().zip(lines).enumerate() {
            let (name, whole) = shown(path);
            if line == name {
                continue;
            }
            checked.changed.push(ix);
            let key = key(OsStr::new(line));
            let problem = if !whole {
                Some(t!("bulk-whole-only"))
            } else if let Some(problem) = ops::invalid_name(line) {
                Some(problem)
            } else if uses[&key] > 1 {
                Some(t!("bulk-twice", name = line))
            } else if self.taken.contains(&key) {
                Some(t!("name-exists", name = line))
            } else {
                None
            };
            checked
                .problems
                .extend(problem.map(|problem| (ix, problem)));
        }
        checked
    }

    /// The renames `text` asks for, as old and new paths; only for a `text`
    /// that [`Batch::check`] finds no problems in.
    pub fn renames(&self, text: &str) -> Vec<(PathBuf, PathBuf)> {
        let lines = self.lines(text);
        self.check(text)
            .changed
            .into_iter()
            .map(|ix| {
                (
                    self.paths[ix].clone(),
                    self.paths[ix].with_file_name(lines[ix]),
                )
            })
            .collect()
    }

    /// The names in `text`, where an empty line after the last one isn't a name.
    fn lines<'a>(&self, text: &'a str) -> Vec<&'a str> {
        let mut lines: Vec<&str> = text
            .split('\n')
            .map(|line| line.strip_suffix('\r').unwrap_or(line))
            .collect();
        if lines.len() == self.paths.len() + 1 && lines.last() == Some(&"") {
            lines.pop();
        }
        lines
    }
}

/// Every name in `dir`, hidden ones included; none if it can't be read.
pub fn names_in(dir: &Path) -> Vec<OsString> {
    let entries = std::fs::read_dir(dir).into_iter().flatten();
    entries.flatten().map(|e| e.file_name()).collect()
}

/// Renames each item of `pairs` from its first path to its second, all of
/// them in one folder, never replacing an item that isn't being renamed too.
/// Items can take each other's names. Items that swap names around all keep
/// their old ones when one of them can't be renamed.
pub fn rename(pairs: &[(PathBuf, PathBuf)]) -> Renamed {
    let holders: HashMap<OsString, usize> = pairs
        .iter()
        .enumerate()
        .map(|(ix, (from, _))| (key(file_name(from)), ix))
        .collect();
    let mut seen = vec![false; pairs.len()];
    let mut renamed = Renamed::default();
    for start in 0..pairs.len() {
        // Each item of the chain takes the name of the one after it, which has to go first.
        let mut chain = Vec::new();
        let mut next = Some(start);
        while let Some(ix) = next.filter(|&ix| !seen[ix]) {
            seen[ix] = true;
            chain.push(ix);
            next = holders.get(&key(file_name(&pairs[ix].1))).copied();
        }
        if chain.len() > 1 && next == Some(start) {
            let swap: Vec<_> = chain.iter().map(|&ix| &pairs[ix]).collect();
            renamed.swap(&swap);
        } else {
            for &ix in chain.iter().rev() {
                renamed.one(&pairs[ix]);
            }
        }
    }
    renamed
}

impl Renamed {
    fn one(&mut self, (from, to): &(PathBuf, PathBuf)) {
        match rename_no_replace(from, to) {
            Ok(()) => self.done.push((from.clone(), to.clone())),
            Err(e) => self.failed.push((from.clone(), e)),
        }
    }

    /// Renames `pairs`, each to the next one's old name and the last to the
    /// first one's, or none of them.
    fn swap(&mut self, pairs: &[&(PathBuf, PathBuf)]) {
        let (first, to) = pairs[0];
        let temp = free_name(&first.with_extension("spud-tmp"), false);
        // The first one steps aside so that the last one's new name is free.
        let mut steps: Vec<(&Path, &Path)> = vec![(first, &temp)];
        steps.extend(pairs[1..].iter().rev().map(|(f, t)| (&**f, &**t)));
        steps.push((&temp, to));
        for (ix, (from, to)) in steps.iter().enumerate() {
            let Err(e) = rename_no_replace(from, to) else {
                continue;
            };
            let mut why = crate::i18n::error_text(&e);
            for (from, to) in steps[..ix].iter().rev() {
                if let Err(e) = rename_no_replace(to, from) {
                    let (path, error) = (to.display().to_string(), crate::i18n::error_text(&e));
                    why = t!("bulk-one-is-now", why = why, path = path, error = error);
                }
            }
            let failed = |(from, _): &&(PathBuf, PathBuf)| {
                (from.clone(), io::Error::new(e.kind(), why.clone()))
            };
            self.failed.extend(pairs.iter().map(failed));
            return;
        }
        self.done.extend(pairs.iter().map(|&pair| pair.clone()));
    }
}

/// The name of the item at `path` as a line of text, and whether it's all there.
fn shown(path: &Path) -> (String, bool) {
    let name = file_name(path);
    match name.to_str() {
        Some(text) if !text.contains(['\n', '\r']) => (text.into(), true),
        _ => {
            let text = name.to_string_lossy();
            (text.replace(['\n', '\r'], "\u{fffd}"), false)
        }
    }
}

fn file_name(path: &Path) -> &OsStr {
    path.file_name().unwrap_or_default()
}

/// `name` in the one spelling that names the OS counts as the same share.
fn key(name: &OsStr) -> OsString {
    // shortcut: a folder that tells names apart by case (a case-sensitive APFS volume, or a
    // Windows folder marked so) counts two such names as one; ask the volume if that matters.
    if cfg!(target_os = "macos") {
        let text: String = name.to_string_lossy().nfc().collect();
        text.to_lowercase().into()
    } else if cfg!(windows) {
        name.to_string_lossy().to_lowercase().into()
    } else {
        name.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A folder for one test, removed when dropped.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder for one test holding the files `names`, each holding its name.
    fn scratch(test: &str, names: &[&str]) -> Scratch {
        let dir = std::env::temp_dir().join(format!("spud-bulk-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for name in names {
            fs::write(dir.join(name), name).unwrap();
        }
        Scratch(dir)
    }

    /// The folder's items as "name: what it holds", sorted.
    fn holds(dir: &Path) -> Vec<String> {
        let mut items: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| {
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                format!("{name}: {}", fs::read_to_string(&p).unwrap_or_default())
            })
            .collect();
        items.sort();
        items
    }

    fn pairs(dir: &Path, names: &[(&str, &str)]) -> Vec<(PathBuf, PathBuf)> {
        names
            .iter()
            .map(|(from, to)| (dir.join(from), dir.join(to)))
            .collect()
    }

    fn batch(names: &[&str]) -> Batch {
        Batch::new(names.iter().map(|n| Path::new("dir").join(n)).collect())
    }

    /// The problems of `text` as "line: problem", lines from 1.
    fn problems(batch: &Batch, text: &str) -> Vec<String> {
        let found = batch.check(text).problems;
        found
            .iter()
            .map(|(line, why)| format!("{}: {why}", line + 1))
            .collect()
    }

    #[test]
    fn the_list_has_a_name_per_line() {
        assert_eq!(batch(&["a.txt", "b"]).text(), "a.txt\nb");
    }

    #[test]
    fn only_the_lines_that_changed_are_renamed() {
        let batch = batch(&["a", "b", "c"]);
        let checked = batch.check("a\nx\nc");
        assert_eq!(checked.changed, [1]);
        assert_eq!(checked.problems, []);
        assert_eq!(
            batch.renames("a\nx\nc"),
            [(Path::new("dir").join("b"), Path::new("dir").join("x"))]
        );
    }

    #[test]
    fn names_pasted_with_windows_line_ends_and_a_last_empty_line_are_taken() {
        let batch = batch(&["a", "b"]);
        assert_eq!(batch.check("x\r\nb\r\n").problems, []);
        assert_eq!(batch.check("x\r\nb\r\n").changed, [0]);
        assert_eq!(batch.renames("x\r\nb\r\n")[0].1, Path::new("dir").join("x"));
    }

    #[test]
    fn a_list_with_lines_missing_or_to_spare_is_a_problem() {
        let batch = batch(&["a", "b", "c"]);
        assert_eq!(problems(&batch, "x\ny"), ["2: 2 names for 3 items"]);
        assert_eq!(
            problems(&batch, "a\nb\nc\nd\ne"),
            ["4: 5 names for 3 items"]
        );
        assert_eq!(problems(&batch, ""), ["1: 1 name for 3 items"]);
    }

    #[test]
    fn a_name_the_drive_cant_store_is_a_problem() {
        assert_eq!(
            problems(&batch(&["a", "b"]), "x/y\n"),
            ["1: Can't contain '/'", "2: Name is empty"]
        );
    }

    #[test]
    fn a_name_two_items_would_have_is_a_problem() {
        let batch = batch(&["a", "b", "c"]);
        assert_eq!(
            problems(&batch, "x\nx\nc"),
            ["1: \"x\" is here twice", "2: \"x\" is here twice"]
        );
        assert_eq!(
            problems(&batch, "a\na\nc"),
            ["2: \"a\" is here twice"],
            "the line that keeps its name isn't in the way"
        );
    }

    #[test]
    fn a_name_of_another_item_in_the_folder_is_a_problem() {
        let mut batch = batch(&["a", "b"]);
        batch.set_folder(&["a", "b", "c"].map(OsString::from));
        assert_eq!(problems(&batch, "c\nb"), ["1: \"c\" already exists"]);
        assert_eq!(problems(&batch, "b\na"), [] as [&str; 0]);
    }

    #[test]
    fn a_change_of_case_is_no_problem() {
        let mut batch = batch(&["a.txt", "b"]);
        batch.set_folder(&["a.txt", "b"].map(OsString::from));
        assert_eq!(problems(&batch, "A.TXT\nb"), [] as [&str; 0]);
        assert_eq!(batch.check("A.TXT\nb").changed, [0]);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn names_differing_only_in_case_are_one() {
        let mut batch = batch(&["a", "b"]);
        batch.set_folder(&["a", "b", "C.txt"].map(OsString::from));
        assert_eq!(
            problems(&batch, "c.TXT\nb"),
            ["1: \"c.TXT\" already exists"]
        );
        assert_eq!(problems(&batch, "B\nb"), ["1: \"B\" is here twice"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_isnt_text_on_one_line_stays_as_it_is() {
        use std::os::unix::ffi::OsStrExt as _;
        let odd = [
            OsStr::from_bytes(b"a\xff"),
            OsStr::new("b\nb"),
            OsStr::new("c\r"),
            OsStr::new("d"),
        ];
        let batch = Batch::new(odd.iter().map(|n| Path::new("dir").join(n)).collect());
        let text = batch.text();
        assert_eq!(text.lines().count(), 4, "{text:?}");
        assert_eq!(batch.check(&text), Checked::default());
        let edited = text.replace('d', "x").replace('b', "y");
        assert_eq!(batch.check(&edited).changed, [1, 3]);
        assert_eq!(
            problems(&batch, &edited),
            ["2: This name can only be changed by itself"]
        );
    }

    #[test]
    fn items_get_their_new_names() {
        let dir = scratch("plain", &["a", "b", "c"]);
        let renames = pairs(&dir, &[("a", "x"), ("b", "y")]);
        let renamed = rename(&renames);
        assert_eq!(holds(&dir), ["c: c", "x: a", "y: b"]);
        assert_eq!(renamed.done, renames);
        assert!(renamed.failed.is_empty());
    }

    #[test]
    fn names_move_along_whatever_the_order() {
        for (test, names) in [
            ("up", [("1", "2"), ("2", "3"), ("3", "4")]),
            ("down", [("3", "4"), ("2", "3"), ("1", "2")]),
        ] {
            let dir = scratch(test, &["1", "2", "3"]);
            let renamed = rename(&pairs(&dir, &names));
            assert_eq!(holds(&dir), ["2: 1", "3: 2", "4: 3"], "{test}");
            assert_eq!(renamed.done.len(), 3);
        }
    }

    #[test]
    fn items_swap_names() {
        let dir = scratch("swap", &["a", "b", "c", "d", "e"]);
        let names = [("a", "b"), ("b", "a"), ("c", "d"), ("d", "e"), ("e", "c")];
        let renamed = rename(&pairs(&dir, &names));
        assert_eq!(holds(&dir), ["a: b", "b: a", "c: e", "d: c", "e: d"]);
        let mut done = renamed.done;
        done.sort();
        assert_eq!(done, pairs(&dir, &names), "by their real old names");
    }

    #[test]
    fn a_name_changes_only_its_case() {
        let dir = scratch("case", &["a", "b"]);
        let renamed = rename(&pairs(&dir, &[("a", "A"), ("b", "B")]));
        assert_eq!(holds(&dir), ["A: a", "B: b"]);
        assert!(renamed.failed.is_empty());
    }

    #[test]
    fn an_item_that_isnt_renamed_is_never_replaced() {
        let dir = scratch("taken", &["a", "b", "c"]);
        let renamed = rename(&pairs(&dir, &[("a", "c"), ("b", "x")]));
        assert_eq!(holds(&dir), ["a: a", "c: c", "x: b"]);
        assert_eq!(renamed.done, pairs(&dir, &[("b", "x")]));
        assert_eq!(renamed.failed[0].0, dir.join("a"));
        assert_eq!(renamed.failed[0].1.kind(), io::ErrorKind::AlreadyExists);
    }

    #[test]
    fn an_item_whose_name_stays_taken_keeps_its_own() {
        let dir = scratch("blocked", &["a", "b", "c"]);
        let renamed = rename(&pairs(&dir, &[("a", "b"), ("b", "c")]));
        assert_eq!(holds(&dir), ["a: a", "b: b", "c: c"]);
        assert_eq!(renamed.done, []);
        assert_eq!(renamed.failed.len(), 2);
    }

    #[test]
    fn an_item_that_is_gone_is_the_only_one_left_out() {
        let dir = scratch("gone", &["a", "c"]);
        let renamed = rename(&pairs(&dir, &[("a", "x"), ("b", "y"), ("c", "z")]));
        assert_eq!(holds(&dir), ["x: a", "z: c"]);
        assert_eq!(renamed.failed[0].0, dir.join("b"));
        assert_eq!(renamed.failed[0].1.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn swapped_items_keep_their_names_when_one_of_them_is_gone() {
        let dir = scratch("swap-gone", &["a", "c"]);
        let renamed = rename(&pairs(&dir, &[("a", "b"), ("b", "c"), ("c", "a")]));
        assert_eq!(holds(&dir), ["a: a", "c: c"], "no temporary name is left");
        assert_eq!(renamed.done, []);
        assert_eq!(renamed.failed.len(), 3);
    }
}
