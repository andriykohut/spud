//! Extracting from archives, the [`Transfer::Extract`](crate::transfer::Transfer) side of
//! [`transfer::run`](crate::transfer::run). Every item is planned against the destination with
//! copy's clash rules before anything is written; then each archive is read once, in archive
//! order, writing the planned files, and links, folder modes and dates, and replacements come
//! last. What a source writes stays in its root, the folder it is extracted into: every name comes
//! from the table of contents, which leaves out names that reach outside it, and is joined only as
//! one item of its folder; links are made after every file, so no later entry writes through one,
//! and only those that lead inside the root.

use super::{
    Format, Problem, formats, inside, pass_mark, password, stem, toc,
    toc::{Item, Link, Toc, normalised},
};
use crate::{
    i18n::error_text,
    ops::{invalid_name, remove},
    t,
    transfer::{
        Clash, Conflict, Facts, Placed, Progress, Report, Settle, Swap, check_into,
        free_name_except, settle, swap_in,
    },
};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};

/// How much of a file is written between looks at pause and cancel.
const CHUNK: usize = 1 << 20;

/// The most of a zip or 7z link's bytes taken as where it leads: more than any system's longest
/// path.
const LINK_MAX: u64 = 4096;

/// Extracts each of `sources` to the matching path in `dests` and reports how it went, as
/// [`transfer::run`](crate::transfer::run) does for a copy: [`Report::placed`] has the outermost
/// items it put in place, [`Report::made`] the folders it made to hold them, and
/// [`Report::conflicts`] the items it left, stated from the table of contents. Follows the pause
/// and cancel requests in `progress`, whose `total` is the unpacked bytes known and `done` the
/// bytes written.
///
/// A source inside an archive is an item, and goes to its destination path. A source that is an
/// archive file is extracted whole into the folder its destination names: its one top-level item
/// straight in, several in a new folder named after it without its archive ending (see [`stem`]),
/// numbered when that name is taken; an empty one extracts nothing. Each of these fails alone: a
/// name this system can't store, an encrypted item whose password wasn't given, a link on
/// Windows, a link that leads outside the folder, and a hard link to a file not extracted with it.
/// The items of a whole archive whose names reach outside it are left out, and fail as one, the
/// archive, with their count.
pub(crate) fn extract(
    sources: &[PathBuf],
    dests: &[PathBuf],
    on_clash: Clash,
    for_good: bool,
    progress: &Progress,
) -> Report {
    let mut run = Run {
        on_clash,
        for_good,
        progress,
        archives: Vec::new(),
        ops: Vec::new(),
        roots: vec![None; sources.len()],
        troubled: vec![false; sources.len()],
        planned: HashMap::new(),
        done: 0,
        report: Report::default(),
    };
    for (source, (src, dst)) in sources.iter().zip(dests).enumerate() {
        if let Err(why) = run.plan(source, src, dst) {
            run.fail(source, src.clone(), why);
        }
    }
    let total = (run.ops.iter())
        .filter(|op| !op.item.is_dir && op.item.link.is_none())
        .fold(0u64, |total, op| total.saturating_add(op.item.size));
    progress.total.store(total, Relaxed);
    run.write(sources);
    run.report
}

/// An archive file the sources are in, read in one pass.
struct Archive {
    file: PathBuf,
    shown: PathBuf,
    format: Format,
    password: Option<String>,
}

/// Something to write: a file, a folder or a link.
struct Op {
    /// The source it comes from, by position.
    source: usize,
    /// It as spud shows it, inside its archive.
    shown: PathBuf,
    /// Its path from its archive's top, which a hard link to it names.
    path: String,
    /// Its archive, by position in [`Run::archives`].
    archive: usize,
    item: Item,
    /// Where it goes in the folder it is written in, which for an item in a replacement is that
    /// replacement's temporary folder.
    dest: PathBuf,
    /// Where it is written: `dest`, or a temporary name it takes `dest`'s place from at the end.
    at: PathBuf,
    /// The folder op it is in, when it is in a folder this run makes.
    parent: Option<usize>,
    /// The op that replaces an existing item and that it is part of: itself, or a folder it is in.
    swap: Option<usize>,
    /// For a link, where it leads, once read.
    target: Option<PathBuf>,
    state: State,
    /// For an op that replaces, whether writing something in it failed, so the item it was to
    /// replace stays.
    spoiled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Planned,
    Done,
    /// Failed, skipped, left as a conflict, or in a folder that failed.
    Dropped,
}

/// Where a folder of a source lands, while what's in it is planned.
#[derive(Clone)]
struct Place {
    /// Where what's in it is written.
    at: PathBuf,
    /// Its op, when this run makes it rather than merging into the folder there.
    op: Option<usize>,
    swap: Option<usize>,
}

struct Run<'a> {
    on_clash: Clash,
    for_good: bool,
    progress: &'a Progress,
    archives: Vec<Archive>,
    ops: Vec<Op>,
    /// The folder each source is extracted into, which nothing it writes leaves; `None` for a
    /// source that failed before it was planned.
    roots: Vec<Option<PathBuf>>,
    /// Whether each source left something behind: a failure, a conflict or a skip.
    troubled: Vec<bool>,
    /// Every path an op goes to or is written at, which a free name passes over; for a folder this
    /// run makes, where its contents go, so another source's folder of that path merges into it.
    planned: HashMap<PathBuf, Option<Place>>,
    /// Bytes written so far.
    done: u64,
    report: Report,
}

impl Run<'_> {
    /// Plans extracting `src` to `dst`; `Err` says why none of it can be.
    fn plan(&mut self, source: usize, src: &Path, dst: &Path) -> Result<(), String> {
        let text = |e: io::Error| error_text(&e);
        let at = inside(src, false, None).map_err(text)?;
        let toc = toc(&at.file, &at.shown).map_err(text)?;
        let archive = match self.archives.iter().position(|a| a.file == at.file) {
            Some(archive) => archive,
            None => {
                self.archives.push(Archive {
                    format: super::format(&at.file).map_err(text)?,
                    password: password(&at.shown),
                    file: at.file,
                    shown: at.shown.clone(),
                });
                self.archives.len() - 1
            }
        };
        let root = match at.inner.is_empty() {
            true => dst,
            false => dst.parent().unwrap_or(dst),
        };
        check_into(root)?;
        self.roots[source] = Some(root.to_path_buf());
        if !at.inner.is_empty() {
            let item = *toc
                .item(&at.inner)
                .ok_or_else(|| text(io::ErrorKind::NotFound.into()))?;
            let name = dst.file_name().unwrap_or_default().to_string_lossy();
            if let Some(why) = invalid_name(&name) {
                return Err(why);
            }
            self.plan_tree(
                source,
                archive,
                &toc,
                &at.inner,
                item,
                src,
                dst.to_path_buf(),
            );
            return Ok(());
        }
        let tops: Vec<(&str, &Item)> = toc.folder("").into_iter().flatten().collect();
        match tops.as_slice() {
            [] => {}
            [(name, item)] => {
                let dest = child(dst, name)?;
                self.plan_tree(source, archive, &toc, name, **item, &src.join(name), dest);
            }
            _ => {
                let name = at.shown.file_name().unwrap_or_default().to_string_lossy();
                let dest = self.free(&child(dst, stem(&name))?, true);
                self.plan_tree(source, archive, &toc, "", Item::FOLDER, src, dest);
            }
        }
        if toc.left_out > 0 {
            let why = t!("extract-unsafe-names", count = toc.left_out);
            self.fail(source, src.to_path_buf(), why);
        }
        Ok(())
    }

    /// Plans `item`, at `path` from the top of archive `archive` and shown as `shown`, going to
    /// `dest`, along with everything in it when it is a folder.
    #[expect(
        clippy::too_many_arguments,
        reason = "one per part of where an item comes from"
    )]
    fn plan_tree(
        &mut self,
        source: usize,
        archive: usize,
        toc: &Toc,
        path: &str,
        item: Item,
        shown: &Path,
        dest: PathBuf,
    ) {
        let place = Place {
            at: dest,
            op: None,
            swap: None,
        };
        let top = self.decide(
            source,
            archive,
            path.to_owned(),
            item,
            shown.to_path_buf(),
            place,
        );
        let Some(top) = top.filter(|_| item.is_dir) else {
            return;
        };
        let mut folders = HashMap::from([(String::new(), top)]);
        for (rel, item) in toc.under(path).unwrap_or_default() {
            let (parent, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
            // Not there when its folder isn't written.
            let Some(folder) = folders.get(parent) else {
                continue;
            };
            let shown = shown.join(&rel);
            let place = match child(&folder.at, name) {
                Ok(at) => Place {
                    at,
                    ..folder.clone()
                },
                Err(why) => {
                    self.fail(source, shown, why);
                    continue;
                }
            };
            let path = match path {
                "" => rel.clone(),
                path => format!("{path}/{rel}"),
            };
            if let Some(place) = self.decide(source, archive, path, item, shown, place)
                && item.is_dir
            {
                folders.insert(rel, place);
            }
        }
    }

    /// Settles where `item` goes, `place` being where it would be written and the folder op it is
    /// in, and plans writing it there; where it lands, or `None` when it isn't written. A folder
    /// merges into one another source of this run makes at its path, as into one already there.
    fn decide(
        &mut self,
        source: usize,
        archive: usize,
        path: String,
        item: Item,
        shown: PathBuf,
        place: Place,
    ) -> Option<Place> {
        let Place {
            at: mut dest,
            op: parent,
            mut swap,
        } = place;
        let archive_at = &self.archives[archive];
        if item.encrypted && archive_at.password.is_none() {
            let problem = Problem::NeedsPassword(archive_at.shown.clone());
            self.fail(source, shown, error_text(&io::Error::other(problem)));
            return None;
        }
        if item.is_dir
            && let Some(Some(folder)) = self.planned.get(&dest)
        {
            return Some(folder.clone());
        }
        let mut at = dest.clone();
        if let Ok(meta) = dest.symlink_metadata() {
            if item.is_dir && meta.is_dir() {
                return Some(Place {
                    at: dest,
                    op: None,
                    swap,
                });
            }
            match settle(self.on_clash, &facts(&item), &dest) {
                Settle::Ask => {
                    self.conflict(source, shown, dest, facts(&item), Facts::from(&meta), false);
                    return None;
                }
                Settle::Skip => {
                    self.troubled[source] = true;
                    return None;
                }
                Settle::Replace => {
                    at = self.temporary(&dest, item.is_dir);
                    swap = Some(self.ops.len());
                }
                Settle::KeepBoth => {
                    dest = self.free(&dest, item.is_dir);
                    at = dest.clone();
                }
            }
        }
        self.ops.push(Op {
            source,
            shown,
            path,
            archive,
            item,
            dest: dest.clone(),
            at: at.clone(),
            parent,
            swap,
            target: None,
            state: State::Planned,
            spoiled: false,
        });
        let place = Place {
            at,
            op: Some(self.ops.len() - 1),
            swap,
        };
        self.planned
            .insert(dest, item.is_dir.then(|| place.clone()));
        Some(place)
    }

    /// Writes what was planned and finishes the report.
    fn write(&mut self, sources: &[PathBuf]) {
        let planned: HashSet<usize> = self.ops.iter().map(|op| op.source).collect();
        for (source, src) in sources.iter().enumerate() {
            let Some(root) = self.roots[source]
                .clone()
                .filter(|_| planned.contains(&source))
            else {
                continue;
            };
            let missing: Vec<PathBuf> = (root.ancestors())
                .take_while(|a| !a.as_os_str().is_empty() && a.symlink_metadata().is_err())
                .map(Path::to_path_buf)
                .collect();
            match fs::create_dir_all(&root) {
                Ok(()) => self.report.made.extend(missing.into_iter().rev()),
                Err(e) => {
                    for op in self.ops.iter_mut().filter(|op| op.source == source) {
                        op.state = State::Dropped;
                    }
                    self.fail(source, src.clone(), error_text(&e));
                }
            }
        }
        for op in 0..self.ops.len() {
            let o = &self.ops[op];
            if o.state != State::Planned {
                continue;
            }
            // Its folder failed, which is reported, perhaps for another source.
            if o.parent
                .is_some_and(|p| self.ops[p].state == State::Dropped)
            {
                self.troubled[o.source] = true;
                self.ops[op].state = State::Dropped;
                continue;
            }
            if !o.item.is_dir {
                continue;
            }
            match fs::create_dir(&o.at) {
                Ok(()) => self.landed(op),
                // Another spelling of a folder this run made, on a drive that ignores case.
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && o.at == o.dest
                        && is_dir(&o.at) =>
                {
                    self.landed(op)
                }
                Err(e) => self.fail_op(op, error_text(&e), true),
            }
        }
        let mut buf = vec![0; CHUNK];
        let mut written = HashMap::new();
        for archive in 0..self.archives.len() {
            if self.progress.cancelled.load(Relaxed) {
                break;
            }
            self.pass(archive, &mut buf, &mut written);
        }
        let cancelled = self.progress.cancelled.load(Relaxed);
        if !cancelled {
            self.links(&written);
            #[cfg(unix)]
            self.folders();
        }
        self.swaps(cancelled);
        for op in 0..self.ops.len() {
            if self.ops[op].state == State::Planned {
                self.troubled[self.ops[op].source] = true;
            }
        }
        self.report.finished = (sources.iter().enumerate())
            .filter(|&(source, _)| !self.troubled[source])
            .map(|(_, src)| src.clone())
            .collect();
        self.report.cancelled = cancelled;
    }

    /// Reads archive `archive` once, writing its planned files and keeping where its links lead.
    /// An item it can't read fails, and so does every one after it, except in a zip, whose items
    /// read apart; so does an item the archive no longer holds.
    fn pass(
        &mut self,
        archive: usize,
        buf: &mut [u8],
        written: &mut HashMap<(usize, String), PathBuf>,
    ) {
        let a = &self.archives[archive];
        let (file, shown, format, password) = (
            a.file.clone(),
            a.shown.clone(),
            a.format,
            a.password.clone(),
        );
        let by_index: HashMap<usize, usize> = (self.ops.iter().enumerate())
            .filter(|(_, op)| op.archive == archive && op.state == State::Planned)
            .filter(|(_, op)| !op.item.is_dir)
            .map(|(i, op)| (op.item.index, i))
            .collect();
        let mut wanted: HashSet<usize> = by_index.keys().copied().collect();
        while !wanted.is_empty() {
            let (mut current, mut finished) = (None, Vec::new());
            let read = formats::each(
                &file,
                &shown,
                format,
                password.as_deref(),
                &wanted,
                |index, link, data| {
                    current = Some(index);
                    self.take(by_index[&index], link, data, buf, written)?;
                    finished.push(index);
                    Ok(())
                },
            );
            if self.progress.cancelled.load(Relaxed) {
                return;
            }
            for index in &finished {
                wanted.remove(index);
            }
            let (mut failing, e): (Vec<usize>, _) = match read {
                // The archive changed since it was planned, and lacks what it didn't hand over.
                Ok(()) => {
                    let gone = Problem::Unreadable(shown.clone(), t!("archive-cut-short"));
                    (wanted.iter().copied().collect(), io::Error::other(gone))
                }
                // The one being read, or else the next one, which failed before it was handed over.
                Err(e) if format == Format::Zip => {
                    let failed = (current.filter(|i| finished.last() != Some(i)))
                        .or_else(|| wanted.iter().min().copied());
                    (failed.into_iter().collect(), e)
                }
                Err(e) => (wanted.iter().copied().collect(), e),
            };
            failing.sort_unstable();
            let why = error_text(&e);
            for index in failing {
                wanted.remove(&index);
                self.fail_op(by_index[&index], why.clone(), true);
            }
        }
    }

    /// Writes the file `op` from `data`, or keeps where the link `op` leads: `link` for a tar's,
    /// `data` for a zip's or 7z's. A file it can't write fails alone. Fails only with the error
    /// reading `data` gave, or with `Interrupted` once cancelled, having removed the file.
    fn take(
        &mut self,
        op: usize,
        link: Option<&Path>,
        data: &mut dyn Read,
        buf: &mut [u8],
        written: &mut HashMap<(usize, String), PathBuf>,
    ) -> io::Result<()> {
        if self.ops[op].item.link.is_some() {
            let target = match link {
                Some(link) => link.to_path_buf(),
                None => {
                    let mut bytes = Vec::new();
                    data.take(LINK_MAX).read_to_end(&mut bytes)?;
                    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
                }
            };
            self.ops[op].target = Some(target);
            return Ok(());
        }
        if let Ok(mut current) = self.progress.current.lock() {
            let name = self.ops[op].shown.file_name().unwrap_or_default();
            *current = name.to_string_lossy().into_owned();
        }
        let Some(mut file) = self.create(op) else {
            return Ok(());
        };
        let at = self.ops[op].at.clone();
        let stop = |file: File| {
            drop(file);
            let _ = fs::remove_file(&at);
        };
        loop {
            if !self.progress.proceed() {
                stop(file);
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = match data.read(buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) => {
                    stop(file);
                    return Err(e);
                }
            };
            if let Err(e) = file.write_all(&buf[..n]) {
                stop(file);
                self.fail_op(op, error_text(&e), true);
                return Ok(());
            }
            self.done += n as u64;
            self.progress.done.store(self.done, Relaxed);
        }
        let o = &self.ops[op];
        pass_mark(&self.archives[o.archive].file, &o.at);
        // Only takes bits off what it was created with, which the umask already took off.
        #[cfg(unix)]
        if let Some(mode) = o.item.mode
            && let Ok(meta) = file.metadata()
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = mode & meta.permissions().mode() & 0o777;
            let _ = file.set_permissions(fs::Permissions::from_mode(mode));
        }
        // Last, as writing the mark changes the date on Windows.
        if let Some(modified) = o.item.modified {
            let _ = file.set_modified(modified);
        }
        written.insert((o.archive, o.path.clone()), o.at.clone());
        self.landed(op);
        Ok(())
    }

    /// Creates the file `op` is written to, on unix with the mode the archive records and its
    /// owner's write bit, less what the umask takes off; `None` when it isn't written. A
    /// destination taken since planning, by another item this run wrote there or by another
    /// spelling of its name on a drive that ignores case, is settled as a clash, never written
    /// over.
    fn create(&mut self, op: usize) -> Option<File> {
        loop {
            let o = &self.ops[op];
            let mut options = File::options();
            options.write(true).create_new(true);
            // The system applies the umask to a mode given at creation; reading the umask would
            // take changing it, for every thread. Writable by its owner until it is marked, as
            // macOS takes that to set the mark; `take` then gives it the mode recorded.
            #[cfg(unix)]
            if let Some(mode) = o.item.mode {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(mode & 0o777 | 0o200);
            }
            match options.open(&o.at) {
                Ok(file) => return Some(file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && o.at == o.dest => {
                    if !self.clash(op) {
                        return None;
                    }
                }
                Err(e) => {
                    self.fail_op(op, error_text(&e), true);
                    return None;
                }
            }
        }
    }

    /// Settles the file `op`, whose destination turned out taken when it came to be written, as
    /// planning settles one taken then; false when it is left unwritten.
    fn clash(&mut self, op: usize) -> bool {
        let o = &mut self.ops[op];
        let existing = match o.dest.symlink_metadata() {
            Ok(meta) => Facts::from(&meta),
            Err(e) => {
                self.fail_op(op, error_text(&e), true);
                return false;
            }
        };
        match settle(self.on_clash, &facts(&o.item), &o.dest) {
            Settle::Ask => {
                o.state = State::Dropped;
                let (source, shown, dest, new) =
                    (o.source, o.shown.clone(), o.dest.clone(), facts(&o.item));
                self.conflict(source, shown, dest, new, existing, false);
                false
            }
            Settle::Skip => {
                o.state = State::Dropped;
                self.troubled[o.source] = true;
                false
            }
            Settle::Replace => {
                let dest = o.dest.clone();
                self.ops[op].at = self.temporary(&dest, false);
                self.ops[op].swap = Some(op);
                true
            }
            Settle::KeepBoth => {
                let dest = o.dest.clone();
                let dest = self.free(&dest, false);
                self.ops[op].at = dest.clone();
                self.ops[op].dest = dest;
                true
            }
        }
    }

    /// Makes the links planned, now that every file is in.
    fn links(&mut self, written: &HashMap<(usize, String), PathBuf>) {
        for op in 0..self.ops.len() {
            let o = &self.ops[op];
            let (State::Planned, Some(link), Some(target)) = (o.state, o.item.link, &o.target)
            else {
                continue;
            };
            let made = match link {
                Link::Symbolic => match &self.roots[o.source] {
                    Some(root) => symlink(root, &o.at, target),
                    None => Err(t!("extract-link-outside")),
                },
                Link::Hard => {
                    let path = normalised(&target.to_string_lossy()).map(|parts| parts.join("/"));
                    match path.and_then(|path| written.get(&(o.archive, path))) {
                        Some(file) => hard_link(file, &o.at),
                        None => Err(t!("extract-hard-link-missing")),
                    }
                }
            };
            match made {
                Ok(()) => self.landed(op),
                Err(why) => self.fail_op(op, why, false),
            }
        }
    }

    /// Gives the folders this run made the dates the archive records, and the modes less what the
    /// umask takes off, each folder after the folders in it.
    #[cfg(unix)]
    fn folders(&self) {
        use std::os::unix::fs::PermissionsExt;
        let made = (self.ops.iter().rev()).filter(|op| op.item.is_dir && op.state == State::Done);
        for op in made {
            if let Some(modified) = op.item.modified
                && let Ok(folder) = File::open(&op.at)
            {
                let _ = folder.set_modified(modified);
            }
            // `fs::create_dir` asks for every bit (0o777), so the folder has all the umask leaves;
            // reading the umask itself would take changing it, for every thread.
            if let Some(mode) = op.item.mode
                && let Ok(made_with) = fs::metadata(&op.at).map(|m| m.permissions().mode())
            {
                let mode = fs::Permissions::from_mode(mode & made_with & 0o777);
                let _ = fs::set_permissions(&op.at, mode);
            }
        }
    }

    /// Puts each replacement in place of the item it replaces, the innermost first. One with a
    /// failure inside, or every one once cancelled, is removed instead, and the item stays.
    fn swaps(&mut self, cancelled: bool) {
        for op in (0..self.ops.len()).rev() {
            let o = &self.ops[op];
            if o.swap != Some(op) || o.state != State::Done {
                continue;
            }
            let (source, shown, at, dest) =
                (o.source, o.shown.clone(), o.at.clone(), o.dest.clone());
            if cancelled || o.spoiled {
                let _ = remove(&at);
                self.troubled[source] = true;
                continue;
            }
            let (parent, new) = (o.parent, facts(&o.item));
            match swap_in(&at, &dest, self.for_good, || {
                let _ = remove(&at);
            }) {
                Ok(binned) if parent.is_none() => self.report.placed.push(Placed {
                    source: shown,
                    dest,
                    replaced: binned,
                }),
                Ok(_) => {}
                Err(Swap::NoBin) => match dest.symlink_metadata() {
                    Ok(meta) => self.conflict(source, shown, dest, new, Facts::from(&meta), true),
                    Err(e) => self.fail_op(op, error_text(&e), false),
                },
                Err(Swap::Failed(why)) => self.fail_op(op, why, false),
            }
        }
    }

    /// `path`, or the first free name [`free_name`](crate::transfer::free_name) numbers after it,
    /// passing over the paths this run plans; planned from then on.
    fn free(&mut self, path: &Path, is_dir: bool) -> PathBuf {
        let free = free_name_except(path, is_dir, |p| self.planned.contains_key(p));
        self.planned.insert(free.clone(), None);
        free
    }

    /// A free name next to `dest` for its replacement to be written under until it takes `dest`'s
    /// place.
    fn temporary(&mut self, dest: &Path, is_dir: bool) -> PathBuf {
        let name = dest.file_name().unwrap_or_default().to_string_lossy();
        self.free(&dest.with_file_name(format!("{name}.spud-tmp")), is_dir)
    }

    /// Notes `op` as written, and as put in place unless it is in a folder this run made or is
    /// yet to take an existing item's place.
    fn landed(&mut self, op: usize) {
        let o = &mut self.ops[op];
        o.state = State::Done;
        if o.parent.is_none() && o.swap != Some(op) {
            self.report.placed.push(Placed {
                source: o.shown.clone(),
                dest: o.dest.clone(),
                replaced: false,
            });
        }
    }

    /// Leaves `op` unwritten, failed for `why`. A failure while writing it `spoils` the
    /// replacement it is part of, so the item that was to be replaced stays.
    fn fail_op(&mut self, op: usize, why: String, spoils: bool) {
        let o = &mut self.ops[op];
        o.state = State::Dropped;
        let (source, shown, swap, parent) = (o.source, o.shown.clone(), o.swap, o.parent);
        if spoils {
            // A file that turned out to replace another inside a replacement has a swap of its own.
            let outer = parent.and_then(|parent| self.ops[parent].swap);
            for swap in [swap, outer].into_iter().flatten() {
                self.ops[swap].spoiled = true;
            }
        }
        self.fail(source, shown, why);
    }

    fn fail(&mut self, source: usize, shown: PathBuf, why: String) {
        self.report.failed.push((shown, why));
        self.troubled[source] = true;
    }

    fn conflict(
        &mut self,
        source: usize,
        shown: PathBuf,
        dest: PathBuf,
        new: Facts,
        existing: Facts,
        no_bin: bool,
    ) {
        self.report.conflicts.push(Conflict {
            source: shown,
            dest,
            new,
            existing,
            no_bin,
        });
        self.troubled[source] = true;
    }
}

/// `folder/name`, or why an item called `name` can't be written in `folder`.
fn child(folder: &Path, name: &str) -> Result<PathBuf, String> {
    if let Some(why) = invalid_name(name) {
        return Err(why);
    }
    let path = folder.join(name);
    // The check above refuses every name that leads out of the folder; this keeps each write in
    // it whatever a name holds.
    if path.parent() != Some(folder) || path.file_name() != Some(OsStr::new(name)) {
        return Err(t!("name-reserved", name = name));
    }
    Ok(path)
}

fn facts(item: &Item) -> Facts {
    Facts {
        is_dir: item.is_dir,
        size: item.size,
        modified: item.modified,
    }
}

fn is_dir(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// Makes `at` a symbolic link to `target` if following it leads inside `root`, whatever links it
/// passes through: its `..` steps may only come first, so each leaves one of the folders this run
/// wrote or merged into, which are real folders, not links; an absolute target never leads inside.
#[cfg(unix)]
fn symlink(root: &Path, at: &Path, target: &Path) -> Result<(), String> {
    use std::path::Component;
    let mut place = at.parent().unwrap_or(at).to_path_buf();
    let mut down = false;
    for part in target.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir if !down => {
                place.pop();
            }
            Component::Normal(_) => down = true,
            _ => return Err(t!("extract-link-outside")),
        }
    }
    if !place.starts_with(root) {
        return Err(t!("extract-link-outside"));
    }
    std::os::unix::fs::symlink(target, at).map_err(|e| error_text(&e))
}

/// Making a symbolic link on Windows takes admin rights or developer mode.
#[cfg(windows)]
fn symlink(_: &Path, _: &Path, _: &Path) -> Result<(), String> {
    Err(t!("extract-link-windows"))
}

/// Makes `at` a hard link to `file`, or where the drive has no hard links a copy of it with its
/// mark, mode and modified date; never writes over a file already at `at`.
fn hard_link(file: &Path, at: &Path) -> Result<(), String> {
    match fs::hard_link(file, at) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(error_text(&e)),
        Err(_) => copy_new(file, at).map_err(|e| error_text(&e)),
    }
}

fn copy_new(file: &Path, at: &Path) -> io::Result<()> {
    let mut from = File::open(file)?;
    let mut to = File::create_new(at)?;
    io::copy(&mut from, &mut to)?;
    pass_mark(file, at);
    let meta = from.metadata()?;
    let _ = to.set_permissions(meta.permissions());
    // Last, as writing the mark changes the date on Windows.
    if let Ok(modified) = meta.modified() {
        let _ = to.set_modified(modified);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
