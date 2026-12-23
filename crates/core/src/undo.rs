//! Undoing a finished file operation from a record of what it did. An undo
//! reverses only what is still as the operation left it: an item changed or
//! taken since is left alone and reported, never overwritten or deleted.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
    time::{Duration, SystemTime},
};

use crate::{
    archive, bulk, ops,
    recycle::{self, NotBinned},
    transfer::{self, Clash, Placed, Progress, Report, Transfer},
};

/// What a finished file operation did, enough to undo it.
#[derive(Debug, Clone)]
pub enum Done {
    /// Sent these items to the Recycle Bin.
    Binned(Vec<PathBuf>),
    /// Renamed these items of one folder, as their old and new paths.
    Renamed(Vec<(PathBuf, PathBuf)>),
    /// Created these folders, each inside the one before.
    MadeFolders(Vec<PathBuf>),
    /// Copied or moved the items in `placed`, after creating the folders in
    /// `made` to hold them, finishing at `at`.
    Transferred {
        how: Transfer,
        placed: Vec<Placed>,
        made: Vec<PathBuf>,
        at: SystemTime,
    },
}

impl Done {
    /// Folders whose contents undoing this changes.
    pub fn folders(&self) -> Vec<PathBuf> {
        let paths: Vec<&PathBuf> = match self {
            Done::Binned(paths) => paths.iter().collect(),
            Done::Renamed(renamed) => renamed.iter().map(|(from, _)| from).collect(),
            Done::MadeFolders(made) => made.first().into_iter().collect(),
            Done::Transferred { placed, made, .. } => placed
                .iter()
                .flat_map(|p| [&p.source, &p.dest])
                .chain(made.first())
                .collect(),
        };
        let mut folders: Vec<PathBuf> = paths
            .into_iter()
            .filter_map(|p| p.parent().map(Path::to_path_buf))
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }
}

/// Undoes `done` as far as the items it touched are still as it left them,
/// following the pause and cancel requests in `progress`. The report lists
/// the items left alone in `left` and what went wrong in `failed`.
///
/// A copy counts as changed once anything in it was modified after the copy
/// finished; it goes to the Recycle Bin, and an item it replaced comes back
/// from there. A moved or renamed item goes back unless its old place is
/// taken, edits and all.
pub fn undo(done: &Done, progress: &Progress) -> Report {
    let mut report = Report::default();
    match done {
        Done::Binned(paths) => restore(paths, &mut report),
        Done::Renamed(renamed) => {
            let back: Vec<_> = renamed
                .iter()
                .map(|(from, to)| (to.clone(), from.clone()))
                .collect();
            for (path, e) in bulk::rename(&back).failed {
                // Gone, or something has its old name.
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::AlreadyExists
                ) {
                    report.left.push(path);
                } else {
                    report.failed.push((path, crate::i18n::error_text(&e)));
                }
            }
        }
        Done::MadeFolders(made) => report.left.extend(remove_empty(made)),
        Done::Transferred {
            how,
            placed,
            made,
            at,
        } => {
            match how {
                Transfer::Copy | Transfer::Extract | Transfer::Pack => {
                    uncopy(placed, *at, &mut report)
                }
                Transfer::Move => unmove(placed, progress, &mut report),
            }
            // Folders still holding something they kept are part of what's reported.
            remove_empty(made);
        }
    }
    report.cancelled = progress.cancelled.load(Relaxed);
    report
}

/// Brings `paths` back from the Recycle Bin, each as the item most recently
/// deleted from there, unless its place is taken or it's no longer in the bin.
fn restore(paths: &[PathBuf], report: &mut Report) {
    let found = match bin::latest(paths) {
        Ok(found) => found,
        Err(e) => {
            return report
                .failed
                .extend(paths.iter().map(|p| (p.clone(), e.clone())));
        }
    };
    let mut items = Vec::new();
    for (path, item) in paths.iter().zip(found) {
        match item {
            Some(item) if path.symlink_metadata().is_err() => items.push((path.clone(), item)),
            _ => report.left.push(path.clone()),
        }
    }
    put_back(items, report);
}

/// Restores `items` from the Recycle Bin, noting the ones that didn't come back.
fn put_back(items: Vec<(PathBuf, bin::Item)>, report: &mut Report) {
    let paths: Vec<PathBuf> = items.iter().map(|(p, _)| p.clone()).collect();
    if let Err(e) = bin::restore(items.into_iter().map(|(_, item)| item).collect()) {
        report.failed.extend(
            paths
                .into_iter()
                .filter(|p| p.symlink_metadata().is_err())
                .map(|p| (p, e.clone())),
        );
    }
}

/// Sends the copies in `placed` to the Recycle Bin unless they changed since
/// `at`, and brings back from the bin the items they replaced. A copy that
/// can't go to the bin is deleted for good while its original is still there,
/// on disk or inside an archive.
fn uncopy(placed: &[Placed], at: SystemTime, report: &mut Report) {
    let (undo, left): (Vec<&Placed>, Vec<&Placed>) =
        placed.iter().partition(|p| !changed_since(&p.dest, at));
    report.left.extend(left.into_iter().map(|p| p.dest.clone()));
    // Looked up before the copies join them in the bin under the same names.
    let replaced = old_items(&undo, report);
    let dests: Vec<PathBuf> = undo.iter().map(|p| p.dest.clone()).collect();
    for (dest, why) in recycle::to_bin(&dests) {
        match why {
            NotBinned::CantGo => match undo.iter().find(|p| p.dest == dest) {
                Some(p)
                    if p.source.symlink_metadata().is_ok() || archive::entry(&p.source).is_ok() =>
                {
                    if let Err(e) = ops::remove(&dest) {
                        report.failed.push((dest, crate::i18n::error_text(&e)));
                    }
                }
                _ => report.left.push(dest),
            },
            NotBinned::Failed(e) => report.failed.push((dest, e)),
        }
    }
    put_back(free(replaced), report);
}

/// Moves the items in `placed` back where they came from, unless an item is
/// gone or its old place is taken, and brings back from the Recycle Bin the
/// items they replaced.
fn unmove(placed: &[Placed], progress: &Progress, report: &mut Report) {
    let (back, left): (Vec<&Placed>, Vec<&Placed>) = placed
        .iter()
        .partition(|p| p.dest.symlink_metadata().is_ok() && p.source.symlink_metadata().is_err());
    report.left.extend(left.into_iter().map(|p| p.dest.clone()));
    let replaced = old_items(&back, report);
    let sources: Vec<PathBuf> = back.iter().map(|p| p.dest.clone()).collect();
    let dests: Vec<PathBuf> = back.iter().map(|p| p.source.clone()).collect();
    let moved = transfer::run(
        &sources,
        &dests,
        Transfer::Move,
        Clash::Skip,
        false,
        progress,
    );
    report.failed.extend(moved.failed);
    put_back(free(replaced), report);
}

/// The Recycle Bin items that the items in `placed` replaced, with their paths.
fn old_items(placed: &[&Placed], report: &mut Report) -> Vec<(PathBuf, bin::Item)> {
    let paths: Vec<PathBuf> = placed
        .iter()
        .filter(|p| p.replaced)
        .map(|p| p.dest.clone())
        .collect();
    match bin::latest(&paths) {
        Ok(found) => paths
            .into_iter()
            .zip(found)
            .filter_map(|(path, item)| Some((path, item?)))
            .collect(),
        Err(e) => {
            report
                .failed
                .extend(paths.into_iter().map(|p| (p, e.clone())));
            Vec::new()
        }
    }
}

/// The items whose place is free again.
fn free(items: Vec<(PathBuf, bin::Item)>) -> Vec<(PathBuf, bin::Item)> {
    items
        .into_iter()
        .filter(|(path, _)| path.symlink_metadata().is_err())
        .collect()
}

/// Removes the folders in `made`, deepest first, while they're empty;
/// returns the first one that isn't.
fn remove_empty(made: &[PathBuf]) -> Option<PathBuf> {
    made.iter()
        .rev()
        .find(|dir| fs::remove_dir(dir).is_err() && dir.symlink_metadata().is_ok())
        .cloned()
}

/// Whether anything in the tree at `path` was modified after `at`, or it's gone.
fn changed_since(path: &Path, at: SystemTime) -> bool {
    // FAT stores modification times rounded to 2 seconds.
    let limit = at + Duration::from_secs(2);
    fn changed(path: &Path, limit: SystemTime) -> bool {
        let Ok(meta) = path.symlink_metadata() else {
            return true;
        };
        meta.modified().map_or(true, |t| t > limit)
            || (meta.is_dir()
                && fs::read_dir(path).map_or(true, |mut entries| {
                    entries.any(|e| e.map_or(true, |e| changed(&e.path(), limit)))
                }))
    }
    changed(path, limit)
}

/// The Recycle Bin and the freedesktop trash, which list their items with
/// where each came from.
#[cfg(not(target_os = "macos"))]
mod bin {
    use std::path::{Path, PathBuf};

    pub type Item = trash::TrashItem;

    /// The Recycle Bin item most recently deleted from each of `paths`.
    pub fn latest(paths: &[PathBuf]) -> Result<Vec<Option<Item>>, String> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let items = trash::os_limited::list().map_err(|e| e.to_string())?;
        Ok(paths
            .iter()
            .map(|path| {
                let path = recorded(path);
                items
                    .iter()
                    .filter(|i| i.original_parent.join(&i.name) == path)
                    .max_by_key(|i| i.time_deleted)
                    .cloned()
            })
            .collect())
    }

    /// `path` as the bin records it: the freedesktop trash resolves links in
    /// the item's folder.
    fn recorded(path: &Path) -> PathBuf {
        let resolved = || Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?));
        if cfg!(windows) {
            path.to_path_buf()
        } else {
            resolved().unwrap_or_else(|| path.to_path_buf())
        }
    }

    pub fn restore(items: Vec<Item>) -> Result<(), String> {
        if items.is_empty() {
            return Ok(());
        }
        trash::os_limited::restore_all(items).map_err(|e| e.to_string())
    }
}

/// The macOS Trash, which has no API to list it: an item comes back from
/// where this process saw it go.
#[cfg(target_os = "macos")]
mod bin {
    use std::{collections::HashMap, fs, path::PathBuf};

    use crate::{recycle, transfer};

    /// An item's old path and its path in the Trash.
    pub type Item = (PathBuf, PathBuf);

    /// The Trash item this process last sent there from each of `paths`.
    pub fn latest(paths: &[PathBuf]) -> Result<Vec<Option<Item>>, String> {
        let trashed: HashMap<PathBuf, PathBuf> = recycle::trashed().into_iter().collect();
        Ok(paths
            .iter()
            .map(|path| Some((path.clone(), trashed.get(path)?.clone())))
            .collect())
    }

    pub fn restore(items: Vec<Item>) -> Result<(), String> {
        for (path, at) in items {
            path.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| transfer::rename_no_replace(&at, &path))
                .map_err(|e| crate::i18n::error_text(&e))?;
        }
        Ok(())
    }
}
