//! The archive formats spud reads, told apart by name, and a reader per
//! format for its table of contents and for the bytes of one item, or of many
//! in one pass through the archive. zip and 7z keep a table of their own; a
//! tar has none, so its whole stream is read; a lone compressed file holds one
//! file and is listed without unpacking it. Only zip and 7z encrypt; a zip
//! never its names.

use super::{
    Problem,
    toc::{Item, Link, Toc},
};
use sevenz_rust2::Password;
use std::{
    borrow::Cow,
    collections::HashSet,
    fs::File,
    io::{self, BufReader, Read},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use zip::result::ZipError;

/// An archive format spud can look inside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZ,
    /// A tar, plain or compressed as a whole.
    Tar(Packing),
    /// One compressed file, such as `notes.txt.gz`.
    Lone(Packing),
}

/// How a tar or a lone file is compressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Packing {
    Plain,
    Gzip,
    Xz,
    Zstd,
    Bzip2,
}

/// Name endings and their formats, the tar ones before the lone ones they end with.
pub(super) const ENDINGS: [(&str, Format); 16] = [
    (".tar", Format::Tar(Packing::Plain)),
    (".tar.gz", Format::Tar(Packing::Gzip)),
    (".tgz", Format::Tar(Packing::Gzip)),
    (".tar.xz", Format::Tar(Packing::Xz)),
    (".txz", Format::Tar(Packing::Xz)),
    (".tar.zst", Format::Tar(Packing::Zstd)),
    (".tzst", Format::Tar(Packing::Zstd)),
    (".tar.bz2", Format::Tar(Packing::Bzip2)),
    (".tbz2", Format::Tar(Packing::Bzip2)),
    (".tbz", Format::Tar(Packing::Bzip2)),
    (".zip", Format::Zip),
    (".7z", Format::SevenZ),
    (".gz", Format::Lone(Packing::Gzip)),
    (".xz", Format::Lone(Packing::Xz)),
    (".zst", Format::Lone(Packing::Zstd)),
    (".bz2", Format::Lone(Packing::Bzip2)),
];

/// The endings of the formats spud packs, in the order Tab steps through them.
const PACK_ENDINGS: [&str; 4] = [".zip", ".tar.gz", ".tar.zst", ".7z"];

impl Format {
    /// The format a file called `name` is in, told by its extension in any
    /// case; `None` for any other name, RAR and ISO among them.
    pub fn of(name: &str) -> Option<Format> {
        let name = name.to_lowercase();
        ENDINGS
            .iter()
            .find(|(ending, _)| name.ends_with(ending))
            .map(|&(_, format)| format)
    }
}

/// The ending of the format spud would pack a file called `name` in:
/// `.zip`, `.tar.gz`, `.tar.zst` or `.7z`, told in any case, with `.tgz` and
/// `.tzst` counting as tar.gz and tar.zst. `None` for any other name.
pub fn pack_ending(name: &str) -> Option<&'static str> {
    match Format::of(name)? {
        Format::Zip => Some(".zip"),
        Format::Tar(Packing::Gzip) => Some(".tar.gz"),
        Format::Tar(Packing::Zstd) => Some(".tar.zst"),
        Format::SevenZ => Some(".7z"),
        _ => None,
    }
}

/// `text` with its archive ending, any spud reads, swapped for the next pack
/// format's, or with `back` the one before: zip, tar.gz, tar.zst, 7z and
/// round again. With no archive ending, zip's (or with `back` 7z's) is added
/// after it: `x.rar` gives `x.rar.zip`.
pub fn with_pack_format(text: &str, back: bool) -> String {
    let at = PACK_ENDINGS
        .iter()
        .position(|&ending| Some(ending) == pack_ending(text));
    let next = match (at, back) {
        (Some(ix), false) => (ix + 1) % PACK_ENDINGS.len(),
        (Some(ix), true) => (ix + PACK_ENDINGS.len() - 1) % PACK_ENDINGS.len(),
        (None, false) => 0,
        (None, true) => PACK_ENDINGS.len() - 1,
    };
    format!("{}{}", super::stem(text), PACK_ENDINGS[next])
}

/// Reads the table of contents of the archive file at `path`, in `format`;
/// `shown` is the archive as spud shows it, which a [`Problem`] names. A 7z
/// whose names are encrypted is read with `password`.
///
/// Fails with the error opening `path` gave, or with a [`Problem`] if the
/// archive's contents can't be read or need a password.
pub(super) fn read(
    path: &Path,
    shown: &Path,
    format: Format,
    password: Option<&str>,
) -> io::Result<Toc> {
    let file = File::open(path)?;
    let unreadable = |e: &dyn std::fmt::Display| unreadable(shown, e);
    match format {
        Format::Zip => zip_toc(file).map_err(|e| unreadable(&e)),
        Format::SevenZ => seven_z_toc(path, password).map_err(|e| seven_z_problem(shown, e)),
        Format::Tar(packing) => unpacked(file, packing)
            .and_then(tar_toc)
            .map_err(|e| unreadable(&e)),
        Format::Lone(packing) => lone_toc(path, file, packing).map_err(|e| unreadable(&e)),
    }
}

/// Hands `each` the bytes of `item`, from the archive file at `path` in
/// `format`, decrypted with `password` if it is encrypted; `shown` is the
/// archive as spud shows it, which a [`Problem`] names. A 7z solid block is
/// unpacked from its start up to the item, and a tar up to the item.
///
/// Fails with a [`Problem`] if the archive can't be read, or the item needs a
/// password that wasn't given or isn't this one; errors `each` returns pass
/// through, except that its reads fail with a [`Problem`] too.
pub(super) fn read_item<T>(
    path: &Path,
    shown: &Path,
    format: Format,
    item: &Item,
    password: Option<&str>,
    each: impl FnOnce(&mut dyn Read) -> io::Result<T>,
) -> io::Result<T> {
    let (mut each, mut result) = (Some(each), None);
    self::each(
        path,
        shown,
        format,
        password,
        &HashSet::from([item.index]),
        |_, _, reader| {
            if let Some(each) = each.take() {
                result = Some(each(reader));
            }
            Ok(())
        },
    )?;
    result.unwrap_or_else(|| Err(io::ErrorKind::NotFound.into()))
}

/// Hands `each` the bytes of every item whose index is in `wanted`, in
/// archive order, from the archive file at `path` in `format`, decrypted with
/// `password` where encrypted; `shown` is the archive as spud shows it, which
/// a [`Problem`] names. For a tar link, `each` also gets the target its header
/// names; a zip or 7z link's target is its bytes. The archive is read
/// once: a tar or lone file as one stream, up to the last wanted item, and
/// each 7z block that holds a wanted item once, up to its last wanted item.
/// An index past the last record, as when the archive changed since its
/// table of contents was read, is passed over in a tar or 7z.
///
/// Fails as [`read_item`] does, at the first item that fails, having handed
/// over the items before it; errors `each` returns pass through and stop it.
/// A zip fails at an index past its last record.
pub(super) fn each(
    path: &Path,
    shown: &Path,
    format: Format,
    password: Option<&str>,
    wanted: &HashSet<usize>,
    mut each: impl FnMut(usize, Option<&Path>, &mut dyn Read) -> io::Result<()>,
) -> io::Result<()> {
    let file = File::open(path)?;
    let mut order: Vec<usize> = wanted.iter().copied().collect();
    order.sort_unstable();
    match format {
        Format::Zip => {
            let mut zip =
                zip::ZipArchive::new(BufReader::new(file)).map_err(|e| zip_problem(shown, e))?;
            for index in order {
                let entry = match password {
                    Some(password) => zip.by_index_decrypt(index, password.as_bytes()),
                    None => zip.by_index(index),
                }
                .map_err(|e| zip_problem(shown, e))?;
                let encrypted = entry.encrypted();
                each(
                    index,
                    None,
                    &mut Checked {
                        reader: entry,
                        shown,
                        encrypted,
                    },
                )?;
            }
            Ok(())
        }
        Format::SevenZ => {
            let password = password.map_or_else(Password::empty, Password::from);
            let mut file = BufReader::new(file);
            let archive = sevenz_rust2::Archive::read(&mut file, &password)
                .map_err(|e| seven_z_problem(shown, e))?;
            let blocks = &archive.stream_map.file_block_index;
            let mut next = 0;
            while let Some(&index) = order.get(next) {
                // Past the last record: the archive changed since its table of contents was read.
                let Some(&block) = blocks.get(index) else {
                    break;
                };
                let Some(block) = block else {
                    // An empty file has no bytes stored.
                    each(index, None, &mut io::empty())?;
                    next += 1;
                    continue;
                };
                // The decoder hands over every entry of the block in turn, from its first.
                let mut at = archive.stream_map.block_first_file_index[block];
                let mut result = Ok(());
                sevenz_rust2::BlockDecoder::new(1, block, &archive, &password, &mut file)
                    .for_each_entries(&mut |_, reader| {
                        let this = at;
                        at += 1;
                        if order.get(next) != Some(&this) {
                            return Ok(true);
                        }
                        next += 1;
                        let encrypted = archive.is_file_encrypted(this);
                        result = each(
                            this,
                            None,
                            &mut Checked {
                                reader,
                                shown,
                                encrypted,
                            },
                        );
                        Ok(result.is_ok()
                            && order
                                .get(next)
                                .is_some_and(|&i| blocks.get(i) == Some(&Some(block))))
                    })
                    .map_err(|e| seven_z_problem(shown, e))?;
                result?;
            }
            Ok(())
        }
        Format::Tar(packing) => {
            let stream = unpacked(file, packing).map_err(|e| unreadable(shown, &e))?;
            let mut tar = tar::Archive::new(stream);
            let mut next = 0;
            for (index, entry) in tar
                .entries()
                .map_err(|e| unreadable(shown, &e))?
                .enumerate()
            {
                let entry = entry.map_err(|e| unreadable(shown, &e))?;
                if order[next] != index {
                    continue;
                }
                next += 1;
                let kind = entry.header().entry_type();
                // Lossy, as the table of contents' names are, so a hard link's target is the
                // name its item is listed by.
                let link = (kind.is_symlink() || kind.is_hard_link())
                    .then(|| entry.link_name_bytes())
                    .flatten()
                    .map(|name| PathBuf::from(String::from_utf8_lossy(&name).into_owned()));
                let mut data = Checked {
                    reader: entry,
                    shown,
                    encrypted: false,
                };
                each(index, link.as_deref(), &mut data)?;
                if next == order.len() {
                    break;
                }
            }
            Ok(())
        }
        Format::Lone(packing) => {
            if wanted.contains(&0) {
                let stream = unpacked(file, packing).map_err(|e| unreadable(shown, &e))?;
                let mut data = Checked {
                    reader: stream,
                    shown,
                    encrypted: false,
                };
                each(0, None, &mut data)?;
            }
            Ok(())
        }
    }
}

/// Whether `password` is the password of the archive file at `path`, in
/// `format`; `shown` is the archive as spud shows it, which a [`Problem`]
/// names. An archive with nothing encrypted takes any password.
///
/// A zip's password is checked against the check value the zip stores for an
/// encrypted file: about 1 in 65,536 wrong passwords pass it for AES, 1 in 256
/// for the older ZipCrypto, and such a password fails with
/// [`Problem::WrongPassword`] once that file is read. A 7z keeps no check
/// value, so its password is checked by unpacking one encrypted file in full:
/// the smallest that starts a block, as any other is unpacked only after the
/// files before it in its block.
///
/// Fails with a [`Problem`] if the archive can't be read.
pub(super) fn opens(path: &Path, shown: &Path, format: Format, password: &str) -> io::Result<bool> {
    let file = BufReader::new(File::open(path)?);
    match format {
        Format::Zip => {
            let mut zip = zip::ZipArchive::new(file).map_err(|e| zip_problem(shown, e))?;
            let Some(index) =
                (0..zip.len()).find(|&i| zip.by_index_data(i).is_ok_and(|e| e.encrypted()))
            else {
                return Ok(true);
            };
            match zip.by_index_decrypt(index, password.as_bytes()) {
                Ok(_) => Ok(true),
                Err(ZipError::InvalidPassword) => Ok(false),
                Err(e) => Err(zip_problem(shown, e)),
            }
        }
        Format::SevenZ => {
            let wrong = |e: &sevenz_rust2::Error| {
                matches!(
                    e,
                    sevenz_rust2::Error::MaybeBadPassword(_)
                        | sevenz_rust2::Error::PasswordRequired
                )
            };
            let password = Password::from(password);
            let mut file = file;
            let archive = match sevenz_rust2::Archive::read(&mut file, &password) {
                Err(e) if wrong(&e) => return Ok(false),
                archive => archive.map_err(|e| seven_z_problem(shown, e))?,
            };
            let first = |block: usize| archive.stream_map.block_first_file_index[block];
            let Some(block) = (0..archive.blocks.len())
                .filter(|&block| archive.is_file_encrypted(first(block)))
                .min_by_key(|&block| archive.files[first(block)].size)
            else {
                return Ok(true);
            };
            match sevenz_rust2::BlockDecoder::new(1, block, &archive, &password, &mut file)
                .for_each_entries(&mut |_, reader| {
                    io::copy(reader, &mut io::sink())?;
                    Ok(false)
                }) {
                Ok(_) => Ok(true),
                Err(e) if wrong(&e) => Ok(false),
                Err(e) => Err(seven_z_problem(shown, e)),
            }
        }
        Format::Tar(_) | Format::Lone(_) => Ok(true),
    }
}

fn unreadable(shown: &Path, e: &dyn std::fmt::Display) -> io::Error {
    io::Error::other(Problem::Unreadable(shown.into(), e.to_string()))
}

fn zip_problem(shown: &Path, e: ZipError) -> io::Error {
    match e {
        ZipError::UnsupportedArchive(ZipError::PASSWORD_REQUIRED) => {
            io::Error::other(Problem::NeedsPassword(shown.into()))
        }
        ZipError::InvalidPassword => io::Error::other(Problem::WrongPassword(shown.into())),
        e => unreadable(shown, &e),
    }
}

fn seven_z_problem(shown: &Path, e: sevenz_rust2::Error) -> io::Error {
    match e {
        sevenz_rust2::Error::PasswordRequired => {
            io::Error::other(Problem::NeedsPassword(shown.into()))
        }
        // What the reader says when what it decrypted fails to unpack or fails its check.
        sevenz_rust2::Error::MaybeBadPassword(_) => {
            io::Error::other(Problem::WrongPassword(shown.into()))
        }
        sevenz_rust2::Error::BadSignature(_) => unreadable(shown, &crate::t!("archive-not-7z")),
        sevenz_rust2::Error::UnsupportedCompressionMethod(method) => {
            unreadable(shown, &crate::t!("archive-method", method = method))
        }
        sevenz_rust2::Error::Io(e, _) | sevenz_rust2::Error::FileOpen(e, _) => match e.kind() {
            io::ErrorKind::UnexpectedEof => unreadable(shown, &crate::t!("archive-cut-short")),
            _ => unreadable(shown, &crate::i18n::error_text(&e)),
        },
        // The rarer rest in the reader's own text, which is its Rust debug output.
        e => unreadable(shown, &e),
    }
}

/// An item's bytes, whose read errors say what they mean for the archive: in
/// an encrypted item a wrong password, as 7z's reader takes them too
/// (decrypting with the wrong key turns the bytes into ones that fail to
/// unpack or fail their check); in any other a broken archive.
struct Checked<'a, R> {
    reader: R,
    shown: &'a Path,
    encrypted: bool,
}

impl<R: Read> Read for Checked<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf).map_err(|e| match self.encrypted {
            true => io::Error::other(Problem::WrongPassword(self.shown.into())),
            false => unreadable(self.shown, &e),
        })
    }
}

/// The bytes of `file`, unpacked from `packing`.
fn unpacked(file: File, packing: Packing) -> io::Result<Box<dyn Read>> {
    let file = BufReader::new(file);
    Ok(match packing {
        Packing::Plain => Box::new(file),
        // Multi: pigz and others write a .gz as several members one after another.
        Packing::Gzip => Box::new(flate2::bufread::MultiGzDecoder::new(file)),
        Packing::Xz => Box::new(lzma_rust2::XzReader::new(file, true)),
        Packing::Zstd => Box::new(zstd::Decoder::with_buffer(file)?),
        // Multi, as with gzip: pbzip2 writes a stream per chunk, and `cat` joins .bz2 files.
        Packing::Bzip2 => Box::new(bzip2::bufread::MultiBzDecoder::new(file)),
    })
}

fn zip_toc(file: File) -> zip::result::ZipResult<Toc> {
    let archive = zip::ZipArchive::new(BufReader::new(file))?;
    let mut toc = Toc::new();
    for i in 0..archive.len() {
        let entry = archive.by_index_data(i)?;
        // A name not in the encoding its flag claims shows with stand-ins for the bad bytes.
        let name = entry.name().map_or_else(
            |_| String::from_utf8_lossy(entry.name_raw()).into_owned(),
            Cow::into_owned,
        );
        toc.add(
            &name,
            Item {
                is_dir: entry.is_dir(),
                size: entry.size(),
                size_known: true,
                modified: entry.last_modified().and_then(local_time),
                encrypted: entry.encrypted(),
                index: i,
                link: entry.is_symlink().then_some(Link::Symbolic),
                // Only a zip made on unix stores a mode; for the rest, zip makes one up from DOS
                // attributes, which would override the umask.
                mode: entry
                    .unix_mode()
                    .filter(|_| entry.system() == zip::System::Unix)
                    .map(|mode| mode & 0o7777),
            },
        );
    }
    Ok(toc)
}

/// A zip's modified time, which is in the local time of whoever made the zip;
/// taken as this computer's.
fn local_time(time: zip::DateTime) -> Option<SystemTime> {
    let civil = jiff::civil::DateTime::new(
        time.year() as i16,
        time.month() as i8,
        time.day() as i8,
        time.hour() as i8,
        time.minute() as i8,
        time.second() as i8,
        0,
    )
    .ok()?;
    let zoned = civil.to_zoned_datetime(jiff::tz::TimeZone::system()).ok()?;
    SystemTime::try_from(zoned).ok()
}

/// The table of contents of the 7z file at `path`, read with `password` only
/// if its names are encrypted.
fn seven_z_toc(path: &Path, password: Option<&str>) -> Result<Toc, sevenz_rust2::Error> {
    let read = |password: &Password| {
        sevenz_rust2::Archive::read(&mut BufReader::new(File::open(path)?), password)
    };
    let (archive, needs_password) = match (read(&Password::empty()), password) {
        (Err(sevenz_rust2::Error::PasswordRequired), Some(password)) => {
            (read(&password.into())?, true)
        }
        (archive, _) => (archive?, false),
    };
    let mut toc = Toc::new();
    toc.needs_password = needs_password;
    // An anti-item records a deletion, in an archive updated by adding to it.
    for (index, entry) in archive.files.iter().enumerate() {
        if entry.is_anti_item {
            continue;
        }
        // 7-Zip keeps a unix mode, its file type included, in the high 16 bits, flagged by 0x8000.
        let unix = (entry.has_windows_attributes && entry.windows_attributes & 0x8000 != 0)
            .then_some(entry.windows_attributes >> 16);
        toc.add(
            &entry.name,
            Item {
                is_dir: entry.is_directory,
                size: entry.size,
                size_known: true,
                modified: entry
                    .has_last_modified_date
                    .then(|| entry.last_modified_date.into()),
                encrypted: archive.is_file_encrypted(index),
                index,
                // S_IFMT and S_IFLNK.
                link: unix
                    .is_some_and(|mode| mode & 0o170000 == 0o120000)
                    .then_some(Link::Symbolic),
                mode: unix.map(|mode| mode & 0o7777),
            },
        );
    }
    Ok(toc)
}

fn tar_toc(stream: Box<dyn Read>) -> io::Result<Toc> {
    let mut toc = Toc::new();
    for (index, entry) in tar::Archive::new(stream).entries()?.enumerate() {
        let entry = entry?;
        let header = entry.header();
        let kind = header.entry_type();
        // Settings for the entries after it, not an entry itself.
        if kind.is_pax_global_extensions() {
            continue;
        }
        // Devices and FIFOs hold no bytes: as files they would extract empty, and made as what
        // they are, a device takes root and a FIFO hangs whatever opens it.
        if kind.is_character_special() || kind.is_block_special() || kind.is_fifo() {
            continue;
        }
        toc.add(
            &String::from_utf8_lossy(&entry.path_bytes()),
            Item {
                is_dir: kind.is_dir(),
                size: entry.size(),
                size_known: true,
                modified: header
                    .mtime()
                    .ok()
                    .and_then(|secs| SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(secs))),
                encrypted: false,
                index,
                link: match kind {
                    tar::EntryType::Symlink => Some(Link::Symbolic),
                    tar::EntryType::Link => Some(Link::Hard),
                    _ => None,
                },
                mode: header.mode().ok().map(|mode| mode & 0o7777),
            },
        );
    }
    Ok(toc)
}

/// The table of contents of the lone compressed file at `path`: the one file
/// in it, named as `path` without its last extension and dated as `path`. Its
/// size is known only where the format records it exactly: in xz's index, or
/// in a zstd frame that keeps its content size.
fn lone_toc(path: &Path, mut file: File, packing: Packing) -> io::Result<Toc> {
    // Only a gzip may record the original's date, and not always.
    let modified = file.metadata()?.modified().ok();
    let size = match packing {
        Packing::Xz => Some(lzma_rust2::xz_uncompressed_size(BufReader::new(file))?),
        Packing::Zstd => zstd_content_size(&mut file)?,
        // A gzip keeps the size only modulo 4 GiB and a bzip2 not at all, and unpacking a
        // 5 GB dump.sql.gz to fill one cell isn't worth minutes of waiting.
        Packing::Plain | Packing::Gzip | Packing::Bzip2 => None,
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut toc = Toc::new();
    toc.add(
        &name,
        Item {
            is_dir: false,
            size: size.unwrap_or(0),
            size_known: size.is_some(),
            modified,
            encrypted: false,
            index: 0,
            link: None,
            mode: None,
        },
    );
    Ok(toc)
}

/// The content size the first zstd frame in `file` records, if it does; `None`
/// when that frame is a skippable one, as pzstd writes before each frame.
// shortcut: reads only the first frame, so a .zst of several (files joined with cat) shows the
// first one's size; walk the frames if one turns up.
fn zstd_content_size(file: &mut File) -> io::Result<Option<u64>> {
    use zstd::zstd_safe::{MAGIC_SKIPPABLE_MASK, MAGIC_SKIPPABLE_START};
    // ZSTD_FRAMEHEADERSIZE_MAX: the longest a frame header can be.
    let mut header = Vec::with_capacity(18);
    file.take(18).read_to_end(&mut header)?;
    // zstd gives a skippable frame's content size as 0.
    let magic = header.first_chunk().map(|magic| u32::from_le_bytes(*magic));
    if magic.is_some_and(|magic| magic & MAGIC_SKIPPABLE_MASK == MAGIC_SKIPPABLE_START) {
        return Ok(None);
    }
    zstd::zstd_safe::get_frame_content_size(&header)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))
}
