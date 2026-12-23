//! Packing into a new archive, the [`Transfer::Pack`](crate::transfer::Transfer) side of
//! [`transfer::run`](crate::transfer::run). The archive is written to a free temporary name next
//! to where it goes, `<name>.spud-tmp` or a numbered one, and renamed into place once whole, never
//! over an item already there, so what is at its name is always a finished archive. Every file's
//! bytes come through a [`Source`], which follows the job's pause and cancel and holds the file to
//! the size the archive records for it.

use super::{Format, Packing};
use crate::{
    i18n::error_text,
    t,
    transfer::{Placed, Progress, Report, free_name, rename_no_replace, tree_size},
};
use flate2::{Compression, write::GzEncoder};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, SourceReader, encoder_options::Lzma2Options};
use std::{
    cell::Cell,
    ffi::OsString,
    fs::{self, File, Metadata},
    io::{self, Read, Write},
    mem,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
    time::UNIX_EPOCH,
};
use zip::{ZipWriter, write::SimpleFileOptions};

/// Packs `sources`, items of one folder, into the new archive file `dest`, in the format its name
/// ends with: zip, tar.gz, tar.zst or 7z. Follows the pause and cancel requests in `progress`,
/// whose `total` is the sources' size and `done` the bytes read.
///
/// Names in the archive are relative to the sources' folder. Hidden items go in, and every folder
/// does, empty ones too. zip and tar store links as links. 7z follows them: what a link leads to
/// is stored under the link's name, and a link to a folder being packed above it is left out.
///
/// [`Report::placed`] holds the archive, as coming from the first source, once it is in place;
/// [`Report::finished`] the sources packed with nothing left out; [`Report::failed`] the items left
/// out, each with why; [`Report::made`] the folders made to hold the archive. An item that can't
/// be read is left out and the archive is still made, unless every item was left out: then no
/// archive is made, and those items are in `failed`. No archive is made either when a file can't
/// be read to its end or ends before the size it had when packing reached it: then that file
/// fails alone. Nor is one made when `dest` is taken or writing fails: then every source fails
/// with the one reason. Cancelled, it fails nothing. Whenever no archive is made, nothing new is
/// left at `dest`, and nothing at the temporary name.
pub(crate) fn pack(sources: &[PathBuf], dest: &Path, progress: &Progress) -> Report {
    let total = sources.iter().map(|source| tree_size(source)).sum();
    progress.total.store(total, Relaxed);
    let mut report = Report::default();
    let broke = Cell::new(None);
    match make(sources, dest, progress, &broke, &mut report.made) {
        Ok((placed, failed)) => {
            if placed {
                report.finished = (sources.iter())
                    .filter(|source| !failed.iter().any(|(path, _)| path.starts_with(source)))
                    .cloned()
                    .collect();
                report.placed = (sources.iter().take(1))
                    .map(|source| Placed {
                        source: source.clone(),
                        dest: dest.to_path_buf(),
                        replaced: false,
                    })
                    .collect();
            }
            report.failed = failed;
        }
        Err(_) if progress.cancelled.load(Relaxed) => {}
        Err(e) => {
            let why = error_text(&e);
            report.failed = match broke.take() {
                Some(file) => vec![(file, why)],
                None => (sources.iter())
                    .map(|source| (source.clone(), why.clone()))
                    .collect(),
            };
        }
    }
    report.cancelled = progress.cancelled.load(Relaxed);
    report
}

/// Makes the archive `dest` as [`pack`] says, adding the folders it makes to `made`, and putting
/// in `broke` the file that failed it, if one did; whether it put the archive in place, and the
/// items it left out, each with why.
fn make(
    sources: &[PathBuf],
    dest: &Path,
    progress: &Progress,
    broke: &Cell<Option<PathBuf>>,
    made: &mut Vec<PathBuf>,
) -> io::Result<(bool, Vec<(PathBuf, String)>)> {
    if dest.symlink_metadata().is_ok() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let (Some(folder), Some(name)) = (dest.parent(), dest.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let missing: Vec<PathBuf> = (folder.ancestors())
        .take_while(|a| !a.as_os_str().is_empty() && a.symlink_metadata().is_err())
        .map(Path::to_path_buf)
        .collect();
    fs::create_dir_all(folder)?;
    made.extend(missing.into_iter().rev());
    let name = name.to_string_lossy();
    // A free name, past one a crash left behind.
    let temp = free_name(&dest.with_file_name(format!("{name}.spud-tmp")), false);
    let mut walk = Walk {
        progress,
        broke,
        temp: (
            temp.file_name().unwrap_or_default().to_os_string(),
            folder.canonicalize()?,
        ),
        above: Vec::new(),
        packed: false,
        failed: Vec::new(),
    };
    let file = File::create_new(&temp)?;
    let written = (walk.write(file, sources, Format::of(&name))).and_then(|()| {
        match (progress.proceed(), walk.packed) {
            (false, _) => Err(cancelled()),
            (true, false) => Ok(false),
            (true, true) => rename_no_replace(&temp, dest).map(|()| true),
        }
    });
    if !matches!(written, Ok(true)) {
        let _ = fs::remove_file(&temp);
    }
    written.map(|placed| (placed, walk.failed))
}

/// The error the walk and a [`Source`] fail with once the job is cancelled: not `Interrupted`,
/// which `io::copy` answers by reading again.
fn cancelled() -> io::Error {
    io::ErrorKind::Other.into()
}

/// A walk through the sources, writing each item into the archive.
struct Walk<'a> {
    progress: &'a Progress,
    /// Where a [`Source`] puts the file that failed the archive.
    broke: &'a Cell<Option<PathBuf>>,
    /// The temporary file's name and its folder, canonical, which the walk leaves out.
    temp: (OsString, PathBuf),
    /// The canonical folders above the item being packed, which a followed link must not lead to.
    above: Vec<PathBuf>,
    /// Whether any item went into the archive.
    packed: bool,
    /// The items left out, each with why.
    failed: Vec<(PathBuf, String)>,
}

impl<'a> Walk<'a> {
    /// Writes `sources` into `file`, an archive in `format`.
    fn write(&mut self, file: File, sources: &[PathBuf], format: Option<Format>) -> io::Result<()> {
        match format {
            Some(Format::Zip) => {
                let mut zip = ZipWriter::new(file);
                self.sources(&mut zip, sources)?;
                zip.finish()?;
            }
            Some(Format::Tar(Packing::Gzip)) => {
                let mut tar = tar::Builder::new(GzEncoder::new(file, Compression::default()));
                self.sources(&mut tar, sources)?;
                tar.into_inner()?.finish()?;
            }
            Some(Format::Tar(Packing::Zstd)) => {
                let zstd = zstd::Encoder::new(file, zstd::DEFAULT_COMPRESSION_LEVEL)?;
                let mut tar = tar::Builder::new(zstd);
                self.sources(&mut tar, sources)?;
                tar.into_inner()?.finish()?;
            }
            Some(Format::SevenZ) => {
                let mut sz = SevenZ {
                    writer: ArchiveWriter::new(file).map_err(io_error)?,
                    entries: Vec::new(),
                    readers: Vec::new(),
                    size: 0,
                };
                self.sources(&mut sz, sources)?;
                sz.write_block()?;
                sz.writer.finish()?;
            }
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        Ok(())
    }

    fn sources<A: Archive<'a>>(&mut self, archive: &mut A, sources: &[PathBuf]) -> io::Result<()> {
        for source in sources {
            let name = source.file_name().unwrap_or_default().to_string_lossy();
            self.item(archive, source, &name)?;
        }
        Ok(())
    }

    /// Packs the item at `path` as `name`, and everything in it when it is a folder, first waiting
    /// while the job is paused. Fails only when the archive can't be made, or with [`cancelled`]
    /// once the job is.
    fn item<A: Archive<'a>>(&mut self, archive: &mut A, path: &Path, name: &str) -> io::Result<()> {
        if !self.progress.proceed() {
            return Err(cancelled());
        }
        let meta = match A::FOLLOWS {
            true => fs::metadata(path),
            false => path.symlink_metadata(),
        };
        let meta = match meta {
            Ok(meta) => meta,
            Err(e) => return self.left_out(path, error_text(&e)),
        };
        if meta.is_dir() {
            return self.folder(archive, path, name, &meta);
        }
        if meta.is_symlink() {
            return match fs::read_link(path) {
                Ok(target) => {
                    self.packed = true;
                    archive.link(name, &meta, &target)
                }
                Err(e) => self.left_out(path, error_text(&e)),
            };
        }
        // Pipes, sockets and devices hold nothing to store.
        if !meta.is_file() {
            return Ok(());
        }
        let file = match File::open(path) {
            Ok(file) => file,
            Err(e) => return self.left_out(path, error_text(&e)),
        };
        let data = Source {
            path: path.to_path_buf(),
            file: Some(file),
            size: meta.len(),
            done: 0,
            progress: self.progress,
            broke: self.broke,
        };
        self.packed = true;
        archive.file(name, path, &meta, data)
    }

    /// Packs the folder at `path` as `name`, before everything in it.
    fn folder<A: Archive<'a>>(
        &mut self,
        archive: &mut A,
        path: &Path,
        name: &str,
        meta: &Metadata,
    ) -> io::Result<()> {
        let real = match path.canonicalize() {
            Ok(real) => real,
            Err(e) => return self.left_out(path, error_text(&e)),
        };
        if A::FOLLOWS && self.above.iter().any(|folder| folder.starts_with(&real)) {
            return self.left_out(path, t!("pack-link-loop"));
        }
        let entries = match fs::read_dir(path).and_then(|dir| dir.collect::<io::Result<Vec<_>>>()) {
            Ok(entries) => entries,
            Err(e) => return self.left_out(path, error_text(&e)),
        };
        self.packed = true;
        archive.folder(name, path, meta)?;
        let holds_temp = real == self.temp.1;
        self.above.push(real);
        for entry in entries {
            let child = entry.file_name();
            if holds_temp && child == self.temp.0 {
                continue;
            }
            // shortcut: a name that isn't valid Unicode is stored with U+FFFD for its bad bytes,
            // in a tar too; hand tar the bytes if someone packs such names.
            let child_name = format!("{name}/{}", child.to_string_lossy());
            self.item(archive, &entry.path(), &child_name)?;
        }
        self.above.pop();
        Ok(())
    }

    /// Notes the item at `path` as left out of the archive for `why`; packing goes on.
    fn left_out(&mut self, path: &Path, why: String) -> io::Result<()> {
        self.failed.push((path.to_path_buf(), why));
        Ok(())
    }
}

/// A file's bytes as packing reads them: never more than `size`, the size the file had when
/// packing reached it, and failing with `UnexpectedEof` if it ends sooner, so each file holds the
/// size its entry records. Names the file as the job's current one at its first read, opening it
/// then if `file` is `None`, and closes it at its end. Adds what it reads to the job's progress,
/// waits after each read while the job is paused, and fails with [`cancelled`] once it is
/// cancelled. Failing any other way, as when the file can't be opened or read or ends sooner,
/// it puts its path in `broke`.
struct Source<'a> {
    path: PathBuf,
    file: Option<File>,
    size: u64,
    /// Bytes read so far.
    done: u64,
    progress: &'a Progress,
    broke: &'a Cell<Option<PathBuf>>,
}

impl Read for Source<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = usize::try_from(self.size - self.done).unwrap_or(usize::MAX);
        let most = buf.len().min(left);
        if most == 0 {
            return Ok(0);
        }
        if self.done == 0
            && let Ok(mut current) = self.progress.current.lock()
        {
            let name = self.path.file_name().unwrap_or_default();
            *current = name.to_string_lossy().into_owned();
        }
        let read = match &mut self.file {
            Some(file) => file.read(&mut buf[..most]),
            None => File::open(&self.path)
                .and_then(|file| self.file.insert(file).read(&mut buf[..most])),
        };
        let n = match read {
            Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
            read => read,
        }
        .inspect_err(|_| self.broke.set(Some(self.path.clone())))?;
        self.done += n as u64;
        if self.done == self.size {
            self.file = None;
        }
        self.progress.done.fetch_add(n as u64, Relaxed);
        if !self.progress.proceed() {
            return Err(cancelled());
        }
        Ok(n)
    }
}

/// An archive being written an item at a time; `name` is an item's path from the archive's top,
/// `/`-separated.
trait Archive<'a> {
    /// Whether links are followed, storing what they lead to, rather than stored as links.
    const FOLLOWS: bool = false;
    fn folder(&mut self, name: &str, path: &Path, meta: &Metadata) -> io::Result<()>;
    fn file(
        &mut self,
        name: &str,
        path: &Path,
        meta: &Metadata,
        data: Source<'a>,
    ) -> io::Result<()>;
    fn link(&mut self, name: &str, meta: &Metadata, target: &Path) -> io::Result<()>;
}

impl Archive<'_> for ZipWriter<File> {
    fn folder(&mut self, name: &str, _: &Path, meta: &Metadata) -> io::Result<()> {
        Ok(self.add_directory(name, zip_options(meta))?)
    }

    fn file(&mut self, name: &str, _: &Path, meta: &Metadata, mut data: Source) -> io::Result<()> {
        // Zip64 from 2 GiB, half what a plain entry holds, so a file that compresses badly can't
        // outgrow its entry.
        let large = meta.len() >= 2 << 30;
        self.start_file(name, zip_options(meta).large_file(large))?;
        io::copy(&mut data, self)?;
        Ok(())
    }

    fn link(&mut self, name: &str, meta: &Metadata, target: &Path) -> io::Result<()> {
        let target = target.to_string_lossy();
        // Other systems don't take `\` as a separator.
        let target = match cfg!(windows) {
            true => target.replace('\\', "/"),
            false => target.into_owned(),
        };
        Ok(self.add_symlink(name, target, zip_options(meta))?)
    }
}

/// Deflate, with `meta`'s modified date and, on unix, its mode.
fn zip_options(meta: &Metadata) -> SimpleFileOptions {
    let options = SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(zip_date(meta));
    #[cfg(unix)]
    let options =
        options.unix_permissions(std::os::unix::fs::PermissionsExt::mode(&meta.permissions()));
    options
}

/// `meta`'s modified date in this computer's local time, as zip stores dates; zip's earliest,
/// 1980-01-01, for one it can't hold.
fn zip_date(meta: &Metadata) -> zip::DateTime {
    let local = || {
        let modified = jiff::Timestamp::try_from(meta.modified().ok()?).ok()?;
        let at = modified.to_zoned_datetime(jiff::tz::TimeZone::system());
        let (month, day, hour) = (at.month() as u8, at.day() as u8, at.hour() as u8);
        let (minute, second) = (at.minute() as u8, at.second() as u8);
        let year = u16::try_from(at.year()).ok()?;
        zip::DateTime::from_date_and_time(year, month, day, hour, minute, second).ok()
    };
    local().unwrap_or_default()
}

impl<W: Write> Archive<'_> for tar::Builder<W> {
    fn folder(&mut self, name: &str, _: &Path, meta: &Metadata) -> io::Result<()> {
        self.append_data(&mut header(meta), name, io::empty())
    }

    fn file(&mut self, name: &str, _: &Path, meta: &Metadata, data: Source) -> io::Result<()> {
        self.append_data(&mut header(meta), name, data)
    }

    fn link(&mut self, name: &str, meta: &Metadata, target: &Path) -> io::Result<()> {
        // On Windows the tar crate writes the target's `\` as `/`, which other systems read.
        self.append_link(&mut header(meta), name, target)
    }
}

/// A tar header with `meta`'s type, mode, modified date and size; a date before 1970, which the
/// tar crate can't write, as 1970-01-01 00:00:00 UTC.
fn header(meta: &Metadata) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    if meta.modified().is_ok_and(|at| at < UNIX_EPOCH) {
        // `set_metadata` wraps such a date round to one far ahead, and on Windows a debug build
        // panics on it.
        header.set_metadata_in_mode(meta, tar::HeaderMode::Deterministic);
        header.set_mtime(0);
        // Deterministic gives every file 0o644 or 0o755.
        #[cfg(unix)]
        header.set_mode(std::os::unix::fs::MetadataExt::mode(meta));
    } else {
        header.set_metadata(meta);
    }
    header
}

/// The most bytes of files a 7z block takes, unless one file alone holds more.
const BLOCK: u64 = 64 << 20;

/// A 7z being written. Files go, in the walk's order, into shared blocks of up to [`BLOCK`]
/// bytes, which compress many small files far better than a block each; a file of `BLOCK` bytes
/// or more gets a block of its own. Folders, and files with no bytes, go in as they come, with no
/// block.
struct SevenZ<'a> {
    writer: ArchiveWriter<File>,
    /// The files waiting for the next block, and their bytes.
    entries: Vec<ArchiveEntry>,
    readers: Vec<SourceReader<Source<'a>>>,
    /// How many bytes they hold.
    size: u64,
}

impl SevenZ<'_> {
    /// Writes the files waiting into one block, if any are.
    fn write_block(&mut self) -> io::Result<()> {
        if self.entries.is_empty() {
            return Ok(());
        }
        // A dictionary no bigger than the block: setting up the default 8 MiB one for a small
        // block makes many small blocks many times slower to pack.
        let mut lzma2 = Lzma2Options::default();
        lzma2.set_dictionary_size(self.size.clamp(4096, 8 << 20) as u32);
        self.writer.set_content_methods(vec![lzma2.into()]);
        let (entries, readers) = (mem::take(&mut self.entries), mem::take(&mut self.readers));
        self.size = 0;
        self.writer
            .push_archive_entries(entries, readers)
            .map_err(io_error)?;
        Ok(())
    }
}

impl<'a> Archive<'a> for SevenZ<'a> {
    const FOLLOWS: bool = true;

    fn folder(&mut self, name: &str, path: &Path, _: &Metadata) -> io::Result<()> {
        // With attributes, as every file has: libarchive, which the Mac's Archive Utility and
        // Windows' Explorer read a 7z with, calls one where only some items have them damaged.
        let entry = ArchiveEntry::from_path(path, name.to_owned());
        (self.writer.push_archive_entry::<Source>(entry, None)).map_err(io_error)?;
        Ok(())
    }

    fn file(
        &mut self,
        name: &str,
        path: &Path,
        meta: &Metadata,
        mut data: Source<'a>,
    ) -> io::Result<()> {
        let entry = ArchiveEntry::from_path(path, name.to_owned());
        if meta.len() == 0 {
            (self.writer.push_archive_entry::<Source>(entry, None)).map_err(io_error)?;
            return Ok(());
        }
        if self.size + meta.len() > BLOCK {
            self.write_block()?;
        }
        // Opened again when its block is written, and closed at its end, so a block of thousands
        // of files never holds them all open.
        data.file = None;
        self.entries.push(entry);
        self.readers.push(SourceReader::new(data));
        self.size += meta.len();
        Ok(())
    }

    fn link(&mut self, _: &str, _: &Metadata, _: &Path) -> io::Result<()> {
        unreachable!("a 7z follows links")
    }
}

/// The `io::Error` under `error`, so it reads in spud's words; any other error as it is.
fn io_error(error: sevenz_rust2::Error) -> io::Error {
    match error {
        sevenz_rust2::Error::Io(e, _) => e,
        e => io::Error::other(e),
    }
}

#[cfg(test)]
mod tests;
