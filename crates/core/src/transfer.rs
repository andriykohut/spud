//! Copying and moving files and folders. A transfer never replaces anything:
//! an item whose destination already exists is skipped and reported, and a
//! folder that already exists is merged into, item by item.

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use crate::ops::{invalid_name, remove};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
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
    fn proceed(&self) -> bool {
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
    /// Items left where they were because their destination already existed.
    pub skipped: Vec<PathBuf>,
    /// Items that failed, with the reason the OS gave.
    pub failed: Vec<(PathBuf, String)>,
    /// Whether it stopped early because it was cancelled.
    pub cancelled: bool,
}

impl Report {
    /// Whether anything was skipped or failed.
    pub fn has_problems(&self) -> bool {
        !self.skipped.is_empty() || !self.failed.is_empty()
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
/// missing folders on the way, and reports how it went. Does nothing when
/// [`check`] finds a problem. Follows the pause and cancel requests in `progress`.
///
/// A move within one drive renames; across drives each file is copied, its
/// size checked against the original, and only then is the original deleted.
pub fn run(sources: &[PathBuf], dests: &[PathBuf], how: Transfer, progress: &Progress) -> Report {
    let mut copier = Copier {
        how,
        progress,
        done: 0,
        interrupted: false,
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
        let problems = copier.report.skipped.len() + copier.report.failed.len();
        copier.interrupted = false;
        if let Some(parent) = dst.parent()
            && let Err(e) = fs::create_dir_all(parent)
        {
            copier.fail(src, e.to_string());
            continue;
        }
        match how {
            Transfer::Copy => copier.copy(src, dst),
            Transfer::Move => copier.move_item(src, dst),
        }
        let now = copier.report.skipped.len() + copier.report.failed.len();
        if copier.interrupted {
            break;
        }
        if now == problems {
            copier.report.finished.push(src.clone());
        }
    }
    copier.report.cancelled = progress.cancelled.load(Relaxed);
    copier.report
}

struct Copier<'a> {
    how: Transfer,
    progress: &'a Progress,
    /// Bytes of the files finished so far.
    done: u64,
    /// Whether a cancel stopped the current source part way.
    interrupted: bool,
    report: Report,
}

impl Copier<'_> {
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
            return;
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
                Err(e) => self.fail(src, e.to_string()),
            }
        } else if dst.symlink_metadata().is_ok() {
            self.report.skipped.push(src.to_path_buf());
        } else {
            self.fail(src, e.to_string());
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
                // Anything skipped or not reached inside keeps the folder.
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
            Err(_) if self.progress.cancelled.load(Relaxed) => self.interrupted = true,
            Err(e) => self.fail(src, e.to_string()),
        }
        self.done += meta.len();
        self.progress.done.store(self.done, Relaxed);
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
    /// rather than replace `dst`. Progress, pause and cancel act a whole file at a time.
    pub fn copy_file(src: &Path, dst: &Path, _: &Progress, _: u64) -> io::Result<()> {
        if dst.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if src.symlink_metadata()?.is_symlink() {
            return std::os::unix::fs::symlink(fs::read_link(src)?, dst);
        }
        fs::copy(src, dst).map(drop)
    }

    pub fn disks(path: &Path) -> Vec<String> {
        use std::os::unix::fs::MetadataExt;
        // shortcut: tells partitions apart, not physical disks; find the parent block device in
        // /sys/dev/block when two partitions of one disk thrash.
        let dev = path.ancestors().find_map(|a| a.metadata().ok());
        dev.map(|m| vec![format!("dev {}", m.dev())])
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_on_one_drive_share_their_disks() {
        let tmp = std::env::temp_dir();
        let disks_here = disks(&tmp);
        assert!(!disks_here.is_empty());
        assert_eq!(disks(&tmp.join("not-yet").join("made")), disks_here);
    }
}
