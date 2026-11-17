//! Copying and moving files and folders. A transfer never replaces anything:
//! an item whose destination already exists is skipped and reported, and a
//! folder that already exists is merged into, item by item.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
};

use crate::ops::{invalid_name, remove};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

/// How far a running transfer has got. The transfer updates it as it goes,
/// so another thread can read it at any time.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes copied so far.
    pub done: AtomicU64,
    /// Bytes to copy in all; a move within one drive copies nothing.
    pub total: AtomicU64,
    /// Name of the file being copied.
    pub current: Mutex<String>,
}

/// What a transfer left undone.
#[derive(Debug, Default)]
pub struct Report {
    /// Items left where they were because their destination already existed.
    pub skipped: Vec<PathBuf>,
    /// Items that failed, with the reason the OS gave.
    pub failed: Vec<(PathBuf, String)>,
}

impl Report {
    pub fn is_empty(&self) -> bool {
        self.skipped.is_empty() && self.failed.is_empty()
    }

    /// Whether `source` and everything in it was transferred.
    pub fn completed(&self, source: &Path) -> bool {
        let mut left = self
            .skipped
            .iter()
            .chain(self.failed.iter().map(|(p, _)| p));
        !left.any(|p| p.starts_with(source))
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if !self.skipped.is_empty() {
            let mut names: Vec<_> = self.skipped.iter().take(3).map(|p| name(p)).collect();
            if self.skipped.len() > 3 {
                names.push("...".into());
            }
            parts.push(format!(
                "Skipped {} already there: {}",
                self.skipped.len(),
                names.join(", ")
            ));
        }
        if let Some((path, reason)) = self.failed.first() {
            parts.push(format!(
                "{} failed, {}: {reason}",
                self.failed.len(),
                name(path)
            ));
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
/// [`destinations`]: `Err` with why it can't run, or a note worth showing
/// before it does, such as a folder it will create.
pub fn check(sources: &[PathBuf], dests: &[PathBuf]) -> Result<Option<String>, String> {
    let (Some(first_src), Some(first_dst)) = (sources.first(), dests.first()) else {
        return Ok(None);
    };
    let folder = first_dst.parent().unwrap_or(first_dst);
    let (from, into) = (
        resolve(first_src.parent().unwrap_or(first_src)),
        resolve(folder),
    );
    for (src, dst) in sources.iter().zip(dests) {
        let (Some(src_name), Some(dst_name)) = (src.file_name(), dst.file_name()) else {
            return Err("Type a name".into());
        };
        if let Some(problem) = invalid_name(&dst_name.to_string_lossy()) {
            return Err(problem);
        }
        let (src, dst) = (from.join(src_name), into.join(dst_name));
        if dst == src {
            return Err(match sources.len() {
                1 => "It's already there; type a new name".into(),
                _ => "They're already in that folder".into(),
            });
        }
        if dst.starts_with(&src) {
            return Err("Can't put a folder inside itself".into());
        }
    }
    if folder.symlink_metadata().is_err() {
        return Ok(Some(format!("Will create {}", folder.display())));
    }
    if let ([src], [dst]) = (sources, dests)
        && dst.symlink_metadata().is_ok()
        && !(is_dir(src) && is_dir(dst))
    {
        return Ok(Some(format!(
            "\"{}\" exists and will be skipped",
            name(dst)
        )));
    }
    Ok(None)
}

/// `dir` spelled the way the OS stores it, as far as it exists, so that two
/// spellings of one folder compare equal.
fn resolve(dir: &Path) -> PathBuf {
    dir.ancestors()
        .find_map(|a| Some(a.canonicalize().ok()?.join(dir.strip_prefix(a).ok()?)))
        .unwrap_or_else(|| dir.to_path_buf())
}

/// Copies or moves each of `sources` to the matching path in `dests`, creating
/// missing folders on the way, and reports what it couldn't do. Does nothing
/// when [`check`] finds a problem.
///
/// A move within one drive renames; across drives each file is copied, its
/// size checked against the original, and only then is the original deleted.
pub fn run(sources: &[PathBuf], dests: &[PathBuf], how: Transfer, progress: &Progress) -> Report {
    let mut report = Report::default();
    if let Err(problem) = check(sources, dests) {
        report.failed = sources
            .iter()
            .map(|s| (s.clone(), problem.clone()))
            .collect();
        return report;
    }
    let mut copies = Vec::new();
    for (src, dst) in sources.iter().zip(dests) {
        if let Some(parent) = dst.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            report.failed.push((src.clone(), e.to_string()));
            continue;
        }
        match how {
            Transfer::Copy => copies.push((src.clone(), dst.clone())),
            Transfer::Move => move_item(src, dst, &mut report, &mut copies),
        }
    }
    let total = copies.iter().map(|(src, _)| tree_size(src)).sum();
    progress.total.store(total, Relaxed);
    let mut copier = Copier {
        how,
        progress,
        done: 0,
        report: &mut report,
    };
    for (src, dst) in &copies {
        copier.copy(src, dst);
    }
    report
}

/// Renames `src` to `dst`, merging into an existing folder item by item.
/// What has to cross drives is queued in `copies` instead.
fn move_item(src: &Path, dst: &Path, report: &mut Report, copies: &mut Vec<(PathBuf, PathBuf)>) {
    let Err(e) = os::rename_no_replace(src, dst) else {
        return;
    };
    if e.kind() == io::ErrorKind::CrossesDevices {
        copies.push((src.to_path_buf(), dst.to_path_buf()));
    } else if is_dir(src) && is_dir(dst) {
        match children(src) {
            Ok(children) => {
                for child in children {
                    let name = child.file_name().unwrap_or_default();
                    move_item(&child, &dst.join(name), report, copies);
                }
                // Anything skipped inside keeps the folder.
                let _ = fs::remove_dir(src);
            }
            Err(e) => report.failed.push((src.to_path_buf(), e.to_string())),
        }
    } else if dst.symlink_metadata().is_ok() {
        report.skipped.push(src.to_path_buf());
    } else {
        report.failed.push((src.to_path_buf(), e.to_string()));
    }
}

struct Copier<'a> {
    how: Transfer,
    progress: &'a Progress,
    /// Bytes of the files finished so far.
    done: u64,
    report: &'a mut Report,
}

impl Copier<'_> {
    /// Copies `src` to `dst`, a folder with everything in it; for a move,
    /// deletes each original once its copy is whole.
    fn copy(&mut self, src: &Path, dst: &Path) {
        let meta = match src.symlink_metadata() {
            Ok(meta) => meta,
            Err(e) => return self.fail(src, e.to_string()),
        };
        if meta.is_dir() {
            let made = fs::create_dir(dst).or_else(|e| match e.kind() {
                io::ErrorKind::AlreadyExists if is_dir(dst) => Ok(()),
                _ => Err(e),
            });
            let children = made.and_then(|()| children(src));
            match children {
                Ok(children) => {
                    for child in children {
                        let name = child.file_name().unwrap_or_default();
                        self.copy(&child, &dst.join(name));
                    }
                }
                Err(e) => return self.fail(src, e.to_string()),
            }
            if self.how == Transfer::Move {
                // Anything skipped inside keeps the folder.
                let _ = fs::remove_dir(src);
            }
            return;
        }
        if let Ok(mut current) = self.progress.current.lock() {
            *current = name(src);
        }
        match os::copy_file(src, dst, self.progress, self.done) {
            Ok(()) if self.how == Transfer::Move => {
                let whole = dst.symlink_metadata().is_ok_and(|m| m.len() == meta.len());
                if !whole {
                    self.fail(src, "the copy came out a different size".into());
                } else if let Err(e) = remove(src) {
                    self.fail(src, e.to_string());
                }
            }
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                self.report.skipped.push(src.to_path_buf());
            }
            Err(e) => self.fail(src, e.to_string()),
        }
        self.done += meta.len();
        self.progress.done.store(self.done, Relaxed);
    }

    fn fail(&mut self, path: &Path, reason: String) {
        self.report.failed.push((path.to_path_buf(), reason));
    }
}

fn is_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn children(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fs::read_dir(dir)?.map(|e| e.map(|e| e.path())).collect()
}

/// Bytes in `path`, counting everything inside a folder; links count as themselves.
fn tree_size(path: &Path) -> u64 {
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
        Foundation::HANDLE,
        Storage::FileSystem::{
            COPY_FILE_COPY_SYMLINK, COPY_FILE_FAIL_IF_EXISTS, CopyFileExW, MoveFileExW,
            PROGRESS_CONTINUE,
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
        PROGRESS_CONTINUE
    }

    /// Copies one file, or a link as a link, keeping its attributes and
    /// timestamps; fails with `AlreadyExists` rather than replace `dst`.
    /// Progress counts on from `base` bytes.
    pub fn copy_file(src: &Path, dst: &Path, progress: &Progress, base: u64) -> io::Result<()> {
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
    }
}

#[cfg(unix)]
mod os {
    use std::{fs, io, path::Path};

    use super::Progress;

    // shortcut: the existence checks and the operations aren't atomic, so an item created in
    // between gets replaced; use renameat2(RENAME_NOREPLACE) and O_EXCL copies if that bites.

    /// Renames within one drive; fails rather than replace `dst`, and with
    /// `CrossesDevices` rather than copy to another drive.
    pub fn rename_no_replace(src: &Path, dst: &Path) -> io::Result<()> {
        if dst.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(src, dst)
    }

    /// Copies one file, or a link as a link; fails with `AlreadyExists`
    /// rather than replace `dst`. Progress moves a whole file at a time.
    pub fn copy_file(src: &Path, dst: &Path, _: &Progress, _: u64) -> io::Result<()> {
        if dst.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if src.symlink_metadata()?.is_symlink() {
            return std::os::unix::fs::symlink(fs::read_link(src)?, dst);
        }
        fs::copy(src, dst).map(drop)
    }
}
