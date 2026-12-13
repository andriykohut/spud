//! The folder a running spud extracts files from archives into, to preview
//! and open them, and its clearing when spud quits or, after a crash, at the
//! next start. Each run's folder is `spud-archives-<pid>-<nanos>` in a root
//! the caller picks, holding a `lock` file the run keeps locked: a folder whose
//! lock can be taken belongs to no running spud. Each copy is alone in a
//! folder of its own, named by a number. The `copies` list has a line per
//! finished copy, `<folder number>\t<size>\t<modified, in nanoseconds>`, its
//! size and modified time as made, so clearing tells a copy someone edited,
//! which goes to the Recycle Bin or Trash, from an untouched one, which is
//! deleted. Anything else found next to a copy goes to the bin too. The line
//! doesn't name the copy, which may have a tab or a line break in its name;
//! clearing finds it in its folder.

use crate::recycle;
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const PREFIX: &str = "spud-archives-";
const LOCK: &str = "lock";
const COPIES: &str = "copies";

/// A file's size and modified time.
pub(super) type Stamp = (u64, SystemTime);

pub(super) fn stamp(path: &Path) -> io::Result<Stamp> {
    let meta = fs::metadata(path)?;
    Ok((meta.len(), meta.modified()?))
}

/// One run's temporary folder, locked as this run's while the `Temp` lives.
pub struct Temp {
    dir: PathBuf,
    lock: File,
    /// How many folders for copies were made, which names the next one.
    folders: usize,
    /// The copies made, by the path of the item copied, as spud shows it:
    /// the stamp its archive had then, the copy, and the copy's stamp as made.
    pub(super) copies: HashMap<PathBuf, (Stamp, PathBuf, Stamp)>,
}

impl Temp {
    /// Makes a new folder for this run in `root`, which on Linux and macOS
    /// only this user can look into, and locks it.
    pub fn open(root: &Path) -> io::Result<Temp> {
        let nanos = nanos(SystemTime::now());
        let dir = root.join(format!("{PREFIX}{}-{nanos}", std::process::id()));
        // Copies decrypted from an archive are as private as its password, and Linux's /tmp is
        // shared by every user.
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(&dir)?;
        #[cfg(not(unix))]
        fs::create_dir(&dir)?;
        let lock = File::create_new(dir.join(LOCK))?;
        lock.lock()?;
        Ok(Temp {
            dir,
            lock,
            folders: 0,
            copies: HashMap::new(),
        })
    }

    #[cfg(test)]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Clears the folder: each copy someone changed, and anything else found
    /// next to a copy (an app's backup, a Save As), goes to the Recycle Bin
    /// or Trash, and the others are deleted. A copy the bin refuses, or that
    /// can't be deleted (an app has it open), stays, and so does the folder,
    /// for a later run to clear.
    pub fn clear(self) {
        clear(&self.dir, self.lock);
    }

    /// A new, empty folder inside, for one copy.
    pub(super) fn folder(&mut self) -> io::Result<PathBuf> {
        self.folders += 1;
        let folder = self.dir.join(self.folders.to_string());
        fs::create_dir(&folder)?;
        Ok(folder)
    }

    /// Adds `name` in `folder`, a finished copy, to the `copies` list, and
    /// returns its stamp as listed.
    pub(super) fn note(&mut self, folder: &Path, name: &str) -> io::Result<Stamp> {
        let (size, modified) = stamp(&folder.join(name))?;
        let folder = folder.strip_prefix(&self.dir).unwrap_or(folder).display();
        let line = format!("{folder}\t{size}\t{}\n", nanos(modified));
        let mut list = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(COPIES))?;
        list.write_all(line.as_bytes())?;
        Ok((size, modified))
    }
}

/// Clears each folder of a run in `root` that no running spud holds, as
/// [`Temp::clear`] clears its own.
pub fn clear_stale(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        let dir = entry.path();
        // A folder without a lock is still being made.
        if let Ok(lock) = File::open(dir.join(LOCK))
            && lock.try_lock().is_ok()
        {
            clear(&dir, lock);
        }
    }
}

fn clear(dir: &Path, lock: File) {
    let list = fs::read_to_string(dir.join(COPIES)).unwrap_or_default();
    for line in list.lines() {
        let mut fields = line.split('\t');
        let (Some(folder), Some(listed_size), Some(listed_modified), None) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        // Only a number, so a broken line never leads outside the run's folder.
        if folder.parse::<usize>().is_err() {
            continue;
        }
        let folder = dir.join(folder);
        // The copy, and anything an app saved next to it, which is binned unless it has the
        // copy's listed size and modified time: a copy of the copy that keeps its timestamp
        // (Explorer's "- Copy", `cp -p`) is deleted, which loses nothing, its bytes being the same.
        for item in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let item = item.path();
            match stamp(&item) {
                Err(_) => {}
                Ok((size, modified))
                    if listed_size.parse() == Ok(size)
                        && listed_modified.parse() == Ok(nanos(modified)) =>
                {
                    let _ = fs::remove_file(&item);
                }
                Ok(_) => {
                    recycle::to_bin(&[item]);
                }
            }
        }
        // Fails while the folder still holds something.
        let _ = fs::remove_dir(&folder);
    }
    let left = fs::read_dir(dir).map_or(true, |mut entries| {
        entries.any(|e| e.is_ok_and(|e| e.file_name() != COPIES && e.file_name() != LOCK))
    });
    if left {
        return;
    }
    let _ = fs::remove_file(dir.join(COPIES));
    // Closed first: Windows won't remove a folder holding a file still open.
    drop(lock);
    let _ = fs::remove_file(dir.join(LOCK));
    let _ = fs::remove_dir(dir);
}

fn nanos(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos())
}
