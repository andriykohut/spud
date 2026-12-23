//! Looking inside archives: zip, 7z, tar (plain or compressed) and lone
//! compressed files, read-only; and packing new zip, tar.gz, tar.zst and 7z
//! archives.
//!
//! A place inside an archive is an ordinary path that runs through the
//! archive file, such as `C:\Downloads\photos.zip\2024`, so panes, tabs and
//! history carry it like any folder; [`boundary`] tells where the archive file
//! ends and the inside begins. An archive inside an archive continues the
//! same path, `…\outer.zip\inner.tar.gz\docs`, and is looked into through
//! its copy in this run's temporary folder. An archive's table of contents is
//! read once and kept while the file's size and modified time stay the same.
//! Errors about the archive itself travel inside an `io::Error` as a
//! [`Problem`]. Passwords are kept in memory only, by archive as shown, until
//! the places inside that archive have all left it.

mod extract;
mod formats;
mod pack;
mod temp;
mod toc;

pub(crate) use extract::extract;
pub use formats::{Format, Packing, pack_ending, with_pack_format};
pub(crate) use pack::pack;

use crate::{Entry, Sort};
use std::{
    collections::HashMap,
    fmt,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError},
    time::SystemTime,
};
use temp::Temp;
use toc::{Item, Toc};

/// Why an archive can't be looked into, carried in an `io::Error` (see
/// [`problem`]). Each names the archive as spud shows it: the place path up to
/// and including the archive's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It needs a password that hasn't been given.
    NeedsPassword(PathBuf),
    /// The password given isn't its password.
    WrongPassword(PathBuf),
    /// Its format's reader refused it, for the reason given: it is broken, or
    /// uses something the reader doesn't support.
    Unreadable(PathBuf, String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::NeedsPassword(archive) => write!(f, "{} needs a password", archive.display()),
            Problem::WrongPassword(archive) => {
                write!(f, "wrong password for {}", archive.display())
            }
            Problem::Unreadable(archive, reason) => {
                write!(f, "couldn't read {}: {reason}", archive.display())
            }
        }
    }
}

impl std::error::Error for Problem {}

/// The [`Problem`] `error` carries; `None` for any other error.
pub fn problem(error: &io::Error) -> Option<&Problem> {
    error.get_ref()?.downcast_ref()
}

/// Splits `path` where it runs into an archive: the outermost archive file on
/// disk, and the rest of `path` inside it (empty when `path` is that file).
/// `None` when `path` exists on disk as anything but an archive file (a
/// folder called `backup.zip` is a folder), or runs through no archive.
///
/// Doesn't read the archive: it looks up `path` and then each folder above it
/// until one exists.
pub fn boundary(path: &Path) -> Option<(PathBuf, PathBuf)> {
    let (file, meta) = path
        .ancestors()
        .find_map(|a| Some((a, fs::metadata(a).ok()?)))?;
    if !meta.is_file() || Format::of(&file.file_name()?.to_string_lossy()).is_none() {
        return None;
    }
    Some((
        file.to_path_buf(),
        path.strip_prefix(file).ok()?.to_path_buf(),
    ))
}

/// `name` without its archive ending, in the case it has: `photos.tar.gz` gives
/// `photos`, `notes.txt.gz` gives `notes.txt`, and `X.ZIP` gives `X`; any other
/// name as it is.
pub fn stem(name: &str) -> &str {
    formats::ENDINGS
        .iter()
        .find_map(|(ending, _)| {
            let start = name.len().checked_sub(ending.len())?;
            let end = name.get(start..)?;
            end.eq_ignore_ascii_case(ending).then(|| &name[..start])
        })
        .unwrap_or(name)
}

/// The note saying that the archive at `archive` can't be changed, naming it
/// by its file name.
pub fn read_only(archive: &Path) -> String {
    let name = archive.file_name().unwrap_or_default().to_string_lossy();
    crate::t!("note-archive-read-only", name = name.into_owned())
}

/// Lists the folder `dir` inside an archive (or the archive's top, when `dir`
/// is the archive file) the way [`crate::list_dir`] lists a folder: in the
/// order `sort`, leaving out dot names unless `show_hidden`. Sizes are
/// unpacked sizes.
///
/// Fails with `NotFound` if `dir` isn't inside an archive or the archive has
/// no such folder, `NotADirectory` if it names a file, and a [`Problem`] if
/// the archive can't be read.
pub fn list(dir: &Path, sort: Sort, show_hidden: bool) -> io::Result<Vec<Entry>> {
    let at = inside(dir, true, None)?;
    let toc = toc(&at.file, &at.shown)?;
    let Some(items) = toc.folder(&at.inner) else {
        return Err(match toc.item(&at.inner) {
            Some(_) => io::ErrorKind::NotADirectory,
            None => io::ErrorKind::NotFound,
        }
        .into());
    };
    let mut entries: Vec<Entry> = items
        .map(|(name, item)| entry_of(dir.join(name), name, item))
        .filter(|e| show_hidden || !e.hidden)
        .collect();
    sort.apply(&mut entries);
    Ok(entries)
}

/// The innermost archive the place `place` is inside or at, as spud shows it:
/// for `D:\dl\outer.zip\inner.zip\docs`, `D:\dl\outer.zip\inner.zip`.
///
/// May read the archives on the way, and copy one inside another to this
/// run's temporary folder. Fails with `NotFound` if `place` runs into no
/// archive, and with the errors reading the archives on the way give.
pub fn shown_archive(place: &Path) -> io::Result<PathBuf> {
    Ok(inside(place, true, None)?.shown)
}

/// The item at `path` inside an archive.
///
/// Fails with `NotFound` if `path` isn't inside an archive, the archive has
/// no such item, or `path` is the archive file itself; and with a
/// [`Problem`] if the archive can't be read.
pub fn entry(path: &Path) -> io::Result<Entry> {
    let at = inside(path, false, None)?;
    let item = *toc(&at.file, &at.shown)?
        .item(&at.inner)
        .ok_or(io::ErrorKind::NotFound)?;
    Ok(entry_of(path.to_path_buf(), at.name(), &item))
}

/// How many items are inside the folder `dir` inside an archive (or the
/// whole archive, when `dir` is the archive file), at any depth, and their
/// total size; a size the archive doesn't record counts as 0.
///
/// Fails as [`list`] does, with `NotFound` for a file.
pub fn count(dir: &Path) -> io::Result<(u64, u64)> {
    let at = inside(dir, true, None)?;
    Ok(toc(&at.file, &at.shown)?
        .count(&at.inner)
        .ok_or(io::ErrorKind::NotFound)?)
}

/// Up to `limit` bytes from the start of the file at `path` inside an
/// archive, unpacking no more of it than that.
///
/// Fails with `NotFound` if `path` isn't inside an archive or the archive has
/// no such item, `IsADirectory` for a folder, and a [`Problem`] if the archive
/// can't be read or the file needs a password.
pub fn read_start(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let at = inside(path, false, None)?;
    let mut start = Vec::new();
    read(&at, |bytes| {
        bytes.take(limit as u64).read_to_end(&mut start)
    })?;
    Ok(start)
}

/// The file at `path` inside an archive, extracted to this run's temporary
/// folder under its own name, as `<folder>/<n>/<name>`. A copy made earlier
/// is handed back again while neither the archive nor that copy changed. The
/// copy carries the archive's "downloaded from the internet" mark (see
/// [`pass_mark`]).
///
/// Fails as [`read_start`] does, and with `InvalidInput` for a name this
/// computer can't store a file by.
pub fn local_copy(path: &Path) -> io::Result<PathBuf> {
    with_session(|temp| local_copy_in(temp, path))
}

fn local_copy_in(temp: &mut Temp, path: &Path) -> io::Result<PathBuf> {
    let at = inside(path, false, Some(temp))?;
    copy(temp, &at)
}

/// The archive as shown that needs a password not given yet, before the
/// place `path` lists or the file at `path` can be read; `None` when none
/// does.
///
/// Fails with the errors listing `path` gives, apart from that password.
pub fn locked(path: &Path) -> io::Result<Option<PathBuf>> {
    let needs = |e: io::Error| match problem(&e) {
        Some(Problem::NeedsPassword(archive)) => Ok(Some(archive.clone())),
        _ => Err(e),
    };
    let at = match inside(path, true, None) {
        Ok(at) => at,
        Err(e) => return needs(e),
    };
    let toc = match toc(&at.file, &at.shown) {
        Ok(toc) => toc,
        Err(e) => return needs(e),
    };
    let locked =
        toc.item(&at.inner).is_some_and(|item| item.encrypted) && password(&at.shown).is_none();
    Ok(locked.then_some(at.shown))
}

/// The first archive as shown that an item at or below one of `sources` needs
/// a password for that hasn't been given, as extracting them reads them; `None`
/// when none does. Reads the tables of contents of the archives on the way
/// and of the zips and 7zs that hold the sources, so it takes as long as
/// listing them; a tar or lone file, which can't be encrypted, isn't read.
///
/// Fails with the errors reading the archives gives, apart from that password.
pub fn locked_under(sources: &[PathBuf]) -> io::Result<Option<PathBuf>> {
    let needs = |e: io::Error| match problem(&e) {
        Some(Problem::NeedsPassword(archive)) => Ok(Some(archive.clone())),
        _ => Err(e),
    };
    for source in sources {
        let at = match inside(source, false, None) {
            Ok(at) => at,
            Err(e) => return needs(e),
        };
        // Reading a tar's table of contents reads its whole stream.
        if matches!(format(&at.file)?, Format::Tar(_) | Format::Lone(_)) {
            continue;
        }
        let toc = match toc(&at.file, &at.shown) {
            Ok(toc) => toc,
            Err(e) => return needs(e),
        };
        let below = toc.under(&at.inner).unwrap_or_default();
        let mut items = toc
            .item(&at.inner)
            .into_iter()
            .chain(below.iter().map(|(_, i)| i));
        if items.any(|item| item.encrypted) && password(&at.shown).is_none() {
            return Ok(Some(at.shown));
        }
    }
    Ok(None)
}

/// Whether `password` is the password of `archive`, an archive as shown, and
/// if it is, remembers it for reading that archive (see
/// [`keep_passwords_for`]). How sure the check is depends on the format: see
/// [`formats::opens`].
///
/// Fails as [`list`] does.
pub fn try_password(archive: &Path, password: &str) -> io::Result<bool> {
    let at = inside(archive, true, None)?;
    let opens = formats::opens(&at.file, &at.shown, format(&at.file)?, password)?;
    if opens {
        lock(&PASSWORDS).insert(at.shown, password.to_owned());
    }
    Ok(opens)
}

/// Forgets every remembered password whose archive one of `was` is in or at
/// and none of `places` is: those of the archives the places left between
/// `was` and `places`. A password given for an archive no place has been in
/// yet is kept, until a place goes in and out again.
pub fn keep_passwords_for(was: &[PathBuf], places: &[PathBuf]) {
    let any_in = |places: &[PathBuf], archive: &Path| places.iter().any(|p| p.starts_with(archive));
    lock(&PASSWORDS).retain(|archive, _| !any_in(was, archive) || any_in(places, archive));
}

/// Clears this run's temporary folder, if it made one (see
/// [`Temp::clear`]). A later copy makes a new one.
pub fn clear_temp() {
    let session = lock(&SESSION).take();
    if let Some(temp) = session {
        temp.clear();
    }
}

/// Clears the temporary folders runs of spud left behind when they ended
/// without clearing them, leaving those of running ones.
pub fn clear_stale_temp() {
    temp::clear_stale(&session_root());
}

/// Gives the file at `to` the "downloaded from the internet" mark the file at
/// `from` has, if it has one, so the OS warns before running what came from
/// the internet inside an archive: Windows' `Zone.Identifier` stream, macOS's
/// `com.apple.quarantine` attribute. Linux has no such mark. Where the mark
/// can't be read or written, the file goes without it.
pub(crate) fn pass_mark(from: &Path, to: &Path) {
    #[cfg(windows)]
    {
        let stream = |path: &Path| {
            let mut stream = path.as_os_str().to_owned();
            stream.push(":Zone.Identifier");
            PathBuf::from(stream)
        };
        if let Ok(mark) = fs::read(stream(from)) {
            let _ = fs::write(stream(to), mark);
        }
    }
    #[cfg(target_os = "macos")]
    {
        const QUARANTINE: &str = "com.apple.quarantine";
        let size = rustix::fs::getxattr_query(from, QUARANTINE).unwrap_or(0);
        let mut mark = vec![0; size];
        // An empty buffer would ask for the size again rather than fill it.
        if size > 0
            && let Ok(len) = rustix::fs::getxattr(from, QUARANTINE, &mut mark[..])
        {
            let _ = rustix::fs::setxattr(
                to,
                QUARANTINE,
                &mark[..len],
                rustix::fs::XattrFlags::empty(),
            );
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (from, to);
}

/// Where a path inside archives leads.
struct Inside {
    /// The archive file holding it: for an archive inside an archive, its
    /// temporary copy.
    file: PathBuf,
    /// That archive as spud shows it.
    shown: PathBuf,
    /// The rest of the path inside that archive, `/`-separated; empty for
    /// its top.
    inner: String,
    /// The whole path, as spud shows it.
    path: PathBuf,
}

impl Inside {
    /// The name of the item it leads to.
    fn name(&self) -> &str {
        self.inner.rsplit('/').next().unwrap_or_default()
    }
}

/// Follows `path` through the archives it runs into. An archive inside an
/// archive on the way is looked into through its copy in `temp`, or in this
/// run's temporary folder when `temp` is `None`; with `into_last`, so is one
/// `path` ends at, as listing it lists its top.
///
/// Fails with `NotFound` if `path` runs into no archive, and with the errors
/// reading and copying the archives on the way give.
fn inside(path: &Path, into_last: bool, mut temp: Option<&mut Temp>) -> io::Result<Inside> {
    let (archive, rest) = boundary(path).ok_or(io::ErrorKind::NotFound)?;
    let mut at = Inside {
        file: archive.clone(),
        shown: archive.clone(),
        inner: String::new(),
        path: archive,
    };
    let parts: Vec<_> = rest.iter().collect();
    for (i, part) in parts.iter().enumerate() {
        at.path.push(part);
        let part = part.to_string_lossy();
        if !at.inner.is_empty() {
            at.inner.push('/');
        }
        at.inner.push_str(&part);
        if (i + 1 < parts.len() || into_last)
            && Format::of(&part).is_some()
            && toc(&at.file, &at.shown)?
                .item(&at.inner)
                .is_some_and(|item| !item.is_dir)
        {
            let file = match temp.as_deref_mut() {
                Some(temp) => copy(temp, &at)?,
                None => with_session(|temp| copy(temp, &at))?,
            };
            at = Inside {
                file,
                shown: at.path.clone(),
                inner: String::new(),
                path: at.path,
            };
        }
    }
    Ok(at)
}

/// The file `at` leads to, from its archive's table of contents.
fn file_item(at: &Inside) -> io::Result<Item> {
    let item = *toc(&at.file, &at.shown)?
        .item(&at.inner)
        .ok_or(io::ErrorKind::NotFound)?;
    if item.is_dir {
        return Err(io::ErrorKind::IsADirectory.into());
    }
    Ok(item)
}

/// Hands `each` the bytes of the file `at` leads to, decrypted with the
/// password remembered for its archive. Once they turn out not to be
/// decrypted with the right one, that password is forgotten, so the next
/// read asks for it again; a password remembered while the read ran stays.
fn read<T>(at: &Inside, each: impl FnOnce(&mut dyn Read) -> io::Result<T>) -> io::Result<T> {
    let item = file_item(at)?;
    let password = password(&at.shown);
    let read = formats::read_item(
        &at.file,
        &at.shown,
        format(&at.file)?,
        &item,
        password.as_deref(),
        each,
    );
    // A zip's check lets a few wrong passwords through (see `formats::opens`).
    if let Err(e) = &read
        && let Some(Problem::WrongPassword(_)) = problem(e)
    {
        let mut passwords = lock(&PASSWORDS);
        if passwords.get(&at.shown) == password.as_ref() {
            passwords.remove(&at.shown);
        }
    }
    read
}

/// Extracts the file `at` leads to into `temp`, or hands back the copy made
/// earlier while neither the archive nor that copy changed since. An
/// encrypted file needs its archive's password remembered either way.
fn copy(temp: &mut Temp, at: &Inside) -> io::Result<PathBuf> {
    let item = file_item(at)?;
    if item.encrypted && password(&at.shown).is_none() {
        return Err(io::Error::other(Problem::NeedsPassword(at.shown.clone())));
    }
    let archive = temp::stamp(&at.file)?;
    if let Some((was, copy, made)) = temp.copies.get(&at.path)
        && *was == archive
        && temp::stamp(copy).ok() == Some(*made)
    {
        return Ok(copy.clone());
    }
    let name = at.name();
    // Device names such as CON on Windows, and names with a `:`, which there would write into
    // another file's stream.
    if let Some(why) = crate::ops::invalid_name(name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, why));
    }
    let folder = temp.folder()?;
    let copy = folder.join(name);
    let written = File::create_new(&copy).and_then(|mut file| {
        read(at, |bytes| io::copy(bytes, &mut file))?;
        pass_mark(&at.file, &copy);
        file.sync_all()
    });
    if let Err(e) = written {
        let _ = fs::remove_file(&copy);
        let _ = fs::remove_dir(&folder);
        return Err(e);
    }
    let made = temp.note(&folder, name)?;
    temp.copies
        .insert(at.path.clone(), (archive, copy.clone(), made));
    Ok(copy)
}

/// This run's temporary folder, made on first use; [`clear_temp`] clears it.
// shortcut: one copy at a time for the whole run, so a preview waits while another extracts a
// big file; hand out the folder outside the lock if that shows.
static SESSION: Mutex<Option<Temp>> = Mutex::new(None);

fn with_session<T>(f: impl FnOnce(&mut Temp) -> io::Result<T>) -> io::Result<T> {
    let mut session = lock(&SESSION);
    if session.is_none() {
        let root = session_root();
        fs::create_dir_all(&root)?;
        *session = Some(Temp::open(&root)?);
    }
    f(session.as_mut().expect("opened above"))
}

/// What [`set_session_root`] set.
static SESSION_ROOT: OnceLock<PathBuf> = OnceLock::new();

/// Has this run make its temporary folder in `root` rather than in the
/// user's cache folder, and [`clear_stale_temp`] clear leftovers there; only
/// the first call counts. It exists for tests, so they leave the user's cache
/// folder alone.
#[doc(hidden)]
pub fn set_session_root(root: PathBuf) {
    let _ = SESSION_ROOT.set(root);
}

/// Where runs make their temporary folders: where [`set_session_root`] says,
/// or else [`default_session_root`].
fn session_root() -> PathBuf {
    SESSION_ROOT
        .get()
        .cloned()
        .unwrap_or_else(default_session_root)
}

/// `spud` in the user's cache folder (`~/.cache/spud`,
/// `~/Library/Caches/spud`, `%LOCALAPPDATA%\spud`), or the OS temp folder
/// when the OS names no cache folder.
fn default_session_root() -> PathBuf {
    // Not the OS temp folder first: /tmp is often a RAM disk on Linux, and an edited copy binned
    // there would go to the trash on that disk and be lost at the next reboot.
    dirs::cache_dir().map_or_else(std::env::temp_dir, |cache| cache.join("spud"))
}

/// The passwords given for archives, by archive as shown. Never written
/// anywhere.
static PASSWORDS: LazyLock<Mutex<HashMap<PathBuf, String>>> = LazyLock::new(Default::default);

fn password(archive: &Path) -> Option<String> {
    lock(&PASSWORDS).get(archive).cloned()
}

/// Locks `mutex`, even one a panic left poisoned: an archive's reader may
/// panic on a hostile archive, and none of these is left half-changed by one.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The format of the archive file at `archive`, told by its name.
fn format(archive: &Path) -> io::Result<Format> {
    archive
        .file_name()
        .and_then(|name| Format::of(&name.to_string_lossy()))
        .ok_or(io::ErrorKind::InvalidInput.into())
}

/// A table of contents, with the size and modified time its archive file had
/// when it was read.
type Stamped = (u64, SystemTime, Arc<Toc>);

/// Tables of contents already read, by archive file.
// shortcut: never forgets an archive, so every one opened stays in memory
// until spud quits; drop the least recently used once that shows.
static CACHE: LazyLock<Mutex<HashMap<PathBuf, Stamped>>> = LazyLock::new(Default::default);

/// The table of contents of the archive file at `archive`, shown as `shown`,
/// read again if the file changed since it was last read, or if reading its
/// names took a password that is no longer remembered.
fn toc(archive: &Path, shown: &Path) -> io::Result<Arc<Toc>> {
    let meta = fs::metadata(archive)?;
    let (size, modified) = (meta.len(), meta.modified()?);
    let password = password(shown);
    if let Some((was_size, was_modified, toc)) = lock(&CACHE).get(archive)
        && (*was_size, *was_modified) == (size, modified)
        && (!toc.needs_password || password.is_some())
    {
        return Ok(toc.clone());
    }
    let format = format(archive)?;
    // Read without holding the lock, so a long tar.gz doesn't hold up other archives.
    let toc = Arc::new(formats::read(archive, shown, format, password.as_deref())?);
    lock(&CACHE).insert(archive.to_path_buf(), (size, modified, toc.clone()));
    Ok(toc)
}

fn entry_of(path: PathBuf, name: &str, item: &Item) -> Entry {
    Entry {
        name: name.to_owned(),
        lower: name.to_lowercase(),
        path,
        is_dir: item.is_dir,
        // The OS's hidden flags don't travel in archives.
        hidden: name.starts_with('.'),
        size: item.size,
        size_known: item.size_known,
        modified: item.modified,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_dir;
    use std::{collections::HashSet, fs, io::Write as _, time::UNIX_EPOCH};

    pub(super) fn scratch(name: &str) -> PathBuf {
        // Copies made in this run's temporary folder go to a scratch folder rather than the
        // user's cache folder, as in the app's tests.
        set_session_root(std::env::temp_dir().join("spud-tests"));
        let dir = std::env::temp_dir().join(format!("spud-archive-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.name.as_str()).collect()
    }

    /// Writes `dir/name`, an archive in the format `name`'s extension names, holding `items`; a
    /// name ending in `/` is a folder, `l -> t` a symbolic link `l` to `t`, and in a tar `h => t`
    /// a hard link `h` to `t` and `f|` a FIFO `f`. A name ending in ` 0o755` gives its item that
    /// mode. Every entry is dated [`dated`]. A tar holds names its crate refuses, such as
    /// `../up.txt`, as they are; a 7z holds everything in one solid block. A lone file holds the
    /// one item's bytes.
    pub(super) fn make(dir: &Path, name: &str, items: &[(&str, &[u8])]) -> PathBuf {
        let path = dir.join(name);
        let moded = items
            .iter()
            .map(|&(name, data)| match name.rsplit_once(" 0o") {
                Some((name, mode)) => (name, Some(u32::from_str_radix(mode, 8).unwrap()), data),
                None => (name, None, data),
            });
        match Format::of(name).unwrap() {
            Format::Zip => {
                let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
                for (name, mode, data) in moded {
                    let date = zip::DateTime::from_date_and_time(2020, 1, 2, 0, 0, 0).unwrap();
                    let mut options =
                        zip::write::SimpleFileOptions::default().last_modified_time(date);
                    // A zip made on Windows stores DOS attributes, not a unix mode.
                    if let Some(mode) = mode {
                        options = options.unix_permissions(mode).system(zip::System::Unix);
                    }
                    if let Some((link, target)) = name.split_once(" -> ") {
                        zip.add_symlink(link, target, options).unwrap();
                    } else if name.ends_with('/') {
                        zip.add_directory(name, options).unwrap();
                    } else {
                        zip.start_file(name, options).unwrap();
                        zip.write_all(data).unwrap();
                    }
                }
                zip.finish().unwrap();
            }
            Format::SevenZ => {
                let (mut entries, mut readers) = (Vec::new(), Vec::new());
                for (name, mode, data) in moded {
                    let (mut entry, data, kind) =
                        match (name.split_once(" -> "), name.strip_suffix('/')) {
                            (Some((link, target)), _) => (
                                sevenz_rust2::ArchiveEntry::new_file(link),
                                target.as_bytes(),
                                0o120000,
                            ),
                            (None, Some(folder)) => (
                                sevenz_rust2::ArchiveEntry::new_directory(folder),
                                &b""[..],
                                0o040000,
                            ),
                            (None, None) => {
                                (sevenz_rust2::ArchiveEntry::new_file(name), data, 0o100000)
                            }
                        };
                    entry.has_last_modified_date = true;
                    entry.last_modified_date = dated().try_into().unwrap();
                    // As 7-Zip stores a unix mode: in the high 16 bits, flagged by 0x8000. A link
                    // always gets one, as that is where its type is.
                    if let Some(mode) = mode.or((kind == 0o120000).then_some(0o777)) {
                        entry.has_windows_attributes = true;
                        entry.windows_attributes = (kind | mode) << 16 | 0x8000;
                    }
                    entries.push(entry);
                    readers.push(sevenz_rust2::SourceReader::from(data));
                }
                let mut sz = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
                sz.push_archive_entries(entries, readers).unwrap();
                sz.finish().unwrap();
            }
            Format::Tar(packing) => {
                let mut tar = tar::Builder::new(Vec::new());
                for (name, mode, data) in moded {
                    let mut header = tar::Header::new_gnu();
                    header.set_size(data.len() as u64);
                    header.set_mode(mode.unwrap_or(0o644));
                    header.set_mtime(dated().duration_since(UNIX_EPOCH).unwrap().as_secs());
                    let link = [
                        (" -> ", tar::EntryType::Symlink),
                        (" => ", tar::EntryType::Link),
                    ]
                    .into_iter()
                    .find_map(|(arrow, kind)| Some((name.split_once(arrow)?, kind)));
                    if let Some(((link, target), kind)) = link {
                        header.set_entry_type(kind);
                        tar.append_link(&mut header, link, target).unwrap();
                        continue;
                    }
                    let (name, kind) = match (name.ends_with('/'), name.strip_suffix('|')) {
                        (true, _) => (name, tar::EntryType::Directory),
                        (false, Some(fifo)) => (fifo, tar::EntryType::Fifo),
                        (false, None) => (name, tar::EntryType::Regular),
                    };
                    header.set_entry_type(kind);
                    if tar.append_data(&mut header, name, data).is_err() {
                        let field = &mut header.as_old_mut().name;
                        field.fill(0);
                        field[..name.len()].copy_from_slice(name.as_bytes());
                        header.set_cksum();
                        tar.append(&header, data).unwrap();
                    }
                }
                fs::write(&path, packed(packing, &tar.into_inner().unwrap())).unwrap();
            }
            Format::Lone(packing) => {
                let [(_, data)] = items else {
                    panic!("a lone compressed file holds one item");
                };
                fs::write(&path, packed(packing, data)).unwrap();
            }
        }
        path
    }

    /// Writes `dir/name`: a zip whose one file, `s.txt` holding "hush", is encrypted with the
    /// password "secret", or a 7z whose contents are, holding `hello.txt` with "hi"; the 7z's
    /// names are encrypted too unless `name` starts with `names-plain`.
    pub(super) fn secret(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        if name.ends_with(".zip") {
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default()
                .with_aes_encryption(zip::AesMode::Aes256, "secret");
            zip.start_file("s.txt", options).unwrap();
            zip.write_all(b"hush").unwrap();
            zip.finish().unwrap();
        } else {
            let mut sz = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
            sz.set_content_methods(vec![
                sevenz_rust2::encoder_options::AesEncoderOptions::new("secret".into()).into(),
                sevenz_rust2::EncoderMethod::LZMA2.into(),
            ]);
            sz.set_encrypt_header(!name.starts_with("names-plain"));
            sz.push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("hello.txt"),
                Some(&b"hi"[..]),
            )
            .unwrap();
            sz.finish().unwrap();
        }
        path
    }

    fn needs_password(error: &io::Error, archive: &Path) -> bool {
        matches!(problem(error), Some(Problem::NeedsPassword(shown)) if shown == archive)
    }

    /// Whether `path` went to the Recycle Bin or Trash; takes it out of there for good if so.
    pub(super) fn unbin(path: &Path) -> bool {
        #[cfg(target_os = "macos")]
        {
            let went = crate::recycle::trashed()
                .into_iter()
                .find(|(from, _)| from == path);
            went.is_some_and(|(_, at)| fs::remove_file(at).is_ok())
        }
        #[cfg(not(target_os = "macos"))]
        {
            let items: Vec<_> = trash::os_limited::list()
                .unwrap()
                .into_iter()
                .filter(|i| {
                    i.original_parent == path.parent().unwrap()
                        && i.name == *path.file_name().unwrap()
                })
                .collect();
            let found = !items.is_empty();
            trash::os_limited::purge_all(items).unwrap();
            found
        }
    }

    #[cfg(windows)]
    pub(super) fn zone(path: &Path) -> String {
        format!("{}:Zone.Identifier", path.display())
    }

    /// 2020-01-02 at midnight, this computer's time: the date [`make`] gives every entry, as a
    /// zip stores the time it was made in local time.
    pub(super) fn dated() -> SystemTime {
        let civil = jiff::civil::date(2020, 1, 2).at(0, 0, 0, 0);
        let zoned = civil
            .to_zoned_datetime(jiff::tz::TimeZone::system())
            .unwrap();
        SystemTime::try_from(zoned).unwrap()
    }

    fn packed(packing: Packing, bytes: &[u8]) -> Vec<u8> {
        match packing {
            Packing::Plain => bytes.to_vec(),
            Packing::Gzip => {
                let mut gz =
                    flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                gz.write_all(bytes).unwrap();
                gz.finish().unwrap()
            }
            Packing::Xz => {
                let mut xz =
                    lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(6))
                        .unwrap();
                xz.write_all(bytes).unwrap();
                xz.finish().unwrap()
            }
            Packing::Zstd => zstd::encode_all(bytes, 0).unwrap(),
            Packing::Bzip2 => {
                let mut bz =
                    bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
                bz.write_all(bytes).unwrap();
                bz.finish().unwrap()
            }
        }
    }

    #[test]
    fn formats_are_told_by_name() {
        assert_eq!(Format::of("A.TGZ"), Some(Format::Tar(Packing::Gzip)));
        assert_eq!(Format::of("x.tar.zst"), Some(Format::Tar(Packing::Zstd)));
        assert_eq!(
            Format::of("notes.txt.gz"),
            Some(Format::Lone(Packing::Gzip))
        );
        assert_eq!(Format::of("x.rar"), None);
        assert_eq!(Format::of("x.iso"), None);
    }

    #[test]
    fn pack_endings_are_told_and_stepped_through() {
        // The name, whether Tab steps back (Shift+Tab), its pack ending, and the name Tab gives.
        let table = [
            ("x.tgz", false, Some(".tar.gz"), "x.tar.zst"),
            ("x.TZST", false, Some(".tar.zst"), "x.7z"),
            ("x.ZIP", false, Some(".zip"), "x.tar.gz"),
            ("x.tar.xz", false, None, "x.zip"),
            ("x", true, None, "x.7z"),
        ];
        for (name, back, ending, stepped) in table {
            assert_eq!(pack_ending(name), ending, "{name}");
            assert_eq!(with_pack_format(name, back), stepped, "{name}");
        }
    }

    #[test]
    fn a_tar_date_too_far_ahead_to_hold_lists_with_no_date() {
        let dir = scratch("tar-far-date");
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mtime(u64::MAX);
        tar.append_data(&mut header, "a.txt", &b"a"[..]).unwrap();
        let archive = dir.join("a.tar");
        fs::write(&archive, tar.into_inner().unwrap()).unwrap();

        let entries = list(&archive, Sort::default(), false).unwrap();

        assert_eq!(names(&entries), ["a.txt"]);
        assert_eq!(entries[0].modified, None);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn every_format_lists_its_top_level() {
        let dir = scratch("every-format");
        let items: &[(&str, &[u8])] = &[("docs/readme.md", b"hi"), ("top.txt", b"12345")];
        let archives: Vec<PathBuf> = ["zip", "7z", "tar", "tar.gz", "tar.xz", "tar.zst", "tar.bz2"]
            .iter()
            .map(|ext| make(&dir, &format!("a.{ext}"), items))
            .collect();

        for archive in &archives {
            let entries = list(archive, Sort::default(), false).unwrap();

            assert_eq!(
                names(&entries),
                ["docs", "top.txt"],
                "{}",
                archive.display()
            );
            assert!(entries[0].is_dir, "{}", archive.display());
            assert_eq!(entries[1].size, 5, "{}", archive.display());
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn folders_only_implied_by_deeper_entries_are_listed() {
        let dir = scratch("implied");
        let archive = make(&dir, "a.zip", &[("a/b/c.txt", b"x")]);
        let a = archive.join("a");

        let inside_a = list(&a, Sort::default(), false).unwrap();

        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["a"]
        );
        assert_eq!(names(&inside_a), ["b"]);
        assert!(inside_a[0].is_dir);
        assert_eq!(inside_a[0].path, a.join("b"));
        assert_eq!(
            names(&list(&a.join("b"), Sort::default(), false).unwrap()),
            ["c.txt"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_lone_file_lists_as_one_file_named_without_its_extension() {
        let dir = scratch("lone");
        let gz = make(&dir, "notes.txt.gz", &[("", b"abc")]);
        let xz = make(&dir, "notes.txt.xz", &[("", b"abc")]);

        let in_gz = list(&gz, Sort::default(), false).unwrap();
        let in_xz = list(&xz, Sort::default(), false).unwrap();

        assert_eq!(names(&in_gz), ["notes.txt"]);
        assert!(!in_gz[0].size_known);
        assert_eq!(names(&in_xz), ["notes.txt"]);
        assert!(in_xz[0].size_known);
        assert_eq!(in_xz[0].size, 3);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dot_names_are_hidden_unless_asked() {
        let dir = scratch("hidden");
        let archive = make(&dir, "a.zip", &[(".env", b""), ("a.txt", b"")]);

        let all = list(&archive, Sort::default(), true).unwrap();

        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["a.txt"]
        );
        assert_eq!(names(&all), [".env", "a.txt"]);
        assert!(all[0].hidden);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hostile_names_are_left_out() {
        let dir = scratch("hostile");
        let archive = make(
            &dir,
            "a.zip",
            &[
                ("../up.txt", b""),
                ("/abs.txt", b""),
                ("C:/drive.txt", b""),
                ("a/../../x.txt", b""),
                // On Windows, joining a part with a drive leaves the archive's path behind.
                ("a/C:/x.txt", b""),
                ("a/C:evil.txt", b""),
                ("a/fine.txt", b""),
                ("ok.txt", b""),
            ],
        );

        assert_eq!(
            names(&list(&archive, Sort::default(), true).unwrap()),
            ["a", "ok.txt"]
        );
        assert_eq!(
            names(&list(&archive.join("a"), Sort::default(), true).unwrap()),
            ["fine.txt"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_recorded_as_a_file_and_a_folder_is_a_folder() {
        let dir = scratch("file-and-folder");
        let archive = make(
            &dir,
            "a.tar",
            &[("a", b"1"), ("a/in-a", b"2"), ("c/in-c", b"3"), ("c", b"4")],
        );

        let entries = list(&archive, Sort::default(), false).unwrap();

        assert_eq!(names(&entries), ["a", "c"]);
        assert!(entries.iter().all(|e| e.is_dir));
        assert_eq!(
            names(&list(&archive.join("c"), Sort::default(), false).unwrap()),
            ["in-c"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tar_links_are_told_apart_and_specials_left_out() {
        let dir = scratch("tar-links");
        let archive = make(
            &dir,
            "a.tar",
            &[
                ("a.txt", b"x"),
                ("l -> a.txt", b""),
                ("h => a.txt", b""),
                ("f|", b""),
            ],
        );
        let toc = toc(&archive, &archive).unwrap();

        assert_eq!(
            names(&list(&archive, Sort::default(), true).unwrap()),
            ["a.txt", "h", "l"]
        );
        assert_eq!(toc.item("l").unwrap().link, Some(toc::Link::Symbolic));
        assert_eq!(toc.item("h").unwrap().link, Some(toc::Link::Hard));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zip_and_7z_symlinks_are_told_apart() {
        let dir = scratch("links");
        for ext in ["zip", "7z"] {
            let archive = make(
                &dir,
                &format!("a.{ext}"),
                &[("a.txt 0o644", b"x"), ("l -> a.txt", b"")],
            );
            let toc = toc(&archive, &archive).unwrap();

            assert_eq!(
                toc.item("l").unwrap().link,
                Some(toc::Link::Symbolic),
                "{ext}"
            );
            assert_eq!(toc.item("a.txt").unwrap().link, None, "{ext}");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn modes_come_from_every_format_that_stores_them() {
        let dir = scratch("modes");
        for ext in ["zip", "tar", "7z"] {
            let archive = make(&dir, &format!("m.{ext}"), &[("run.sh 0o755", b"")]);

            assert_eq!(
                toc(&archive, &archive)
                    .unwrap()
                    .item("run.sh")
                    .unwrap()
                    .mode,
                Some(0o755),
                "{ext}"
            );
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zip_entry_made_off_unix_has_no_mode() {
        let dir = scratch("dos-mode");
        let archive = dir.join("a.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let dos = zip::write::SimpleFileOptions::default().system(zip::System::Dos);
        zip.start_file("a.txt", dos).unwrap();
        zip.finish().unwrap();

        assert_eq!(
            toc(&archive, &archive).unwrap().item("a.txt").unwrap().mode,
            None
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn everything_under_a_folder_comes_with_folders_before_their_contents() {
        let dir = scratch("under");
        let archive = make(
            &dir,
            "a.zip",
            &[
                ("docs/sub/b.txt", b""),
                ("docs/a.txt", b""),
                ("top.txt", b""),
            ],
        );
        let toc = toc(&archive, &archive).unwrap();

        let under: Vec<String> = toc
            .under("docs")
            .unwrap()
            .into_iter()
            .map(|(path, _)| path)
            .collect();

        let mut sorted = under.clone();
        sorted.sort();
        assert_eq!(sorted, ["a.txt", "sub", "sub/b.txt"]);
        assert!(
            under.iter().position(|p| p == "sub") < under.iter().position(|p| p == "sub/b.txt")
        );
        assert!(toc.under("top.txt").is_none());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn each_gives_the_wanted_items_and_only_them() {
        let dir = scratch("each");
        let items: &[(&str, &[u8])] = &[("a", b"1"), ("b", b"22"), ("c", b"333")];
        for ext in ["zip", "7z", "tar.gz"] {
            let archive = make(&dir, &format!("e.{ext}"), items);
            let toc = toc(&archive, &archive).unwrap();
            let index = |name| toc.item(name).unwrap().index;
            let mut got = Vec::new();

            formats::each(
                &archive,
                &archive,
                format(&archive).unwrap(),
                None,
                &HashSet::from([index("a"), index("c")]),
                |i, _, data| {
                    let name = ["a", "b", "c"]
                        .into_iter()
                        .find(|&n| index(n) == i)
                        .unwrap();
                    let mut bytes = Vec::new();
                    data.read_to_end(&mut bytes)?;
                    got.push((name, bytes));
                    Ok(())
                },
            )
            .unwrap();

            assert_eq!(got, [("a", b"1".to_vec()), ("c", b"333".to_vec())], "{ext}");
        }
        let lone = make(&dir, "n.txt.gz", &[("", b"lone")]);
        let mut got = Vec::new();
        formats::each(
            &lone,
            &lone,
            format(&lone).unwrap(),
            None,
            &HashSet::from([0]),
            |i, _, data| {
                let mut bytes = Vec::new();
                data.read_to_end(&mut bytes)?;
                got.push((i, bytes));
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(got, [(0, b"lone".to_vec())]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_name_thousands_of_folders_deep_is_read() {
        let dir = scratch("deep");
        let name = format!("{}x.txt", "a/".repeat(30_000));
        let archive = make(&dir, "a.zip", &[(&name, b"")]);

        assert_eq!(count(&archive).unwrap(), (30_001, 0));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_changed_archive_is_read_again() {
        let dir = scratch("changed");
        let archive = make(&dir, "a.zip", &[("one.txt", b"1")]);
        let size = fs::metadata(&archive).unwrap().len();
        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["one.txt"]
        );

        // The same size, so only the modified time tells; set, as a clock that hasn't ticked
        // since the first write would leave it as it was.
        make(&dir, "a.zip", &[("two.txt", b"2")]);
        let rewritten = fs::File::options().write(true).open(&archive).unwrap();
        rewritten
            .set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000))
            .unwrap();
        drop(rewritten);

        assert_eq!(fs::metadata(&archive).unwrap().len(), size);
        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["two.txt"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_named_like_an_archive_is_a_folder() {
        let dir = scratch("folder-zip");
        let folder = dir.join("backup.zip");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("f.txt"), "").unwrap();

        assert_eq!(boundary(&folder), None);
        assert_eq!(
            names(&list_dir(&folder, Sort::default(), false).unwrap()),
            ["f.txt"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_boundary_splits_at_the_archive_file() {
        let dir = scratch("boundary");
        let archive = make(&dir, "a.zip", &[("docs/x", b"")]);

        assert_eq!(
            boundary(&archive.join("docs").join("x")),
            Some((archive.clone(), "docs/x".into()))
        );
        assert_eq!(boundary(&archive), Some((archive.clone(), "".into())));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_place_in_one_archive_is_shown_in_that_archive_and_a_folder_in_none() {
        let dir = scratch("shown");
        let archive = make(&dir, "a.zip", &[("docs/x", b"")]);

        assert_eq!(shown_archive(&archive.join("docs")).unwrap(), archive);
        assert_eq!(
            shown_archive(&dir).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn listing_a_folder_inside_an_archive_reads_the_archive() {
        let dir = scratch("list-dir");
        let archive = make(&dir, "a.tar.gz", &[("docs/readme.md", b"hi")]);

        assert_eq!(
            names(&list_dir(&archive.join("docs"), Sort::default(), false).unwrap()),
            ["readme.md"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_item_and_what_a_folder_holds_are_told() {
        let dir = scratch("entry-count");
        let archive = make(
            &dir,
            "a.7z",
            &[
                ("docs/a.txt", b"12"),
                ("docs/sub/b.txt", b"345"),
                ("top.txt", b"6"),
            ],
        );
        let docs = archive.join("docs");

        let a = entry(&docs.join("a.txt")).unwrap();

        assert_eq!((a.name.as_str(), a.is_dir, a.size), ("a.txt", false, 2));
        assert!(entry(&docs).unwrap().is_dir);
        assert_eq!(count(&docs).unwrap(), (3, 5));
        assert_eq!(count(&archive).unwrap(), (5, 6));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_archive_is_unreadable_not_locked() {
        let dir = scratch("broken");
        let archive = dir.join("x.zip");
        fs::write(&archive, "not a zip").unwrap();

        let error = list(&archive, Sort::default(), false).unwrap_err();

        assert!(
            matches!(problem(&error), Some(Problem::Unreadable(shown, _)) if *shown == archive),
            "{error:?}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_start_of_a_file_inside_is_read_without_the_rest() {
        let dir = scratch("read-start");
        let archive = dir.join("a.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("big.txt", stored).unwrap();
        zip.write_all(&[b'a'; 10_000]).unwrap();
        zip.finish().unwrap();
        // The file's last byte, which then fails the check the zip makes at the file's end.
        let mut bytes = fs::read(&archive).unwrap();
        let last = bytes.iter().rposition(|&b| b == b'a').unwrap();
        bytes[last] = b'b';
        fs::write(&archive, bytes).unwrap();
        let file = archive.join("big.txt");

        assert_eq!(read_start(&file, 100).unwrap(), [b'a'; 100]);
        assert!(
            read_start(&file, 20_000).is_err(),
            "the whole file is broken"
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zip_entry_packed_with_bzip2_reads() {
        let dir = scratch("zip-bzip2");
        let archive = dir.join("a.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let bzip2 = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Bzip2);
        zip.start_file("a.txt", bzip2).unwrap();
        zip.write_all(b"packed").unwrap();
        zip.finish().unwrap();

        let bytes = read_start(&archive.join("a.txt"), usize::MAX).unwrap();

        assert_eq!(bytes, b"packed");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn joined_bzip2_streams_read_in_full() {
        let dir = scratch("bzip2-parts");
        let joined =
            |a: &[u8], b: &[u8]| [packed(Packing::Bzip2, a), packed(Packing::Bzip2, b)].concat();
        let lone = dir.join("joined.bz2");
        fs::write(&lone, joined(b"first ", b"second")).unwrap();
        let mut tar = tar::Builder::new(Vec::new());
        for name in ["a.txt", "b.txt"] {
            let mut header = tar::Header::new_gnu();
            header.set_size(1);
            tar.append_data(&mut header, name, &b"x"[..]).unwrap();
        }
        let tar_bytes = tar.into_inner().unwrap();
        let (start, end) = tar_bytes.split_at(512);
        let tar = dir.join("joined.tar.bz2");
        fs::write(&tar, joined(start, end)).unwrap();

        let lone_entries = list(&lone, Sort::default(), false).unwrap();
        let bytes = read_start(&lone.join("joined"), usize::MAX).unwrap();
        let tar_entries = list(&tar, Sort::default(), false).unwrap();

        assert_eq!(names(&lone_entries), ["joined"]);
        assert_eq!(bytes, b"first second");
        assert_eq!(names(&tar_entries), ["a.txt", "b.txt"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_7z_says_why_in_plain_words() {
        let dir = scratch("broken-7z");
        let junk = dir.join("junk.7z");
        fs::write(
            &junk,
            "not a 7z archive, only text long enough to fill its header",
        )
        .unwrap();
        let cut = make(&dir, "cut.7z", &[("a.txt", &[b'a'; 1000])]);
        let bytes = fs::read(&cut).unwrap();
        fs::write(&cut, &bytes[..bytes.len() - 10]).unwrap();

        let junk_error = list(&junk, Sort::default(), false).unwrap_err();
        let cut_error = list(&cut, Sort::default(), false).unwrap_err();

        assert_eq!(
            problem(&junk_error),
            Some(&Problem::Unreadable(
                junk.clone(),
                crate::t!("archive-not-7z")
            ))
        );
        assert_eq!(
            problem(&cut_error),
            Some(&Problem::Unreadable(
                cut.clone(),
                crate::t!("archive-cut-short")
            ))
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_zst_that_starts_with_a_skippable_frame_has_no_known_size() {
        let dir = scratch("skippable");
        let zst = dir.join("notes.txt.zst");
        let mut bytes = [0x184D_2A50u32.to_le_bytes(), 4u32.to_le_bytes(), *b"skip"].concat();
        bytes.extend(zstd::encode_all(&b"abc"[..], 0).unwrap());
        fs::write(&zst, bytes).unwrap();

        let entries = list(&zst, Sort::default(), false).unwrap();

        assert_eq!(names(&entries), ["notes.txt"]);
        assert!(!entries[0].size_known);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_local_copy_keeps_the_name_and_the_bytes() {
        let dir = scratch("local-copy");
        let archive = make(&dir, "a.tar.gz", &[("docs/r.md", b"hello")]);
        let mut temp = Temp::open(&dir).unwrap();

        let copy = local_copy_in(&mut temp, &archive.join("docs").join("r.md")).unwrap();

        assert_eq!(copy.file_name().unwrap(), "r.md");
        assert_eq!(fs::read(&copy).unwrap(), b"hello");
        temp.clear();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_is_made_again_once_it_or_its_archive_changed() {
        let dir = scratch("copy-again");
        let archive = make(&dir, "a.zip", &[("r.md", b"one")]);
        let file = archive.join("r.md");
        let mut temp = Temp::open(&dir).unwrap();
        let first = local_copy_in(&mut temp, &file).unwrap();

        let again = local_copy_in(&mut temp, &file).unwrap();
        fs::write(&first, "edited").unwrap();
        let after_edit = local_copy_in(&mut temp, &file).unwrap();
        make(&dir, "a.zip", &[("r.md", b"two!")]);
        let after_change = local_copy_in(&mut temp, &file).unwrap();

        assert_eq!(again, first);
        assert_ne!(after_edit, first);
        assert_eq!(fs::read(&after_edit).unwrap(), b"one");
        assert_eq!(fs::read(&first).unwrap(), b"edited");
        assert_eq!(fs::read(&after_change).unwrap(), b"two!");
        temp.clear();
        unbin(&first);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_encrypted_zip_lists_but_its_contents_are_locked() {
        let dir = scratch("aes-zip");
        let archive = secret(&dir, "s.zip");
        let file = archive.join("s.txt");

        let error = read_start(&file, 10).unwrap_err();

        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["s.txt"]
        );
        assert_eq!(locked(&file).unwrap(), Some(archive.clone()));
        assert!(needs_password(&error, &archive), "{error:?}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wrong_password_is_not_taken_and_a_right_one_unlocks() {
        let dir = scratch("password");
        let archive = secret(&dir, "s.zip");
        let file = archive.join("s.txt");

        assert!(!try_password(&archive, "nope").unwrap());
        assert_eq!(locked(&file).unwrap(), Some(archive.clone()));
        assert!(try_password(&archive, "secret").unwrap());
        assert_eq!(locked(&file).unwrap(), None);
        assert_eq!(read_start(&file, 10).unwrap(), b"hush");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_7z_with_locked_names_needs_the_password_to_list() {
        let dir = scratch("locked-7z");
        let archive = secret(&dir, "names-locked.7z");

        let error = list(&archive, Sort::default(), false).unwrap_err();

        assert!(needs_password(&error, &archive), "{error:?}");
        assert_eq!(locked(&archive).unwrap(), Some(archive.clone()));
        assert!(!try_password(&archive, "nope").unwrap());
        assert!(try_password(&archive, "secret").unwrap());
        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["hello.txt"]
        );
        assert_eq!(read_start(&archive.join("hello.txt"), 10).unwrap(), b"hi");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_7z_with_plain_names_lists_but_its_contents_are_locked() {
        let dir = scratch("plain-7z");
        let archive = secret(&dir, "names-plain.7z");
        let file = archive.join("hello.txt");

        let error = read_start(&file, 10).unwrap_err();

        assert_eq!(
            names(&list(&archive, Sort::default(), false).unwrap()),
            ["hello.txt"]
        );
        assert_eq!(locked(&file).unwrap(), Some(archive.clone()));
        assert!(needs_password(&error, &archive), "{error:?}");
        assert!(!try_password(&archive, "nope").unwrap());
        assert!(try_password(&archive, "secret").unwrap());
        assert_eq!(read_start(&file, 10).unwrap(), b"hi");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_wrong_zip_password_that_passed_the_check_is_forgotten_once_it_fails_to_read() {
        use zip::unstable::write::FileOptionsExt as _;
        let dir = scratch("false-accept");
        let archive = dir.join("old.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        let options = zip::write::SimpleFileOptions::default()
            .with_deprecated_encryption(b"secret")
            .unwrap();
        zip.start_file("s.txt", options).unwrap();
        zip.write_all(b"hush").unwrap();
        zip.finish().unwrap();
        let file = archive.join("s.txt");
        // ZipCrypto's check lets about 1 wrong password in 256 through.
        let passed = (0..10_000).any(|n| try_password(&archive, &n.to_string()).unwrap());
        assert!(passed);

        let error = read_start(&file, usize::MAX).unwrap_err();

        assert!(
            matches!(problem(&error), Some(Problem::WrongPassword(shown)) if *shown == archive),
            "{error:?}"
        );
        assert_eq!(locked(&file).unwrap(), Some(archive.clone()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_made_with_a_password_since_forgotten_needs_it_again() {
        let dir = scratch("copy-forgotten");
        let archive = secret(&dir, "s.zip");
        let file = archive.join("s.txt");
        let mut temp = Temp::open(&dir).unwrap();
        assert!(try_password(&archive, "secret").unwrap());
        local_copy_in(&mut temp, &file).unwrap();
        keep_passwords_for(std::slice::from_ref(&archive), &[]);

        let error = local_copy_in(&mut temp, &file).unwrap_err();

        assert!(needs_password(&error, &archive), "{error:?}");
        temp.clear();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn passwords_are_forgotten_once_no_place_is_inside() {
        let dir = scratch("forget");
        let archive = secret(&dir, "names-locked.7z");
        assert!(try_password(&archive, "secret").unwrap());
        list(&archive, Sort::default(), false).unwrap();
        let (outside, inside) = (std::slice::from_ref(&dir), &[archive.join("x")]);

        keep_passwords_for(outside, outside);
        let kept_before_going_in = locked(&archive).unwrap();
        keep_passwords_for(outside, inside);
        let kept_inside = locked(&archive).unwrap();
        keep_passwords_for(inside, outside);

        assert_eq!(kept_before_going_in, None);
        assert_eq!(kept_inside, None);
        assert_eq!(locked(&archive).unwrap(), Some(archive.clone()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn clearing_bins_edited_copies_and_deletes_the_rest() {
        let dir = scratch("clear");
        let archive = make(
            &dir,
            "a.zip",
            &[("edited.txt", b"1"), ("untouched.txt", b"2")],
        );
        let mut temp = Temp::open(&dir).unwrap();
        let session = temp.dir().to_path_buf();
        let edited = local_copy_in(&mut temp, &archive.join("edited.txt")).unwrap();
        let untouched = local_copy_in(&mut temp, &archive.join("untouched.txt")).unwrap();
        fs::OpenOptions::new()
            .append(true)
            .open(&edited)
            .unwrap()
            .write_all(b" more")
            .unwrap();

        temp.clear();

        assert!(unbin(&edited), "the edited copy went to the bin");
        assert!(!untouched.exists());
        assert!(!session.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_stale_folder_is_cleared_but_a_live_one_is_left() {
        let root = scratch("stale");
        let live = Temp::open(&root).unwrap();
        let stale = root.join("spud-archives-1-1");
        fs::create_dir(&stale).unwrap();
        fs::write(stale.join("lock"), "").unwrap();

        temp::clear_stale(&root);

        assert!(!stale.exists());
        assert!(live.dir().exists());
        live.clear();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_stale_list_naming_anything_outside_its_folder_deletes_nothing() {
        let root = scratch("stale-outside");
        let victim = root.join("victim.txt");
        fs::write(&victim, "keep").unwrap();
        let (size, modified) = temp::stamp(&victim).unwrap();
        let nanos = modified.duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let stale = root.join("spud-archives-1-1");
        fs::create_dir_all(stale.join("1")).unwrap();
        fs::write(stale.join("lock"), "").unwrap();
        let list = format!("1/../../victim.txt\t{size}\t{nanos}\n..\t{size}\t{nanos}\n");
        fs::write(stale.join("copies"), list).unwrap();

        temp::clear_stale(&root);

        assert!(victim.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_whose_name_holds_a_tab_or_a_line_break_is_cleared() {
        let dir = scratch("clear-odd-names");
        let archive = make(&dir, "a.zip", &[("a\tb.txt", b"1"), ("c\nd.txt", b"2")]);
        let mut temp = Temp::open(&dir).unwrap();
        let session = temp.dir().to_path_buf();
        local_copy_in(&mut temp, &archive.join("a\tb.txt")).unwrap();
        local_copy_in(&mut temp, &archive.join("c\nd.txt")).unwrap();

        temp.clear();

        assert!(!session.exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_look_into_the_temporary_folder() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("private");
        let temp = Temp::open(&root).unwrap();

        let mode = fs::metadata(temp.dir()).unwrap().permissions().mode();

        assert_eq!(mode & 0o777, 0o700);
        temp.clear();
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn runs_keep_their_copies_in_the_cache_folder() {
        // Where the OS names no cache folder, the fallback is all there is.
        if let Some(cache) = dirs::cache_dir() {
            assert_eq!(default_session_root(), cache.join("spud"));
        }
    }

    /// The only test that uses the session's folder, which it clears at the end.
    #[test]
    fn an_archive_inside_an_archive_opens_like_a_folder() {
        let dir = scratch("nested");
        let inner = make(&dir, "inner.tar.gz", &[("docs/r.md", b"hello")]);
        let outer = make(
            &dir,
            "outer.zip",
            &[("inner.tar.gz", &fs::read(&inner).unwrap())],
        );
        let docs = outer.join("inner.tar.gz").join("docs");
        #[cfg(windows)]
        fs::write(zone(&outer), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();

        assert_eq!(
            names(&list(&outer.join("inner.tar.gz"), Sort::default(), false).unwrap()),
            ["docs"]
        );
        assert_eq!(
            names(&list(&docs, Sort::default(), false).unwrap()),
            ["r.md"]
        );
        assert_eq!(read_start(&docs.join("r.md"), 10).unwrap(), b"hello");
        assert_eq!(shown_archive(&docs).unwrap(), outer.join("inner.tar.gz"));
        #[cfg(windows)]
        assert_eq!(
            fs::read_to_string(zone(&local_copy(&docs.join("r.md")).unwrap())).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\n",
            "the mark goes on through the inner archive's copy"
        );
        clear_temp();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_local_copy_keeps_the_internet_mark() {
        let dir = scratch("zone");
        let archive = make(&dir, "a.zip", &[("r.md", b"hi")]);
        fs::write(zone(&archive), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let mut temp = Temp::open(&dir).unwrap();

        let copy = local_copy_in(&mut temp, &archive.join("r.md")).unwrap();

        assert_eq!(
            fs::read_to_string(zone(&copy)).unwrap(),
            "[ZoneTransfer]\r\nZoneId=3\r\n"
        );
        temp.clear();
        fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_local_copy_keeps_the_quarantine_mark() {
        let dir = scratch("quarantine");
        let archive = make(&dir, "a.zip", &[("r.md", b"hi")]);
        rustix::fs::setxattr(
            archive.as_path(),
            "com.apple.quarantine",
            b"0081;0;spud;",
            rustix::fs::XattrFlags::empty(),
        )
        .unwrap();
        let mut temp = Temp::open(&dir).unwrap();

        let copy = local_copy_in(&mut temp, &archive.join("r.md")).unwrap();

        let mut mark = [0; 64];
        let len =
            rustix::fs::getxattr(copy.as_path(), "com.apple.quarantine", &mut mark[..]).unwrap();
        assert_eq!(&mark[..len], b"0081;0;spud;");
        temp.clear();
        fs::remove_dir_all(&dir).unwrap();
    }
}
