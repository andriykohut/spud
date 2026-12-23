//! Copying and moving files and folders. A folder that already exists is
//! merged into, item by item; any other item whose destination already exists
//! is settled by the transfer's [`Clash`] policy. Replacing never loses the old
//! item: the new one lands under a temporary name first, then the old one goes
//! to the Recycle Bin and the new one takes its name. An old item that can't go
//! to the bin is deleted for good only once the user agreed to that for it.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::{Duration, SystemTime},
};

use crate::{
    archive,
    i18n::error_text,
    ops::{invalid_name, remove},
    recycle::{self, NotBinned},
    t,
};

pub(crate) use os::rename_no_replace;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
    /// Copies out of archives: an item inside one to its destination, or a
    /// whole archive file into the folder its destination names.
    Extract,
    /// Packs the sources, items of one folder, into the new archive file that
    /// is the one destination, in the format its name ends with.
    Pack,
}

/// What a transfer does with an item whose destination already exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clash {
    /// Leaves it and lists it in [`Report::conflicts`] for the user to decide.
    Ask,
    /// Leaves it.
    Skip,
    /// Replaces the existing item, which goes to the Recycle Bin.
    Overwrite,
    /// Replaces the existing item when the incoming one was modified later; leaves it otherwise.
    OverwriteOlder,
    /// Puts the incoming item next to the existing one as `name (2).ext`, with
    /// the first free number; a folder gets the number after its whole name.
    KeepBoth,
}

/// An item left where it was because its destination already existed.
#[derive(Debug, Clone)]
pub struct Conflict {
    pub source: PathBuf,
    pub dest: PathBuf,
    /// The source's facts when the clash was found.
    pub new: Facts,
    /// The existing item's facts when the clash was found.
    pub existing: Facts,
    /// Whether replacing it was tried and it can't go to the Recycle Bin, so
    /// replacing it deletes it for good.
    pub no_bin: bool,
}

/// What a conflict list shows of an item, held apart from any file so that an
/// item inside an archive can state it too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Facts {
    pub is_dir: bool,
    /// Size in bytes.
    pub size: u64,
    pub modified: Option<SystemTime>,
}

impl From<&fs::Metadata> for Facts {
    fn from(meta: &fs::Metadata) -> Self {
        Facts {
            is_dir: meta.is_dir(),
            size: meta.len(),
            modified: meta.modified().ok(),
        }
    }
}

/// What to do with an item whose destination exists, as [`settle`] decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Settle {
    Ask,
    Skip,
    Replace,
    KeepBoth,
}

/// What `on_clash` makes of an incoming item `new` whose destination
/// `existing` is there: decided before anything is written. Under
/// [`Clash::OverwriteOlder`] an incoming item that is older than `existing`, or
/// as old, is skipped.
pub(crate) fn settle(on_clash: Clash, new: &Facts, existing: &Path) -> Settle {
    match on_clash {
        Clash::Ask => Settle::Ask,
        Clash::Skip => Settle::Skip,
        Clash::Overwrite => Settle::Replace,
        Clash::OverwriteOlder => {
            let modified = existing.symlink_metadata().and_then(|m| m.modified()).ok();
            if new.modified > modified {
                Settle::Replace
            } else {
                Settle::Skip
            }
        }
        Clash::KeepBoth => Settle::KeepBoth,
    }
}

/// Why [`swap_in`] left the old item where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Swap {
    /// The old item can't go to the Recycle Bin and deleting it for good wasn't allowed.
    NoBin,
    /// What went wrong, in spud's words.
    Failed(String),
}

/// Puts the finished item `temp` in place of the existing `dst`: `dst` goes to
/// the Recycle Bin, or is deleted for good where it can't go there and
/// `for_good` allows it, and `temp` is renamed to `dst`. `Ok(true)` means the
/// old item went to the bin, `Ok(false)` that it was deleted. When `dst`
/// stays, `put_back` runs to take `temp` away, and the error says why; if the
/// final rename fails, `dst` is already gone and the error names where the new
/// item is.
pub(crate) fn swap_in(
    temp: &Path,
    dst: &Path,
    for_good: bool,
    put_back: impl FnOnce(),
) -> Result<bool, Swap> {
    let refused = recycle::to_bin(&[dst.to_path_buf()])
        .pop()
        .map(|(_, why)| why);
    match &refused {
        None => {}
        Some(NotBinned::CantGo) if for_good => {
            if let Err(e) = remove(dst) {
                put_back();
                let error = error_text(&e);
                return Err(Swap::Failed(t!("transfer-cant-delete-old", error = error)));
            }
        }
        Some(NotBinned::CantGo) => {
            put_back();
            return Err(Swap::NoBin);
        }
        Some(NotBinned::Failed(e)) => {
            put_back();
            let error = e.to_string();
            return Err(Swap::Failed(t!("transfer-cant-bin-old", error = error)));
        }
    }
    if let Err(e) = os::rename_no_replace(temp, dst) {
        let (error, path) = (error_text(&e), temp.display().to_string());
        return Err(Swap::Failed(t!(
            "transfer-new-one-at",
            error = error,
            path = path
        )));
    }
    Ok(refused.is_none())
}

/// An item a transfer put in place, and where it came from.
#[derive(Debug, Clone)]
pub struct Placed {
    /// Where it came from; after a copy it's still there.
    pub source: PathBuf,
    pub dest: PathBuf,
    /// Whether an item already at `dest` went to the Recycle Bin for it.
    pub replaced: bool,
}

/// How far a running transfer has got, and requests to pause or cancel it.
/// The transfer updates and reads it as it goes, so another thread can use it
/// at any time.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes copied so far.
    pub done: AtomicU64,
    /// Bytes to copy in all. A move within one drive copies nothing; a move
    /// across drives adds each item as it starts on it.
    pub total: AtomicU64,
    /// Name of the file being copied.
    pub current: Mutex<String>,
    /// While set, the transfer waits, mid-file where the OS allows it.
    pub paused: AtomicBool,
    /// Once set, the transfer stops; a half-copied file is removed, and what
    /// already finished stays.
    pub cancelled: AtomicBool,
}

impl Progress {
    /// Waits while the transfer is paused; false once it's cancelled.
    pub(crate) fn proceed(&self) -> bool {
        while self.paused.load(Relaxed) && !self.cancelled.load(Relaxed) {
            thread::sleep(Duration::from_millis(50));
        }
        !self.cancelled.load(Relaxed)
    }
}

/// How a transfer went.
#[derive(Debug, Default)]
pub struct Report {
    /// Sources transferred with everything in them.
    pub finished: Vec<PathBuf>,
    /// Items left for the user to decide on: under [`Clash::Ask`], and items
    /// to be replaced whose existing item can't go to the Recycle Bin.
    pub conflicts: Vec<Conflict>,
    /// Items that failed, with the reason the OS gave.
    pub failed: Vec<(PathBuf, String)>,
    /// Items copied whole whose copy didn't keep all of the original's
    /// details, with what it lost and why, such as `its dates weren't kept
    /// (Permission denied)`. What the destination can't store at all, such as
    /// permissions on FAT, isn't counted.
    pub details_lost: Vec<(PathBuf, String)>,
    /// Whether it stopped early because it was cancelled.
    pub cancelled: bool,
    /// What it put in place, outermost items only: a folder it created
    /// stands for everything in it.
    pub placed: Vec<Placed>,
    /// Folders it created to hold missing destinations, each inside the one before.
    pub made: Vec<PathBuf>,
    /// Items an undo left alone because they changed since the operation.
    pub left: Vec<PathBuf>,
}

impl Report {
    /// Whether anything is left to decide on, failed, or lost details.
    pub fn has_problems(&self) -> bool {
        !self.conflicts.is_empty() || !self.failed.is_empty() || !self.details_lost.is_empty()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        match self.conflicts.len() {
            0 => {}
            n => parts.push(t!("report-conflicts", count = n)),
        }
        if let Some((path, reason)) = self.failed.first() {
            parts.push(t!(
                "report-failed",
                count = self.failed.len(),
                name = name(path),
                reason = reason.as_str()
            ));
        }
        match self.details_lost.as_slice() {
            [] => {}
            [(path, what)] => parts.push(t!(
                "report-detail-lost",
                name = name(path),
                what = what.as_str()
            )),
            [(path, what), ..] => parts.push(t!(
                "report-details-lost",
                count = self.details_lost.len(),
                name = name(path),
                what = what.as_str()
            )),
        }
        f.write_str(&parts.join(" · "))
    }
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

/// Where each of `sources` goes when the user types `to`, resolved against
/// `base`: inside the folder `to` names, or, for a single source when `to`
/// doesn't end in a separator, `to` itself.
pub fn destinations(sources: &[PathBuf], base: &Path, to: &str) -> Vec<PathBuf> {
    let to_path = base.join(to);
    let into_folder = sources.len() != 1 || to.ends_with(std::path::is_separator);
    sources
        .iter()
        .map(|src| match src.file_name() {
            Some(name) if into_folder => to_path.join(name),
            _ => to_path.clone(),
        })
        .collect()
}

/// Checks sending `sources`, items of one folder, to `dests`, as given by
/// [`destinations`]: `Err` with why it can't run, such as a destination in
/// an archive, which nothing changes; or a note worth showing before it does,
/// such as a folder it will create.
pub fn check(sources: &[PathBuf], dests: &[PathBuf]) -> Result<Option<String>, String> {
    let (Some(first_src), Some(first_dst)) = (sources.first(), dests.first()) else {
        return Ok(None);
    };
    let folder = first_dst.parent().unwrap_or(first_dst);
    if let Some((file, _)) = archive::boundary(folder) {
        return Err(archive::read_only(&file));
    }
    let (from, into) = (
        resolve(first_src.parent().unwrap_or(first_src)),
        resolve(folder),
    );
    for (src, dst) in sources.iter().zip(dests) {
        let (Some(src_name), Some(dst_name)) = (src.file_name(), dst.file_name()) else {
            return Err(t!("transfer-type-name"));
        };
        if let Some(problem) = invalid_name(&dst_name.to_string_lossy()) {
            return Err(problem);
        }
        let (src, dst) = (from.join(src_name), into.join(dst_name));
        if dst == src {
            return Err(match sources.len() {
                1 => t!("transfer-already-there"),
                _ => t!("transfer-already-there-many"),
            });
        }
        if dst.starts_with(&src) {
            return Err(t!("transfer-into-itself"));
        }
    }
    if let Some(note) = will_create(folder) {
        return Ok(Some(note));
    }
    if let ([src], [dst]) = (sources, dests)
        && dst.symlink_metadata().is_ok()
        && !(is_folder(src) && is_dir(dst))
    {
        return Ok(Some(t!("name-exists", name = name(dst))));
    }
    Ok(None)
}

/// Checks extracting into `folder`: `Err` with why nothing can be written
/// there, which is a folder inside an archive (an archive file included) or a
/// last name the OS refuses; a note that it will be created when it's missing.
pub fn check_into(folder: &Path) -> Result<Option<String>, String> {
    if let Some((file, _)) = archive::boundary(folder) {
        return Err(archive::read_only(&file));
    }
    if let Some(problem) = folder
        .file_name()
        .and_then(|n| invalid_name(&n.to_string_lossy()))
    {
        return Err(problem);
    }
    Ok(will_create(folder))
}

/// The note that `folder` will be created, naming it from the first folder
/// missing on down; `None` when it exists.
fn will_create(folder: &Path) -> Option<String> {
    let there = folder.ancestors().find(|a| a.symlink_metadata().is_ok());
    if there == Some(folder) {
        return None;
    }
    let new = there
        .and_then(|there| folder.strip_prefix(there).ok())
        .unwrap_or(folder);
    Some(t!(
        "transfer-will-create",
        folder = new.display().to_string()
    ))
}

/// Checks packing into the new archive file `dest`: `Err` with why it can't
/// run, which is a name missing (as in `.zip`, all ending, or a path ending
/// in a separator), refused by the OS, not ending in a format spud packs or
/// already taken, or a place where [`check_into`] says nothing can be
/// written; a note that its folder will be created when it's missing.
pub fn check_pack(dest: &Path) -> Result<Option<String>, String> {
    let name = dest.file_name().unwrap_or_default().to_string_lossy();
    // `file_name` passes over a separator at the end, as in `a.zip\`, which names a folder.
    let path = dest.as_os_str().to_string_lossy();
    if archive::stem(&name).is_empty() || path.ends_with(std::path::is_separator) {
        return Err(t!("transfer-type-name"));
    }
    if let Some(problem) = invalid_name(&name) {
        return Err(problem);
    }
    if archive::pack_ending(&name).is_none() {
        return Err(t!("pack-pick-format"));
    }
    if dest.symlink_metadata().is_ok() {
        return Err(t!("transfer-already-there"));
    }
    check_into(dest.parent().unwrap_or(dest))
}

/// Whether `path` is a folder, one inside an archive included.
fn is_folder(path: &Path) -> bool {
    match archive::boundary(path) {
        Some((_, inner)) if !inner.as_os_str().is_empty() => {
            archive::entry(path).is_ok_and(|e| e.is_dir)
        }
        _ => is_dir(path),
    }
}

/// `dir` spelled the way the OS stores it, as far as it exists, so that two
/// spellings of one folder compare equal.
fn resolve(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find_map(|a| Some(a.canonicalize().ok()?.join(dir.strip_prefix(a).ok()?)))
        .unwrap_or_else(|| dir.to_path_buf())
}

/// Copies or moves each of `sources` to the matching path in `dests`, creating
/// missing folders on the way and settling existing destinations by
/// `on_clash`, and reports how it went. Does nothing when [`check`] finds a
/// problem. Follows the pause and cancel requests in `progress`.
///
/// [`Transfer::Extract`] reads each source that is an item inside an archive
/// like a copied file, and each that is an archive file whole, into the folder
/// its destination names: its one top-level item straight in, several in a new
/// folder named after the archive. It checks each folder it writes into with
/// [`check_into`] rather than running [`check`].
///
/// [`Transfer::Pack`] packs `sources` into the one archive file `dests` holds,
/// which it never replaces: when that name is taken, every source fails.
/// `on_clash` and `for_good` play no part in it.
///
/// A move within one drive renames; across drives each file is copied, its
/// size checked against the original, and only then is the original deleted.
/// An item being replaced that can't go to the Recycle Bin is deleted for good
/// with `for_good`, and left as a conflict marked [`Conflict::no_bin`] without.
pub fn run(
    sources: &[PathBuf],
    dests: &[PathBuf],
    how: Transfer,
    on_clash: Clash,
    for_good: bool,
    progress: &Progress,
) -> Report {
    if how == Transfer::Extract {
        return archive::extract(sources, dests, on_clash, for_good, progress);
    }
    if how == Transfer::Pack {
        return archive::pack(sources, &dests[0], progress);
    }
    let mut copier = Copier {
        how,
        on_clash,
        for_good,
        progress,
        done: 0,
        skipped: 0,
        interrupted: false,
        inside_new: false,
        report: Report::default(),
    };
    if let Err(problem) = check(sources, dests) {
        for src in sources {
            copier.fail(src, problem.clone());
        }
        return copier.report;
    }
    if how == Transfer::Copy {
        let total = sources.iter().map(|src| tree_size(src)).sum();
        progress.total.store(total, Relaxed);
    }
    for (src, dst) in sources.iter().zip(dests) {
        let problems = copier.problems();
        copier.interrupted = false;
        if let Some(parent) = dst.parent() {
            let missing: Vec<PathBuf> = parent
                .ancestors()
                .take_while(|a| !a.as_os_str().is_empty() && a.symlink_metadata().is_err())
                .map(Path::to_path_buf)
                .collect();
            if let Err(e) = fs::create_dir_all(parent) {
                copier.fail(src, error_text(&e));
                continue;
            }
            copier.report.made.extend(missing.into_iter().rev());
        }
        copier.transfer(src, dst);
        if copier.interrupted {
            break;
        }
        if copier.problems() == problems {
            copier.report.finished.push(src.clone());
        }
    }
    copier.report.cancelled = progress.cancelled.load(Relaxed);
    copier.report
}

struct Copier<'a> {
    how: Transfer,
    on_clash: Clash,
    for_good: bool,
    progress: &'a Progress,
    /// Bytes of the files finished so far.
    done: u64,
    /// Items `on_clash` left where they were.
    skipped: usize,
    /// Whether a cancel stopped the current source part way.
    interrupted: bool,
    /// Whether the item being transferred is inside a folder this transfer
    /// created, or a temporary copy, so it isn't noted in `report.placed`.
    inside_new: bool,
    report: Report,
}

impl Copier<'_> {
    /// Items left behind so far: conflicts, failures and skipped items.
    fn problems(&self) -> usize {
        self.report.conflicts.len() + self.report.failed.len() + self.skipped
    }

    fn transfer(&mut self, src: &Path, dst: &Path) {
        match self.how {
            Transfer::Copy => self.copy(src, dst),
            Transfer::Move => self.move_item(src, dst),
            Transfer::Extract => unreachable!("run hands extracting to archive::extract"),
            Transfer::Pack => unreachable!("run hands packing to archive::pack"),
        }
    }

    fn place(&mut self, src: &Path, dst: &Path, replaced: bool) {
        if !self.inside_new {
            self.report.placed.push(Placed {
                source: src.to_path_buf(),
                dest: dst.to_path_buf(),
                replaced,
            });
        }
    }

    fn advance(&mut self, bytes: u64) {
        self.done += bytes;
        self.progress.done.store(self.done, Relaxed);
    }

    /// Settles `src`, whose destination `dst` already exists, the way
    /// `on_clash` says; false when `src` is left where it is.
    fn clash(&mut self, src: &Path, dst: &Path) -> bool {
        let new = match src.symlink_metadata() {
            Ok(meta) => Facts::from(&meta),
            Err(e) => {
                self.fail(src, error_text(&e));
                return false;
            }
        };
        match settle(self.on_clash, &new, dst) {
            Settle::Ask => {
                self.conflict(src, dst, false);
                false
            }
            Settle::Skip => {
                self.skipped += 1;
                false
            }
            Settle::Replace => {
                self.replace(src, dst);
                true
            }
            Settle::KeepBoth => {
                self.transfer(src, &free_name(dst, new.is_dir));
                true
            }
        }
    }

    /// Leaves `src` for the user to decide on.
    fn conflict(&mut self, src: &Path, dst: &Path, no_bin: bool) {
        match (src.symlink_metadata(), dst.symlink_metadata()) {
            (Ok(new), Ok(existing)) => self.report.conflicts.push(Conflict {
                source: src.to_path_buf(),
                dest: dst.to_path_buf(),
                new: Facts::from(&new),
                existing: Facts::from(&existing),
                no_bin,
            }),
            (Err(e), _) | (_, Err(e)) => self.fail(src, error_text(&e)),
        }
    }

    /// Puts `src` in place of the existing `dst`: `src` lands under a
    /// temporary name next to `dst`, then `dst` goes to the Recycle Bin, or
    /// is deleted for good where it can't go there and `for_good` allows it,
    /// and `src` takes its name. A copy that fails or is cancelled, or a `dst`
    /// that stays, leaves `dst` as it was; one that can't go to the bin
    /// without `for_good` makes `src` a conflict.
    fn replace(&mut self, src: &Path, dst: &Path) {
        let temp = format!("{}.spud-tmp", name(dst));
        let temp = free_name(&dst.with_file_name(temp), is_dir(src));
        let renamed = self.how == Transfer::Move && os::rename_no_replace(src, &temp).is_ok();
        if !renamed {
            // A move across drives copies, and deletes the original only once the swap is done.
            let (how, inside_new, problems) = (self.how, self.inside_new, self.problems());
            (self.how, self.inside_new) = (Transfer::Copy, true);
            self.copy(src, &temp);
            (self.how, self.inside_new) = (how, inside_new);
            if self.problems() > problems || self.interrupted {
                let _ = remove(&temp);
                return;
            }
        }
        let put_back = || {
            let _ = if renamed {
                os::rename_no_replace(&temp, src)
            } else {
                remove(&temp)
            };
        };
        let binned = match swap_in(&temp, dst, self.for_good, put_back) {
            Ok(binned) => binned,
            Err(Swap::NoBin) => return self.conflict(src, dst, true),
            Err(Swap::Failed(why)) => return self.fail(src, why),
        };
        if self.how == Transfer::Move && !renamed {
            if tree_size(dst) != tree_size(src) {
                return self.fail(src, t!("transfer-size-differs"));
            }
            if let Err(e) = remove(src) {
                return self.fail(src, error_text(&e));
            }
        }
        self.place(src, dst, binned);
    }

    /// Waits while paused; false, noting the interruption, once cancelled.
    fn proceed(&mut self) -> bool {
        let go = self.progress.proceed();
        self.interrupted |= !go;
        go
    }

    /// Renames `src` to `dst`, merging into an existing folder item by item,
    /// and copies what has to cross drives.
    fn move_item(&mut self, src: &Path, dst: &Path) {
        if !self.proceed() {
            return;
        }
        let Err(e) = os::rename_no_replace(src, dst) else {
            return self.place(src, dst, false);
        };
        if e.kind() == io::ErrorKind::CrossesDevices {
            self.progress.total.fetch_add(tree_size(src), Relaxed);
            self.copy(src, dst);
        } else if is_dir(src) && is_dir(dst) {
            match children(src) {
                Ok(children) => {
                    for child in children {
                        let name = child.file_name().unwrap_or_default();
                        self.move_item(&child, &dst.join(name));
                    }
                    // Anything skipped inside keeps the folder.
                    let _ = fs::remove_dir(src);
                }
                Err(e) => self.fail(src, error_text(&e)),
            }
        } else if dst.symlink_metadata().is_ok() {
            self.clash(src, dst);
        } else {
            self.fail(src, error_text(&e));
        }
    }

    /// Copies `src` to `dst`, a folder with everything in it; for a move,
    /// deletes each original once its copy is whole.
    fn copy(&mut self, src: &Path, dst: &Path) {
        if !self.proceed() {
            return;
        }
        let meta = match src.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) => return self.fail(src, error_text(&e)),
        };
        if dst.symlink_metadata().is_ok() && !(meta.is_dir() && is_dir(dst)) {
            if !self.clash(src, dst) {
                self.advance(tree_size(src));
            }
            return;
        }
        if meta.is_dir() {
            let new = match fs::create_dir(dst) {
                Ok(()) => true,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && is_dir(dst) => false,
                Err(e) => return self.fail(src, error_text(&e)),
            };
            if new {
                self.place(src, dst, false);
            }
            match children(src) {
                Ok(children) => {
                    let inside_new = self.inside_new;
                    self.inside_new |= new;
                    for child in children {
                        let name = child.file_name().unwrap_or_default();
                        self.copy(&child, &dst.join(name));
                    }
                    self.inside_new = inside_new;
                }
                Err(e) => return self.fail(src, error_text(&e)),
            }
            // Once its contents are in, as adding them changes a folder's dates.
            if new && let Some(what) = os::keep_folder(src, dst) {
                self.report.details_lost.push((src.to_path_buf(), what));
            }
            if self.how == Transfer::Move {
                // Anything skipped or not reached inside keeps the folder.
                let _ = fs::remove_dir(src);
            }
            return;
        }
        if let Ok(mut current) = self.progress.current.lock() {
            *current = name(src);
        }
        match os::copy_file(src, dst, self.progress, self.done) {
            Ok(lost) => {
                if let Some(what) = lost {
                    self.report.details_lost.push((src.to_path_buf(), what));
                }
                if self.how == Transfer::Copy {
                    self.place(src, dst, false);
                } else if !dst.symlink_metadata().is_ok_and(|m| m.len() == meta.len()) {
                    self.fail(src, t!("transfer-size-differs"));
                } else if let Err(e) = remove(src) {
                    self.fail(src, error_text(&e));
                } else {
                    self.place(src, dst, false);
                }
            }
            // Something took the name since the check above.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                if self.clash(src, dst) {
                    return;
                }
            }
            Err(_) if self.progress.cancelled.load(Relaxed) => self.interrupted = true,
            Err(e) => self.fail(src, error_text(&e)),
        }
        self.advance(meta.len());
    }

    fn fail(&mut self, path: &Path, reason: String) {
        self.report.failed.push((path.to_path_buf(), reason));
    }
}

/// Names of the physical disks `path` is on, for telling whether two
/// transfers would compete for one disk. A network share counts as a disk of
/// its own, and so does a volume whose disks can't be found.
pub fn disks(path: &Path) -> Vec<String> {
    os::disks(path)
}

/// `path` if nothing is there, or else the first free `name (n).ext` next to
/// it from n = 2; for a folder, `name (n)`.
pub fn free_name(path: &Path, is_dir: bool) -> PathBuf {
    free_name_except(path, is_dir, |_| false)
}

/// [`free_name`], also passing over each name `taken` holds for.
pub(crate) fn free_name_except(
    path: &Path,
    is_dir: bool,
    taken: impl Fn(&Path) -> bool,
) -> PathBuf {
    let numbered = |n: u32| match (path.file_stem(), path.extension()) {
        (Some(stem), Some(ext)) if !is_dir => {
            format!("{} ({n}).{}", stem.to_string_lossy(), ext.to_string_lossy())
        }
        _ => format!("{} ({n})", name(path)),
    };
    std::iter::once(path.to_path_buf())
        .chain((2..).map(|n| path.with_file_name(numbered(n))))
        .find(|p| !taken(p) && p.symlink_metadata().is_err())
        .expect("the numbers never run out")
}

/// Removes the folders above `path` that are empty, up to but not including
/// `within`; for the folders a move of `path` out of them left behind.
pub fn remove_empty_parents(path: &Path, within: &Path) {
    for dir in path.ancestors().skip(1) {
        if dir == within || !dir.starts_with(within) || fs::remove_dir(dir).is_err() {
            break;
        }
    }
}

fn is_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn children(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect()
}

/// Bytes in `path`, counting everything inside a folder; links count as themselves.
pub(crate) fn tree_size(path: &Path) -> u64 {
    match path.symlink_metadata() {
        Ok(meta) if meta.is_dir() => children(path)
            .map(|c| c.iter().map(|c| tree_size(c)).sum())
            .unwrap_or(0),
        Ok(meta) => meta.len(),
        Err(_) => 0,
    }
}

#[cfg(windows)]
mod os {
    use std::{
        ffi::c_void, io, os::windows::ffi::OsStrExt, path::Path, ptr, sync::atomic::Ordering,
    };

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            COPY_FILE_COPY_SYMLINK, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, CreateFileW,
            FILE_SHARE_READ, FILE_SHARE_WRITE, GetVolumeNameForVolumeMountPointW,
            GetVolumePathNameW, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, MoveFileExW, OPEN_EXISTING,
            PROGRESS_CANCEL, PROGRESS_CONTINUE,
        },
        System::{
            IO::DeviceIoControl,
            Ioctl::{DISK_EXTENT, VOLUME_DISK_EXTENTS},
        },
    };

    use super::Progress;

    // shortcut: paths over 260 characters fail; add the \\?\ prefix when someone hits one.
    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    fn result(ok: i32) -> io::Result<()> {
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    /// Renames within one drive; fails rather than replace `dst`, and with
    /// `CrossesDevices` rather than copy to another drive.
    pub fn rename_no_replace(src: &Path, dst: &Path) -> io::Result<()> {
        result(unsafe { MoveFileExW(wide(src).as_ptr(), wide(dst).as_ptr(), 0) })
    }

    struct Tracker<'a> {
        progress: &'a Progress,
        base: u64,
    }

    unsafe extern "system" fn on_progress(
        _: i64,
        transferred: i64,
        _: i64,
        _: i64,
        _: u32,
        _: u32,
        _: HANDLE,
        _: HANDLE,
        data: *const c_void,
    ) -> u32 {
        // SAFETY: `data` is the `Tracker` that `copy_file` passes in and outlives the copy.
        let tracker = unsafe { &*data.cast::<Tracker>() };
        let done = tracker.base + transferred as u64;
        tracker.progress.done.store(done, Ordering::Relaxed);
        // Waiting here pauses the copy mid-file; cancelling makes Windows delete the partial copy.
        if tracker.progress.proceed() {
            PROGRESS_CONTINUE
        } else {
            PROGRESS_CANCEL
        }
    }

    /// Copies one file, or a link as a link, keeping its attributes and
    /// timestamps; fails with `AlreadyExists` rather than replace `dst`.
    /// Progress counts on from `base` bytes, and a pause holds it mid-file.
    /// Never reports lost details: Windows keeps them or fails the copy.
    pub fn copy_file(
        src: &Path,
        dst: &Path,
        progress: &Progress,
        base: u64,
    ) -> io::Result<Option<String>> {
        let tracker = Tracker { progress, base };
        result(unsafe {
            CopyFileExW(
                wide(src).as_ptr(),
                wide(dst).as_ptr(),
                Some(on_progress),
                (&raw const tracker).cast(),
                ptr::null_mut(),
                COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_COPY_SYMLINK,
            )
        })
        .map(|()| None)
    }

    /// Keeps nothing of a copied folder's own details, as Explorer doesn't.
    pub fn keep_folder(_: &Path, _: &Path) -> Option<String> {
        None
    }

    pub fn disks(path: &Path) -> Vec<String> {
        let Some(root) = volume_root(path) else {
            return vec![path.display().to_string()];
        };
        match disk_numbers(&root) {
            Some(numbers) if !numbers.is_empty() => {
                numbers.iter().map(|n| format!("disk {n}")).collect()
            }
            _ => vec![root],
        }
    }

    fn from_wide(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    /// The root of the volume `path` is on, such as `C:\` or `\\server\share\`.
    fn volume_root(path: &Path) -> Option<String> {
        let existing = path.ancestors().find(|a| a.exists())?;
        let mut root = [0u16; 1024];
        let ok = unsafe {
            GetVolumePathNameW(
                wide(existing).as_ptr(),
                root.as_mut_ptr(),
                root.len() as u32,
            )
        };
        (ok != 0).then(|| from_wide(&root))
    }

    /// The numbers of the disks that the volume mounted at `root` spans.
    fn disk_numbers(root: &str) -> Option<Vec<u32>> {
        let root: Vec<u16> = root.encode_utf16().chain([0]).collect();
        let mut name = [0u16; 64];
        let ok = unsafe {
            GetVolumeNameForVolumeMountPointW(root.as_ptr(), name.as_mut_ptr(), name.len() as u32)
        };
        if ok == 0 {
            return None;
        }
        // The volume opens as a device without its trailing backslash.
        let device = from_wide(&name);
        let device: Vec<u16> = device
            .trim_end_matches('\\')
            .encode_utf16()
            .chain([0])
            .collect();
        let handle = unsafe {
            CreateFileW(
                device.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                ptr::null(),
                OPEN_EXISTING,
                0,
                ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return None;
        }
        // Room for the header and 21 extents; the struct itself holds only the first inline.
        let mut buf = [0u64; 64];
        let mut returned = 0;
        let ok = unsafe {
            DeviceIoControl(
                handle,
                IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
                ptr::null(),
                0,
                buf.as_mut_ptr().cast(),
                size_of_val(&buf) as u32,
                &mut returned,
                ptr::null_mut(),
            )
        };
        unsafe { CloseHandle(handle) };
        if ok == 0 {
            return None;
        }
        let extents = buf.as_ptr().cast::<VOLUME_DISK_EXTENTS>();
        // SAFETY: the call succeeded, so `buf` holds a VOLUME_DISK_EXTENTS followed by
        // the rest of its NumberOfDiskExtents entries, as many as fit.
        let count = unsafe { (*extents).NumberOfDiskExtents } as usize;
        let first = unsafe { (&raw const (*extents).Extents).cast::<DISK_EXTENT>() };
        let fits = (size_of_val(&buf) - 8) / size_of::<DISK_EXTENT>();
        Some(
            (0..count.min(fits))
                .map(|i| unsafe { (*first.add(i)).DiskNumber })
                .collect(),
        )
    }
}

/// Linux and macOS. A copy keeps what other file managers there keep: the
/// dates, the permissions (not the set-user/group-ID bits, as the copy
/// belongs to whoever makes it) and the extended attributes, all of them on
/// macOS and the user's own (`user.*`) on Linux; on macOS also the access list
/// and the creation date. Never the owner, which only root may set.
#[cfg(unix)]
mod os {
    use std::{
        fs::{self, File, FileTimes, Permissions},
        io::{self, Read, Write},
        os::unix::fs::{MetadataExt, PermissionsExt},
        path::Path,
        sync::atomic::Ordering::Relaxed,
    };

    use rustix::{
        fs::{CWD, RenameFlags},
        io::Errno,
    };

    use super::Progress;
    use crate::ops::same_item;

    /// How much a copy moves between looks at pause, cancel and progress.
    const CHUNK: usize = 4 << 20;

    /// Renames within one drive; fails rather than replace `dst`, and with
    /// `CrossesDevices` rather than copy to another drive.
    pub fn rename_no_replace(src: &Path, dst: &Path) -> io::Result<()> {
        match rustix::fs::renameat_with(CWD, src, CWD, dst, RenameFlags::NOREPLACE) {
            Ok(()) => Ok(()),
            // `dst` is `src` with its name in another case, on a drive that ignores case.
            Err(Errno::EXIST) if same_item(src, dst) => fs::rename(src, dst),
            // shortcut: a drive without no-replace renames (some network shares) gets a check and
            // then a rename, which replaces an item created in between; fine without concurrent writers.
            Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {
                if dst.symlink_metadata().is_ok() {
                    return Err(io::ErrorKind::AlreadyExists.into());
                }
                fs::rename(src, dst)
            }
            Err(e) => Err(e.into()),
        }
    }

    /// Copies one file, or a link as a link; fails with `AlreadyExists`
    /// rather than replace `dst`. A drive that can clones the file at once;
    /// otherwise it goes a chunk at a time, progress counting on from `base`
    /// bytes, a pause holding it mid-file and a cancel removing the part
    /// copied. `Some` says what of the original's details the copy didn't keep.
    pub fn copy_file(
        src: &Path,
        dst: &Path,
        progress: &Progress,
        base: u64,
    ) -> io::Result<Option<String>> {
        let meta = src.symlink_metadata()?;
        if meta.is_symlink() {
            std::os::unix::fs::symlink(fs::read_link(src)?, dst)?;
            return Ok(None);
        }
        let from = File::open(src)?;
        let (to, cloned) = create(&from, dst)?;
        if !cloned && let Err(e) = copy_data(&from, &to, progress, base) {
            drop(to);
            let _ = fs::remove_file(dst);
            return Err(e);
        }
        Ok(keep(&from, &to, &meta))
    }

    /// Gives the copied folder `dst` what a copy keeps of the original `src`;
    /// `Some` says what it didn't keep.
    pub fn keep_folder(src: &Path, dst: &Path) -> Option<String> {
        let (Ok(from), Ok(to), Ok(meta)) = (File::open(src), File::open(dst), src.metadata())
        else {
            return None;
        };
        keep(&from, &to, &meta)
    }

    /// Creates `dst` as a clone of `from` where the drive can, or else empty;
    /// true for a clone. Fails with `AlreadyExists` if `dst` exists.
    #[cfg(target_os = "linux")]
    fn create(from: &File, dst: &Path) -> io::Result<(File, bool)> {
        let to = File::create_new(dst)?;
        let cloned = rustix::fs::ioctl_ficlone(&to, from).is_ok();
        Ok((to, cloned))
    }

    #[cfg(target_os = "macos")]
    fn create(from: &File, dst: &Path) -> io::Result<(File, bool)> {
        match rustix::fs::fclonefileat(from, CWD, dst, rustix::fs::CloneFlags::empty()) {
            Ok(()) => Ok((File::options().write(true).open(dst)?, true)),
            Err(Errno::EXIST) => Err(io::ErrorKind::AlreadyExists.into()),
            Err(_) => Ok((File::create_new(dst)?, false)),
        }
    }

    /// Copies `from` into the empty `to` a chunk at a time, storing the bytes
    /// done, counted on from `base`, in `progress`; waits between chunks while
    /// paused and fails with `Interrupted` once cancelled.
    fn copy_data(from: &File, to: &File, progress: &Progress, base: u64) -> io::Result<()> {
        let mut buf = Vec::new();
        let mut done = 0;
        loop {
            let n = chunk(from, to, &mut buf)?;
            if n == 0 {
                return Ok(());
            }
            done += n as u64;
            progress.done.store(base + done, Relaxed);
            if !progress.proceed() {
                return Err(io::ErrorKind::Interrupted.into());
            }
        }
    }

    /// Copies the next chunk of `from` to `to` inside the kernel, which a
    /// network share can do on the server; 0 at the end.
    #[cfg(target_os = "linux")]
    fn chunk(from: &File, to: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
        match rustix::fs::copy_file_range(from, None, to, None, CHUNK) {
            Ok(n) => Ok(n),
            // Not between these drives, as with older kernels and some file systems.
            Err(Errno::XDEV | Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
                read_write(from, to, buf)
            }
            Err(e) => Err(e.into()),
        }
    }

    #[cfg(target_os = "macos")]
    fn chunk(from: &File, to: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
        read_write(from, to, buf)
    }

    /// Reads the next chunk of `from` into `buf` and writes it to `to`; 0 at the end.
    fn read_write(mut from: &File, mut to: &File, buf: &mut Vec<u8>) -> io::Result<usize> {
        buf.resize(CHUNK, 0);
        let n = loop {
            match from.read(buf) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        to.write_all(&buf[..n])?;
        Ok(n)
    }

    /// Gives the copy `to` what a copy keeps of the original `from` (see the
    /// module); `Some` names the first thing that didn't stick, and why.
    fn keep(from: &File, to: &File, meta: &fs::Metadata) -> Option<String> {
        let mut times = FileTimes::new();
        if let Ok(t) = meta.accessed() {
            times = times.set_accessed(t);
        }
        if let Ok(t) = meta.modified() {
            times = times.set_modified(t);
        }
        #[cfg(target_os = "macos")]
        if let Ok(t) = meta.created() {
            times = std::os::macos::fs::FileTimesExt::set_created(times, t);
        }
        let mode = Permissions::from_mode(meta.mode() & 0o1777);
        [
            ("transfer-lost-xattrs", xattrs(from, to)),
            #[cfg(target_os = "macos")]
            ("transfer-lost-acl", fcopyfile(from, to, libc::COPYFILE_ACL)),
            ("transfer-lost-permissions", to.set_permissions(mode)),
            // Last, so that nothing set after it changes the dates again.
            ("transfer-lost-dates", to.set_times(times)),
        ]
        .into_iter()
        .find_map(|(what, kept)| match kept {
            Err(e) if !unstorable(&e) => Some(format!(
                "{} ({})",
                crate::t!(what),
                crate::i18n::error_text(&e)
            )),
            _ => None,
        })
    }

    /// Whether `e` means the drive can't store that at all. On a copy this
    /// process just made, and so owns, `EPERM` comes from the drive, as FAT
    /// answers a change of permissions.
    fn unstorable(e: &io::Error) -> bool {
        Errno::from_io_error(e)
            .is_some_and(|e| [Errno::NOTSUP, Errno::OPNOTSUPP, Errno::PERM].contains(&e))
    }

    /// Copies the user's own (`user.*`) extended attributes, as Linux file managers do.
    #[cfg(target_os = "linux")]
    fn xattrs(from: &File, to: &File) -> io::Result<()> {
        use rustix::fs::{
            XattrFlags, fgetxattr, fgetxattr_query, flistxattr, flistxattr_query, fsetxattr,
        };
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let mut names = vec![0; flistxattr_query(from)?];
        let len = if names.is_empty() {
            0
        } else {
            flistxattr(from, &mut names[..])?
        };
        for name in names[..len].split(|&b| b == 0) {
            if !name.starts_with(b"user.") {
                continue;
            }
            let name = OsStr::from_bytes(name);
            let mut value = vec![0; fgetxattr_query(from, name)?];
            let len = if value.is_empty() {
                0
            } else {
                fgetxattr(from, name, &mut value[..])?
            };
            fsetxattr(to, name, &value[..len], XattrFlags::empty())?;
        }
        Ok(())
    }

    /// Copies all the extended attributes, Finder's tags, comments and
    /// resource forks among them.
    #[cfg(target_os = "macos")]
    fn xattrs(from: &File, to: &File) -> io::Result<()> {
        fcopyfile(from, to, libc::COPYFILE_XATTR)
    }

    /// Copies what `what` names of `from`'s metadata to `to`.
    #[cfg(target_os = "macos")]
    fn fcopyfile(from: &File, to: &File, what: libc::copyfile_flags_t) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        // SAFETY: both descriptors stay open for the call, and a null state is allowed.
        let done = unsafe {
            libc::fcopyfile(from.as_raw_fd(), to.as_raw_fd(), std::ptr::null_mut(), what)
        };
        if done == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// The physical disks under the drive `path` is on, named as /sys/block
    /// does: a partition counts as its disk, an LVM or RAID volume as the
    /// disks under it. A drive with no disk (a network share, tmpfs) is a disk
    /// of its own.
    #[cfg(target_os = "linux")]
    pub fn disks(path: &Path) -> Vec<String> {
        use rustix::fs::{major, minor};
        let Some(dev) = path
            .ancestors()
            .find_map(|a| a.metadata().ok())
            .map(|m| m.dev())
        else {
            return Vec::new();
        };
        // btrfs gives its files a device of no disk; its mount names the real one.
        let block = if major(dev) != 0 {
            Some(dev)
        } else {
            mounted_from(dev)
        };
        let disks = block.map_or_else(Vec::new, |b| {
            let mut disks = under(&format!("/sys/dev/block/{}:{}", major(b), minor(b)));
            disks.sort();
            disks.dedup();
            disks
        });
        if disks.is_empty() {
            vec![format!("dev {}:{}", major(dev), minor(dev))]
        } else {
            disks
        }
    }

    /// The block device a mount of the device numbered `dev` comes from, as
    /// /proc/self/mountinfo lists it.
    #[cfg(target_os = "linux")]
    fn mounted_from(dev: u64) -> Option<u64> {
        use rustix::fs::{major, minor};
        let numbers = format!("{}:{}", major(dev), minor(dev));
        let info = fs::read_to_string("/proc/self/mountinfo").ok()?;
        let line = info
            .lines()
            .find(|line| line.split(' ').nth(2) == Some(numbers.as_str()))?;
        // After the optional fields: "-", the file system type, then the source.
        let source = line.split(" - ").nth(1)?.split(' ').nth(1)?;
        if !source.starts_with("/dev/") {
            return None;
        }
        Some(fs::metadata(source).ok()?.rdev())
    }

    /// The disks under the block device at `sys`, a /sys/block or
    /// /sys/dev/block entry: itself, the disk of a partition, or the disks
    /// under a device-mapper or RAID device.
    #[cfg(target_os = "linux")]
    fn under(sys: &str) -> Vec<String> {
        let Ok(dir) = fs::canonicalize(sys) else {
            return Vec::new();
        };
        let slaves: Vec<String> = fs::read_dir(dir.join("slaves"))
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path().to_str()?.to_owned()))
            .collect();
        if !slaves.is_empty() {
            return slaves.iter().flat_map(|s| under(s)).collect();
        }
        let disk = if dir.join("partition").exists() {
            dir.parent()
        } else {
            Some(dir.as_path())
        };
        disk.and_then(Path::file_name)
            .map(|n| vec![n.to_string_lossy().into_owned()])
            .unwrap_or_default()
    }

    /// The disk the volume `path` is on, `diskN`, which all the APFS volumes
    /// of one container share; a network share or disk image is a disk of its own.
    #[cfg(target_os = "macos")]
    pub fn disks(path: &Path) -> Vec<String> {
        // shortcut: two APFS containers on one physical disk count as two disks; ask IOKit for the
        // physical store if that makes jobs on one disk run side by side.
        let Some(stat) = path.ancestors().find_map(|a| rustix::fs::statfs(a).ok()) else {
            return Vec::new();
        };
        let from: Vec<u8> = stat
            .f_mntfromname
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        let from = String::from_utf8_lossy(&from);
        let disk = match from.strip_prefix("/dev/disk") {
            Some(rest) => {
                let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
                format!("disk{number}")
            }
            None => from.into_owned(),
        };
        vec![disk]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Empty `from` and `to` folders for one test.
    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let root =
            std::env::temp_dir().join(format!("spud-transfer-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let (from, to) = (root.join("from"), root.join("to"));
        fs::create_dir_all(&from).unwrap();
        fs::create_dir_all(&to).unwrap();
        (from, to)
    }

    #[test]
    fn keep_both_takes_the_first_free_number() {
        let (from, to) = scratch("keep-both");
        fs::write(from.join("a.txt"), "new").unwrap();
        fs::create_dir(from.join("pics.v2")).unwrap();
        for taken in ["a.txt", "a (2).txt", "pics.v2"] {
            fs::write(to.join(taken), "old").unwrap();
        }
        let sources = [from.join("a.txt"), from.join("pics.v2")];
        let dests = [to.join("a.txt"), to.join("pics.v2")];
        let report = run(
            &sources,
            &dests,
            Transfer::Copy,
            Clash::KeepBoth,
            false,
            &Progress::default(),
        );
        assert_eq!(report.finished.len(), 2, "{report:?}");
        assert_eq!(fs::read_to_string(to.join("a (3).txt")).unwrap(), "new");
        assert!(
            to.join("pics.v2 (2)").is_dir(),
            "a folder is numbered after its whole name"
        );
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn an_overwrite_that_fails_keeps_the_old_file() {
        use std::os::windows::fs::OpenOptionsExt;
        let (from, to) = scratch("overwrite-fails");
        let pics = from.join("pics");
        fs::create_dir(&pics).unwrap();
        fs::write(pics.join("a.jpg"), "new").unwrap();
        fs::write(pics.join("b.jpg"), "new").unwrap();
        fs::write(to.join("pics"), "old").unwrap();
        // Held open with no sharing, b.jpg can't be read, so the copy fails part way.
        let locked = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(pics.join("b.jpg"))
            .unwrap();
        let report = run(
            &[pics],
            &[to.join("pics")],
            Transfer::Copy,
            Clash::Overwrite,
            false,
            &Progress::default(),
        );
        assert_eq!(report.failed.len(), 1, "{report:?}");
        assert_eq!(fs::read_to_string(to.join("pics")).unwrap(), "old");
        assert_eq!(fs::read_dir(&to).unwrap().count(), 1, "no temp copy left");
        drop(locked);
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_missing_source_reads_in_spuds_words() {
        let (from, to) = scratch("missing-source");
        let report = copy_into(&from, &to, &["gone.txt"]);
        let (_, reason) = report.failed.first().expect("the copy fails");
        let wanted = crate::i18n::text(crate::i18n::Language::English, "error-not-found", None);
        assert!(reason.contains(&wanted), "{reason}");
        assert!(!reason.contains("os error"), "{reason}");
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    /// A zip in `dir` holding the file `2024/beach.jpg`.
    fn photos_zip(dir: &Path) -> PathBuf {
        use std::io::Write;
        let path = dir.join("photos.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("2024/beach.jpg", options).unwrap();
        zip.write_all(b"x").unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn a_folder_inside_an_archive_onto_a_folder_merges_without_a_note() {
        let (from, to) = scratch("archive-merge");
        let zip = photos_zip(&from);
        fs::create_dir(to.join("2024")).unwrap();
        assert_eq!(check(&[zip.join("2024")], &[to.join("2024")]), Ok(None));
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_folder_inside_an_archive_cant_be_extracted_into() {
        let (from, _) = scratch("archive-into");
        let zip = photos_zip(&from);
        let wanted = Err(archive::read_only(&zip));
        assert_eq!(check_into(&zip.join("2024")), wanted);
        assert_eq!(check_into(&zip), wanted);
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_note_names_the_folders_that_will_be_created() {
        let (from, _) = scratch("will-create");
        let new = Path::new("new").join("deep");
        let note = Ok(Some(t!(
            "transfer-will-create",
            folder = new.display().to_string()
        )));
        assert_eq!(check_into(&from.join(&new)), note);
        let dest = from.join(&new).join("a.txt");
        assert_eq!(check(&[from.join("a.txt")], &[dest]), note);
        assert_eq!(check_into(&from), Ok(None));
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    /// Copies `sources` from `from` into `to` with nothing in the way.
    fn copy_into(from: &Path, to: &Path, names: &[&str]) -> Report {
        let sources: Vec<PathBuf> = names.iter().map(|n| from.join(n)).collect();
        let dests: Vec<PathBuf> = names.iter().map(|n| to.join(n)).collect();
        run(
            &sources,
            &dests,
            Transfer::Copy,
            Clash::Ask,
            false,
            &Progress::default(),
        )
    }

    /// 2001-09-09, a date no file gets by being written now.
    fn long_ago() -> std::time::SystemTime {
        std::time::UNIX_EPOCH + Duration::from_secs(1_000_000_000)
    }

    fn modified(path: &Path) -> std::time::SystemTime {
        path.metadata().unwrap().modified().unwrap()
    }

    #[test]
    fn a_copy_keeps_the_modified_date() {
        let (from, to) = scratch("keep-date");
        fs::write(from.join("a.txt"), "x").unwrap();
        let file = fs::File::options()
            .write(true)
            .open(from.join("a.txt"))
            .unwrap();
        file.set_modified(long_ago()).unwrap();
        drop(file);
        let report = copy_into(&from, &to, &["a.txt"]);
        assert!(!report.has_problems(), "{report:?}");
        assert_eq!(modified(&to.join("a.txt")), long_ago());
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_keeps_permissions_extended_attributes_and_folder_dates() {
        use std::os::unix::fs::PermissionsExt;
        let (from, to) = scratch("keep-details");
        let dir = from.join("dir");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.txt"), "x").unwrap();
        fs::set_permissions(dir.join("a.txt"), fs::Permissions::from_mode(0o640)).unwrap();
        rustix::fs::setxattr(
            dir.join("a.txt"),
            "user.spud",
            b"tag",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        fs::File::open(&dir)
            .unwrap()
            .set_modified(long_ago())
            .unwrap();
        let report = copy_into(&from, &to, &["dir"]);
        assert!(!report.has_problems(), "{report:?}");
        let copy = to.join("dir").join("a.txt");
        assert_eq!(copy.metadata().unwrap().permissions().mode() & 0o777, 0o640);
        let mut tag = [0; 3];
        rustix::fs::getxattr(&copy, "user.spud", &mut tag[..]).unwrap();
        assert_eq!(&tag, b"tag");
        assert_eq!(
            modified(&to.join("dir")),
            long_ago(),
            "set after its contents"
        );
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    // macOS clones a file copied within one volume at once, so there is no middle to pause in.
    #[cfg(not(target_os = "macos"))]
    #[test]
    fn a_pause_holds_a_copy_mid_file_and_a_cancel_removes_the_part_copied() {
        use std::sync::Arc;
        let (from, to) = scratch("pause");
        let size = 256 << 20;
        // Sparse where the drive allows; the cancel comes long before the end.
        fs::File::create(from.join("big.bin"))
            .unwrap()
            .set_len(size)
            .unwrap();
        let progress = Arc::new(Progress::default());
        let copy = {
            let (from, to, progress) = (from.clone(), to.clone(), progress.clone());
            thread::spawn(move || {
                run(
                    &[from.join("big.bin")],
                    &[to.join("big.bin")],
                    Transfer::Copy,
                    Clash::Ask,
                    false,
                    &progress,
                )
            })
        };
        let start = std::time::Instant::now();
        while progress.done.load(Relaxed) == 0 {
            assert!(start.elapsed() < Duration::from_secs(10), "no progress");
            thread::yield_now();
        }
        progress.paused.store(true, Relaxed);
        thread::sleep(Duration::from_millis(200));
        let held = progress.done.load(Relaxed);
        thread::sleep(Duration::from_millis(200));
        assert!(held < size, "it paused before the end");
        assert_eq!(
            progress.done.load(Relaxed),
            held,
            "nothing moves while paused"
        );
        assert!(
            to.join("big.bin").exists(),
            "the part copied stays while paused"
        );
        progress.cancelled.store(true, Relaxed);
        let report = copy.join().unwrap();
        assert!(report.cancelled);
        assert!(
            !to.join("big.bin").exists(),
            "a cancel removes the part copied"
        );
        fs::remove_dir_all(from.parent().unwrap()).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn disks_are_whole_disks_the_system_lists() {
        let home = std::env::home_dir().unwrap();
        for disk in disks(&home).iter().chain(&disks(&std::env::temp_dir())) {
            assert!(
                disk.starts_with("dev ") || Path::new("/sys/block").join(disk).exists(),
                "{disk}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn disks_are_whole_disks_the_system_lists() {
        let home = std::env::home_dir().unwrap();
        for disk in disks(&home) {
            assert!(disk.starts_with("disk"), "{disk}");
            assert!(Path::new("/dev").join(&disk).exists(), "{disk}");
        }
    }

    #[test]
    fn folders_on_one_drive_share_their_disks() {
        let tmp = std::env::temp_dir();
        let disks_here = disks(&tmp);
        assert!(!disks_here.is_empty());
        assert_eq!(disks(&tmp.join("not-yet").join("made")), disks_here);
    }
}
