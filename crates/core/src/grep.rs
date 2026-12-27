//! Searching the text of the files under a folder, as ripgrep does and with
//! its libraries. A walk on background threads reads each file line by line,
//! and the lines that match show while the rest are still being read.
//!
//! An [`Ask`] says what to look for and where: the text or regular
//! expression, the files its patterns name, and what to leave out, which is
//! the finder's [`Skip`].

use std::{
    fs::File,
    io::{self, Read},
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use grep_matcher::{LineTerminator, Matcher as _};
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::{
    BinaryDetection, Searcher, SearcherBuilder, Sink, SinkContext, SinkFinish, SinkMatch,
};
use ignore::{
    DirEntry, WalkState,
    overrides::{Override, OverrideBuilder},
};

use crate::find::{Skip, shown, walker};

/// How many lines around a match are kept, on each side.
pub const AROUND: u64 = 5;

/// The most bytes kept of one line: a minified file can be a single line of
/// megabytes.
const WIDEST: usize = 400;

/// How much of a line longer than [`WIDEST`] is kept before its first match.
const LEAD: usize = 100;

/// The longest line a search reads, with the lines kept before it. Each
/// thread holds the line it's reading whole, so a file with a longer one is
/// left out.
const LONGEST: usize = 128 << 20;

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// All lower case ignores case; a capital makes it exact about it.
    pub text: String,
    /// Whether `text` is a regular expression, in ripgrep's syntax, rather
    /// than plain text.
    pub regex: bool,
    /// Which files to read: patterns written as in a `.gitignore`, between
    /// commas, from the searched folder. Those with a `!` leave files out,
    /// whichever order they come in. What the others name is read even where
    /// `skip` leaves it out. All files when empty.
    pub files: String,
    pub skip: Skip,
}

/// What's wrong with an [`Ask`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrong {
    /// Why the regular expression can't be read, in English.
    Text(String),
    /// The pattern in [`Ask::files`] that isn't one.
    Files(String),
}

/// One line of a file, without its line break.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Counted from 1.
    pub number: u64,
    /// What was kept of it: a long line is cut around its first match, with
    /// `…` where it was cut.
    pub text: String,
    /// The byte ranges in `text` that match, ascending.
    pub lit: Vec<Range<usize>>,
}

/// The lines kept of a file: those that match, and the ones around them.
#[derive(Debug)]
struct Kept {
    path: PathBuf,
    shown: String,
    lines: Vec<Line>,
}

/// A line that matches.
#[derive(Debug, Clone)]
pub struct Hit {
    file: Arc<Kept>,
    /// Its place in the file's kept lines.
    at: usize,
}

impl Hit {
    /// The file's real, absolute path.
    pub fn path(&self) -> &Path {
        &self.file.path
    }

    /// The file's path below the searched folder, as [`crate::find::Row`]
    /// shows it.
    pub fn shown(&self) -> &str {
        &self.file.shown
    }

    pub fn line(&self) -> &Line {
        &self.file.lines[self.at]
    }

    /// Whether `other` is this very hit, of the same search.
    pub fn is(&self, other: &Hit) -> bool {
        Arc::ptr_eq(&self.file, &other.file) && self.at == other.at
    }

    /// The line with the ones around it, up to [`AROUND`] on each side, as
    /// they were when the file was read.
    pub fn around(&self) -> &[Line] {
        let lines = &self.file.lines;
        let number = self.line().number;
        let first = lines.partition_point(|line| line.number + AROUND < number);
        let end = lines.partition_point(|line| line.number <= number + AROUND);
        &lines[first..end]
    }
}

/// What a [`TextSearch`] has found so far.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The lines that match. Those of one file are together and in order;
    /// later news only adds rows after these.
    pub hits: Vec<Hit>,
    /// How many files they're in.
    pub files: usize,
    /// How many files were left out because they're only online, and reading
    /// one would download it.
    pub online_only: usize,
    /// Whether there are as many hits as were asked for, so the search
    /// stopped before reading everything.
    pub full: bool,
    pub searching: bool,
}

/// A search of the files under one folder, running from
/// [`TextSearch::start`] until it's done, stopped or dropped.
pub struct TextSearch {
    shared: Arc<Shared>,
}

struct Shared {
    found: Mutex<Found>,
    stop: AtomicBool,
}

impl Shared {
    // Nothing panics while holding it, so it's never poisoned.
    fn found(&self) -> MutexGuard<'_, Found> {
        self.found.lock().unwrap()
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

impl TextSearch {
    /// Starts reading the files under `root` on background threads, for at
    /// most `most` hits. `notify` is called from those threads whenever
    /// there's news in [`TextSearch::found`], and at the end; it can still be
    /// called briefly after the search is stopped.
    ///
    /// The walk is the finder's: see [`crate::find::Search::start`]. Links
    /// and anything that isn't a file aren't read, nor are files that are only
    /// online, can't be opened or hold a NUL byte, as nearly every binary
    /// format does. Text is read as UTF-8, or as UTF-16 where a byte-order
    /// mark says so.
    pub fn start(
        root: &Path,
        ask: &Ask,
        most: usize,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<TextSearch, Wrong> {
        let matcher = matcher(&ask.text, ask.regex).map_err(Wrong::Text)?;
        let named = named(root, &ask.files)?;
        let shared = Arc::new(Shared {
            found: Mutex::new(Found {
                searching: true,
                ..Found::default()
            }),
            stop: AtomicBool::new(false),
        });
        thread::spawn({
            let (root, skip, shared) = (root.to_path_buf(), ask.skip.clone(), shared.clone());
            move || {
                walker(&root, &skip, named).build_parallel().run(|| {
                    let mut searcher = searcher();
                    let (matcher, root) = (matcher.clone(), &root);
                    let (shared, notify) = (&shared, &notify);
                    Box::new(move |entry| {
                        if shared.stopped() {
                            return WalkState::Quit;
                        }
                        let Ok(entry) = entry else {
                            return WalkState::Continue;
                        };
                        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
                            return WalkState::Continue;
                        }
                        if online_only(&entry) {
                            shared.found().online_only += 1;
                            return WalkState::Continue;
                        }
                        let lines = read(entry.path(), &mut searcher, &matcher, most, shared);
                        if !lines.is_empty() {
                            let path = entry.into_path();
                            let below = path.strip_prefix(root).unwrap_or(&path);
                            let shown = shown(below, false);
                            add(shared, Kept { path, shown, lines }, most);
                            notify();
                        }
                        WalkState::Continue
                    })
                });
                shared.found().searching = false;
                notify();
            }
        });
        Ok(TextSearch { shared })
    }

    pub fn found(&self) -> Found {
        self.shared.found().clone()
    }

    /// Stops reading; what's found stays.
    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for TextSearch {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Adds the hits in `file` to what's found, stopping the search once there
/// are `most`.
fn add(shared: &Shared, file: Kept, most: usize) {
    let mut found = shared.found();
    if shared.stopped() {
        return;
    }
    let file = Arc::new(file);
    let hits = (0..file.lines.len())
        .filter(|&at| file.lines[at].matches())
        .map(|at| Hit {
            file: file.clone(),
            at,
        });
    let room = most - found.hits.len();
    found.hits.extend(hits.take(room));
    found.files += 1;
    if found.hits.len() == most {
        found.full = true;
        shared.stop.store(true, Ordering::Relaxed);
    }
}

/// The matcher for `text`; `Err` says in English what's wrong with it.
fn matcher(text: &str, regex: bool) -> Result<RegexMatcher, String> {
    RegexMatcherBuilder::new()
        .fixed_strings(!regex)
        .case_smart(true)
        // `^` and `$` match at each line's ends, before a Windows line break too.
        .multi_line(true)
        .crlf(true)
        .build(text)
        .map_err(|e| {
            // A syntax error comes with the pattern and a caret under the spot, on lines of their
            // own, before the line that says what it is.
            let said = e.to_string();
            let last = said.lines().last().unwrap_or_default();
            last.trim_start_matches("error: ").to_string()
        })
}

fn searcher() -> Searcher {
    SearcherBuilder::new()
        .line_terminator(LineTerminator::crlf())
        .binary_detection(BinaryDetection::quit(0))
        .before_context(AROUND as usize)
        .after_context(AROUND as usize)
        .heap_limit(Some(LONGEST))
        .build()
}

/// The files that `patterns` name, as [`Ask::files`] writes them.
fn named(root: &Path, patterns: &str) -> Result<Override, Wrong> {
    let patterns = || patterns.split(',').map(str::trim).filter(|p| !p.is_empty());
    let (out, only): (Vec<&str>, Vec<&str>) = patterns().partition(|p| p.starts_with('!'));
    let mut named = OverrideBuilder::new(root);
    let _ = named.case_insensitive(cfg!(any(windows, target_os = "macos")));
    // The last pattern that matches decides, so those that leave files out come last.
    for pattern in only.into_iter().chain(out) {
        let mut add = |line: &str| {
            named
                .add(line)
                .map(|_| ())
                .map_err(|_| Wrong::Files(pattern.to_string()))
        };
        add(pattern)?;
        // Naming a folder names what's in it. A `/` inside a pattern ties it to the searched
        // folder, which one naming a folder anywhere mustn't be.
        if !pattern.starts_with('!') {
            let folder = pattern.trim_end_matches('/');
            let anywhere = if folder.contains('/') { "" } else { "**/" };
            add(&format!("{anywhere}{folder}/**"))?;
        }
    }
    named
        .build()
        .map_err(|_| Wrong::Files(patterns().collect::<Vec<_>>().join(", ")))
}

/// The lines to keep of the file at `path`, with at most `most` that match;
/// none when it's binary, can't be read, or the search is stopped.
fn read(
    path: &Path,
    searcher: &mut Searcher,
    matcher: &RegexMatcher,
    most: usize,
    shared: &Shared,
) -> Vec<Line> {
    let Ok(file) = File::open(path) else {
        return Vec::new();
    };
    let mut keep = Keep {
        matcher,
        lines: Vec::new(),
        room: most,
        binary: false,
    };
    let read = searcher.search_reader(matcher, Stoppable { file, shared }, &mut keep);
    if read.is_err() || keep.binary {
        return Vec::new();
    }
    keep.lines
}

/// A file whose reading fails once the search is stopped, so that a big one
/// doesn't hold its thread.
struct Stoppable<'a> {
    file: File,
    shared: &'a Shared,
}

impl Read for Stoppable<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.shared.stopped() {
            return Err(io::Error::other("the search was stopped"));
        }
        self.file.read(buf)
    }
}

/// Keeps a file's lines as the searcher hands them over.
struct Keep<'a> {
    matcher: &'a RegexMatcher,
    lines: Vec<Line>,
    /// How many more matching lines to keep.
    room: usize,
    binary: bool,
}

impl Sink for Keep<'_> {
    type Error = io::Error;

    fn matched(&mut self, _: &Searcher, found: &SinkMatch<'_>) -> io::Result<bool> {
        let bytes = without_break(found.bytes());
        let mut lit = Vec::new();
        self.matcher
            .find_iter(bytes, |m| {
                lit.push(m.start()..m.end());
                // What's further on is cut off.
                m.end() < lit[0].start + WIDEST
            })
            .ok();
        self.lines
            .push(Line::new(found.line_number().unwrap_or(0), bytes, &lit));
        self.room -= 1;
        Ok(self.room > 0)
    }

    fn context(&mut self, _: &Searcher, around: &SinkContext<'_>) -> io::Result<bool> {
        let bytes = without_break(around.bytes());
        self.lines
            .push(Line::new(around.line_number().unwrap_or(0), bytes, &[]));
        Ok(true)
    }

    fn finish(&mut self, _: &Searcher, finish: &SinkFinish) -> io::Result<()> {
        self.binary = finish.binary_byte_offset().is_some();
        Ok(())
    }
}

fn without_break(line: &[u8]) -> &[u8] {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    line.strip_suffix(b"\r").unwrap_or(line)
}

impl Line {
    /// Line `number`, which matches at the byte ranges `lit`, or is there for
    /// the ones around it when there are none.
    fn new(number: u64, bytes: &[u8], lit: &[Range<usize>]) -> Line {
        let (mut start, mut end) = (0, bytes.len());
        if bytes.len() > WIDEST {
            let first = lit.first().map_or(0, |lit| lit.start);
            // From the start unless the match would be cut off there.
            if first > WIDEST - LEAD {
                start = char_start(bytes, first - LEAD);
            }
            end = char_start(bytes, (start + WIDEST).min(bytes.len()));
        }
        let mut line = Line {
            number,
            text: String::new(),
            lit: Vec::new(),
        };
        if start > 0 {
            line.text.push('…');
        }
        let mut at = start;
        for lit in lit {
            let (from, to) = (lit.start.clamp(at, end), lit.end.clamp(at, end));
            line.text
                .push_str(&String::from_utf8_lossy(&bytes[at..from]));
            let lit_from = line.text.len();
            line.text
                .push_str(&String::from_utf8_lossy(&bytes[from..to]));
            // Kept even when empty, as `^` matches: it says the line matches.
            line.lit.push(lit_from..line.text.len());
            at = to;
        }
        line.text
            .push_str(&String::from_utf8_lossy(&bytes[at..end]));
        if end < bytes.len() {
            line.text.push('…');
        }
        line
    }

    fn matches(&self) -> bool {
        !self.lit.is_empty()
    }

    /// The line as one row of a list shows it, with the ranges that match:
    /// without its indent, tabs as spaces, and starting shortly before the
    /// first match when that's far along.
    pub fn row(&self) -> (String, Vec<Range<usize>>) {
        const FAR: usize = 60;
        const BEFORE: usize = 20;
        let indent = self.text.len() - self.text.trim_start().len();
        let first = self.lit.first().map_or(indent, |lit| lit.start);
        let mut start = indent.min(first);
        let before = &self.text[start..first];
        let mut row = String::new();
        if before.chars().count() > FAR {
            let (kept, _) = before
                .char_indices()
                .rev()
                .nth(BEFORE - 1)
                .unwrap_or((0, ' '));
            start += kept;
            row.push('…');
        }
        let added = row.len();
        row.push_str(&self.text[start..].replace('\t', " "));
        let lit = (self.lit.iter())
            .map(|lit| lit.start - start + added..lit.end - start + added)
            .collect();
        (row, lit)
    }
}

/// The start of the UTF-8 char that `at` falls in, for text; no more than
/// three bytes back in anything else.
fn char_start(bytes: &[u8], at: usize) -> usize {
    (at.saturating_sub(3)..=at)
        .rev()
        .find(|&at| bytes.get(at).is_none_or(|byte| byte & 0xC0 != 0x80))
        .unwrap_or(at)
}

/// Whether the file is only online, as OneDrive and iCloud keep files they
/// made room by removing: reading it would download it.
fn online_only(entry: &DirEntry) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
        };
        const ONLINE: u32 = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        (entry.metadata()).is_ok_and(|meta| meta.file_attributes() & ONLINE != 0)
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt as _;
        // `SF_DATALESS` in <sys/stat.h>, which the libc crate doesn't have.
        const DATALESS: u32 = 0x4000_0000;
        (entry.metadata()).is_ok_and(|meta| meta.st_flags() & DATALESS != 0)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = entry;
        false
    }
}

#[cfg(test)]
mod tests;
