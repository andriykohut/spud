//! An archive's table of contents: what it holds, folder by folder, so that a
//! folder inside lists without going through the whole archive. Folders that
//! only deeper entries imply exist like the ones the archive records, and
//! names are made relative to the archive's top, leaving out any that would
//! reach outside it.

use std::{collections::HashMap, time::SystemTime};

/// One item in an archive, as its table of contents records it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Item {
    pub is_dir: bool,
    /// Unpacked size in bytes; 0 for folders.
    pub size: u64,
    /// Whether `size` is the real size.
    pub size_known: bool,
    pub modified: Option<SystemTime>,
    /// Whether its bytes are encrypted, so reading them takes a password.
    pub encrypted: bool,
    /// Its record's position among the archive's records, which reading its
    /// bytes goes by; 0 for a folder that only deeper entries imply.
    pub index: usize,
    /// What kind of link it is, if it is one.
    pub link: Option<Link>,
    /// Its permission bits (at most `0o7777`), where the format stores them.
    pub mode: Option<u32>,
}

impl Item {
    pub(super) const FOLDER: Item = Item {
        is_dir: true,
        size: 0,
        size_known: true,
        modified: None,
        encrypted: false,
        index: 0,
        link: None,
        mode: None,
    };
}

/// How an item links to another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Link {
    /// A link by path: a zip or 7z keeps the path as the item's bytes, a tar
    /// in its header.
    Symbolic,
    /// A tar's second name for an item recorded before it, named in its
    /// header.
    Hard,
}

/// The items of one archive, as a tree of folders.
#[derive(Debug)]
pub(super) struct Toc {
    /// Each folder's items by name, the archive's top first. Folders are
    /// found by walking down from the top rather than kept by their whole
    /// path, so a hostile archive's thousands-deep names cost memory in step
    /// with their length, not its square.
    folders: Vec<HashMap<String, Node>>,
    /// Whether reading the names took a password: a 7z whose names are
    /// encrypted.
    pub needs_password: bool,
    /// How many items [`Toc::add`] left out for a name that reaches outside
    /// the archive's top.
    pub left_out: usize,
}

#[derive(Debug)]
struct Node {
    item: Item,
    /// Where its items are in [`Toc::folders`], for a folder.
    folder: Option<usize>,
}

impl Toc {
    pub(super) fn new() -> Toc {
        Toc {
            folders: vec![HashMap::new()],
            needs_password: false,
            left_out: 0,
        }
    }

    /// Adds the item the archive records as `name`, along with the folders
    /// on its way. A name that is absolute, has a drive (`C:`) in any part,
    /// or climbs above the archive's top is left out and counted in
    /// [`Toc::left_out`]; one that names the top itself, such as `./`, is
    /// passed over. A folder stays a folder whatever else the archive records
    /// by its name; any other name recorded twice keeps the later record.
    pub(super) fn add(&mut self, name: &str, item: Item) {
        let Some(parts) = normalised(name) else {
            self.left_out += 1;
            return;
        };
        let Some((name, on_the_way)) = parts.split_last() else {
            return;
        };
        let parent = on_the_way
            .iter()
            .fold(0, |folder, part| self.subfolder(folder, part));
        match (
            self.folders[parent].get(*name).and_then(|old| old.folder),
            item.is_dir,
        ) {
            (Some(_), false) => {}
            (folder, is_dir) => {
                let folder = folder.or_else(|| is_dir.then(|| self.new_folder()));
                self.folders[parent].insert(name.to_string(), Node { item, folder });
            }
        }
    }

    /// The folder `name` in `folder`, made in place of any file by that name
    /// if there's none.
    fn subfolder(&mut self, folder: usize, name: &str) -> usize {
        if let Some(sub) = self.folders[folder].get(name).and_then(|n| n.folder) {
            return sub;
        }
        let sub = self.new_folder();
        self.folders[folder].insert(
            name.to_owned(),
            Node {
                item: Item::FOLDER,
                folder: Some(sub),
            },
        );
        sub
    }

    fn new_folder(&mut self) -> usize {
        self.folders.push(HashMap::new());
        self.folders.len() - 1
    }

    /// Where the folder at the `/`-separated `path` is in `folders`.
    fn find(&self, path: &str) -> Option<usize> {
        path.split('/')
            .filter(|part| !part.is_empty())
            .try_fold(0, |folder, part| self.folders[folder].get(part)?.folder)
    }

    /// The items directly in the folder at `path` (`""` for the top), with
    /// their names; `None` if `path` isn't a folder.
    pub(super) fn folder(&self, path: &str) -> Option<impl Iterator<Item = (&str, &Item)>> {
        let items = &self.folders[self.find(path)?];
        Some(items.iter().map(|(name, node)| (name.as_str(), &node.item)))
    }

    /// The item at `path`; `None` if there's none, or for the top (`""`),
    /// which is the archive rather than an item in it.
    pub(super) fn item(&self, path: &str) -> Option<&Item> {
        let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
        Some(&self.folders[self.find(parent)?].get(name)?.item)
    }

    /// How many items are inside the folder at `path`, at any depth, and the
    /// total of their sizes, at most `u64::MAX`; `None` if `path` isn't a
    /// folder.
    pub(super) fn count(&self, path: &str) -> Option<(u64, u64)> {
        let (mut items, mut bytes) = (0, 0u64);
        let mut folders = vec![self.find(path)?];
        while let Some(folder) = folders.pop() {
            for node in self.folders[folder].values() {
                items += 1;
                match node.folder {
                    Some(sub) => folders.push(sub),
                    // A hostile zip64 can record any size.
                    None => bytes = bytes.saturating_add(node.item.size),
                }
            }
        }
        Some((items, bytes))
    }

    /// Every item inside the folder at `path`, at any depth, with its
    /// `/`-separated path from that folder; a folder comes before what it
    /// holds. `None` if `path` isn't a folder.
    pub(super) fn under(&self, path: &str) -> Option<Vec<(String, Item)>> {
        let mut items = Vec::new();
        let mut folders = vec![(String::new(), self.find(path)?)];
        while let Some((prefix, folder)) = folders.pop() {
            for (name, node) in &self.folders[folder] {
                let path = format!("{prefix}{name}");
                if let Some(sub) = node.folder {
                    folders.push((format!("{path}/"), sub));
                }
                items.push((path, node.item));
            }
        }
        Some(items)
    }
}

/// The parts of `name`'s path from the archive's top, taking `\` as a
/// separator too and resolving `.` and `..`, none for the top itself; `None`
/// if it is absolute, has a drive (`C:`) in any part, or climbs above the top.
pub(super) fn normalised(name: &str) -> Option<Vec<&str>> {
    if name.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts = Vec::new();
    for part in name.split(['/', '\\']) {
        match part.as_bytes() {
            b"" | b"." => {}
            b".." => {
                parts.pop()?;
            }
            // On Windows, joining a part such as `C:` or `C:x` to a place inside the archive
            // leaves the archive's whole path behind.
            [letter, b':', ..] if letter.is_ascii_alphabetic() => return None,
            _ => parts.push(part),
        }
    }
    Some(parts)
}
