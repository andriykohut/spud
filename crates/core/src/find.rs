//! Finding files and folders by name anywhere under a folder, as fzf does.
//! A walk on background threads hands every path below the folder to a
//! matcher that ranks them against what's typed on threads of its own, so
//! the best matches show while the walk is still going. A [`LiveSearch`]
//! drives them from another thread still, so typing never waits on either.
//!
//! What a search leaves out is a [`Skip`]: what `.gitignore` files skip, a
//! list of gitignore-style lines, and hidden items.

use std::{
    path::{MAIN_SEPARATOR, Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use ignore::{
    WalkBuilder, WalkState,
    gitignore::{Gitignore, GitignoreBuilder},
};
use nucleo::{
    Config, Matcher, Nucleo, Utf32String,
    pattern::{CaseMatching, Normalization},
};
use unicode_normalization::{UnicodeNormalization as _, is_nfc};

/// How long a [`LiveSearch`] waits between looks at what's been found and
/// matched; a typed query is taken up at once.
const PACE: Duration = Duration::from_millis(16);

/// What a search leaves out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skip {
    /// What `.gitignore` files skip, as git reads them.
    pub gitignore: bool,
    /// Items hidden as the panes hide them ([`crate::is_hidden`]).
    pub hidden: bool,
    /// Lines written as in a `.gitignore`, read from the searched folder.
    pub patterns: Vec<String>,
}

impl Skip {
    /// Leaves nothing out.
    pub fn nothing() -> Skip {
        Skip {
            gitignore: false,
            hidden: false,
            patterns: Vec::new(),
        }
    }
}

/// One match, as drawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The item's real, absolute path.
    pub path: PathBuf,
    /// Its path below the searched folder, with the OS's separators; a
    /// folder's ends in one. Names that aren't Unicode are shown lossily,
    /// and a letter spelled as a base and a mark (as Macs write names) as
    /// the one char it looks like.
    pub shown: String,
    /// A symlink to a folder counts as a folder.
    pub is_dir: bool,
    /// The positions in `shown`, in chars, that the query matched, ascending.
    pub lit: Vec<usize>,
}

/// One item the walk found. Only its path below the searched folder is
/// kept, since a walk can find millions; a row builds the rest.
struct Found {
    below: Box<Path>,
    is_dir: bool,
}

/// A search under one folder, running from [`Search::start`] until it's
/// dropped.
pub struct Search {
    root: PathBuf,
    /// Taken only when the search is dropped.
    nucleo: Option<Nucleo<Found>>,
    matcher: Matcher,
    query: String,
    /// Whether the matcher was still at work at the last [`Search::tick`].
    running: bool,
    /// Whether the walk was still going at the last [`Search::tick`].
    looking: bool,
    walking: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Search {
    /// Starts walking `root` on background threads, leaving out what `skip`
    /// says; nothing here touches the drive, which may be slow to answer.
    /// `notify` is called, from those threads, whenever there's news for
    /// [`Search::tick`]: as items are found, as matching finishes and when
    /// the walk ends. It mustn't block, since the matcher calls it holding a
    /// lock [`Search::tick`] may wait on, and it can still be called briefly
    /// after the search is dropped. A folder that can't be read, `root`
    /// included, is skipped without a word. Symlinked folders are listed but
    /// not followed, and the walk stays on `root`'s drive; on a Mac it leaves
    /// out `/System/Volumes/Data`, whose folders `/` shows, unless it starts
    /// inside it.
    pub fn start(root: &Path, skip: &Skip, notify: Arc<dyn Fn() + Send + Sync>) -> Search {
        let mut config = Config::DEFAULT;
        config.set_match_paths();
        let nucleo = Nucleo::new(config.clone(), notify.clone(), None, 1);
        let injector = nucleo.injector();
        let walking = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        thread::spawn({
            let (root, skip) = (root.to_path_buf(), skip.clone());
            let (walking, stop) = (walking.clone(), stop.clone());
            move || {
                walker(&root, &skip).build_parallel().run(|| {
                    let (injector, stop, root) = (injector.clone(), stop.clone(), root.clone());
                    Box::new(move |entry| {
                        if stop.load(Ordering::Relaxed) {
                            return WalkState::Quit;
                        }
                        let Ok(entry) = entry else {
                            return WalkState::Continue;
                        };
                        if entry.depth() == 0 {
                            return WalkState::Continue;
                        }
                        let (symlink, kind) = (entry.path_is_symlink(), entry.file_type());
                        let path = entry.into_path();
                        let is_dir = if symlink {
                            path.is_dir()
                        } else {
                            kind.is_some_and(|kind| kind.is_dir())
                        };
                        let below = path.strip_prefix(&root).unwrap_or(&path).into();
                        injector.push(Found { below, is_dir }, |found, columns| {
                            let shown = shown(&found.below, found.is_dir);
                            // fzf's syntax gives `\` meanings of its own, so a `/` typed on
                            // Windows is matched against a copy with `/`, char for char.
                            let matched = if cfg!(windows) {
                                shown.replace('\\', "/")
                            } else {
                                shown
                            };
                            columns[0] = chars(&matched);
                        });
                        WalkState::Continue
                    })
                });
                walking.store(false, Ordering::Release);
                notify();
            }
        });
        Search {
            root: root.to_path_buf(),
            nucleo: Some(nucleo),
            matcher: Matcher::new(config),
            query: String::new(),
            running: true,
            looking: true,
            walking,
            stop,
        }
    }

    fn nucleo(&self) -> &Nucleo<Found> {
        self.nucleo.as_ref().expect("taken only on drop")
    }

    /// Matches against `query` from now on, in fzf's syntax: spaces separate
    /// terms that must all match, `'` makes a term exact, `^` and `$` pin it
    /// to the start or end, `!` excludes it. All lower case ignores case; a
    /// capital makes the term exact about it. Plain letters find accented
    /// ones, and a letter typed finds it however a name spells it. On
    /// Windows `/` matches `\`.
    pub fn set_query(&mut self, query: &str) {
        let query: String = query.nfc().collect();
        let grown = query.starts_with(&self.query);
        if let Some(nucleo) = &mut self.nucleo {
            nucleo
                .pattern
                .reparse(0, &query, CaseMatching::Smart, Normalization::Smart, grown);
        }
        self.query = query;
    }

    /// Takes in what the walk and the matcher have done since the last
    /// tick; `true` when the matches changed. After a changed query it waits
    /// for the matcher to give up the old one, which takes longer the more
    /// items there are.
    pub fn tick(&mut self) -> bool {
        // Read before the matcher takes in the items: the walk pushes its last one before
        // it ends, so once ended, this tick has them all.
        self.looking = self.walking.load(Ordering::Acquire);
        let Some(nucleo) = &mut self.nucleo else {
            return false;
        };
        let status = nucleo.tick(0);
        self.running = status.running;
        status.changed
    }

    /// Whether the walk was still going at the last tick.
    pub fn walking(&self) -> bool {
        self.looking
    }

    /// Whether the walk is still going or the matcher was still at work at
    /// the last tick.
    pub fn busy(&self) -> bool {
        self.walking() || self.running
    }

    /// How many items the walk has found, as of the last tick.
    pub fn found(&self) -> u32 {
        self.nucleo().snapshot().item_count()
    }

    /// How many of them match, as of the last tick.
    pub fn matched(&self) -> u32 {
        self.nucleo().snapshot().matched_item_count()
    }

    /// The best `count` matches as of the last tick, best first; equal
    /// matches put the shorter path first.
    pub fn rows(&mut self, count: u32) -> Vec<Row> {
        let Some(nucleo) = &self.nucleo else {
            return Vec::new();
        };
        let snapshot = nucleo.snapshot();
        let pattern = snapshot.pattern().column_pattern(0);
        let mut lit = Vec::new();
        snapshot
            .matched_items(..count.min(snapshot.matched_item_count()))
            .map(|item| {
                lit.clear();
                pattern.indices(
                    item.matcher_columns[0].slice(..),
                    &mut self.matcher,
                    &mut lit,
                );
                lit.sort_unstable();
                lit.dedup();
                let Found { below, is_dir } = item.data;
                Row {
                    path: self.root.join(below),
                    shown: shown(below, *is_dir),
                    is_dir: *is_dir,
                    lit: lit.iter().map(|&at| at as usize).collect(),
                }
            })
            .collect()
    }
}

/// What a [`LiveSearch`] has found so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Results {
    /// The best matches, best first: see [`Search::rows`].
    pub rows: Vec<Row>,
    /// How many items the walk has found.
    pub found: u32,
    /// How many of them match.
    pub matched: u32,
    /// Whether the walk is still going.
    pub walking: bool,
    /// Whether the walk is still going, or what was typed last isn't matched
    /// against everything found yet.
    pub busy: bool,
}

/// A [`Search`] run on a thread of its own, for a caller that mustn't wait:
/// [`Search::tick`] can wait a while for the matcher among many items. Runs
/// from [`LiveSearch::start`] until it's dropped.
pub struct LiveSearch {
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    /// Told when a query is typed and when to stop.
    asked: Condvar,
}

#[derive(Default)]
struct State {
    /// What was typed since the search last took it up.
    query: Option<String>,
    stop: bool,
    results: Results,
}

impl Shared {
    // Nothing panics while holding it, so it's never poisoned.
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }
}

impl LiveSearch {
    /// Starts a [`Search`] of `root` keeping the best `most` rows. `notify`
    /// is called from the search's thread whenever there are new
    /// [`LiveSearch::results`], and can still be called briefly after the
    /// search is dropped.
    pub fn start(
        root: &Path,
        skip: &Skip,
        most: u32,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> LiveSearch {
        let shared = Arc::new(Shared::default());
        {
            let results = &mut shared.lock().results;
            (results.walking, results.busy) = (true, true);
        }
        thread::spawn({
            let (root, skip, shared) = (root.to_path_buf(), skip.clone(), shared.clone());
            move || {
                // Looked at every `PACE` while busy, so it needn't tell its own news.
                let mut search = Search::start(&root, &skip, Arc::new(|| {}));
                loop {
                    let mut state = shared.lock();
                    if search.busy() {
                        state = shared
                            .asked
                            .wait_timeout_while(state, PACE, |s| s.query.is_none() && !s.stop)
                            .unwrap()
                            .0;
                    } else {
                        state = shared
                            .asked
                            .wait_while(state, |s| s.query.is_none() && !s.stop)
                            .unwrap();
                    }
                    if state.stop {
                        return;
                    }
                    let query = state.query.take();
                    drop(state);
                    if let Some(query) = query {
                        search.set_query(&query);
                    }
                    search.tick();
                    let mut results = Results {
                        rows: search.rows(most),
                        found: search.found(),
                        matched: search.matched(),
                        walking: search.walking(),
                        busy: search.busy(),
                    };
                    let mut state = shared.lock();
                    results.busy |= state.query.is_some();
                    let news = state.results != results;
                    state.results = results;
                    drop(state);
                    if news {
                        notify();
                    }
                }
            }
        });
        LiveSearch { shared }
    }

    /// Matches against `query` from now on: see [`Search::set_query`].
    pub fn set_query(&self, query: &str) {
        let mut state = self.shared.lock();
        state.query = Some(query.to_string());
        state.results.busy = true;
        drop(state);
        self.shared.asked.notify_one();
    }

    /// What's found so far. Until they're no longer busy, the rows may be
    /// those of what was typed before.
    pub fn results(&self) -> Results {
        self.shared.lock().results.clone()
    }
}

impl Drop for LiveSearch {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.asked.notify_one();
    }
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // After a walk of millions, freeing what it found takes a while; nobody waits for it.
        if let Some(nucleo) = self.nucleo.take() {
            thread::spawn(move || drop(nucleo));
        }
    }
}

/// How a row shows the item at `below` the searched folder: with the OS's
/// separators, a folder's ending in one, and each letter as one char (NFC).
fn shown(below: &Path, is_dir: bool) -> String {
    let lossy = below.to_string_lossy();
    let mut shown = if is_nfc(&lossy) {
        lossy.into_owned()
    } else {
        lossy.nfc().collect()
    };
    if is_dir {
        shown.push(MAIN_SEPARATOR);
    }
    shown
}

/// The walk under `root`, leaving out what `skip` says.
fn walker(root: &Path, skip: &Skip) -> WalkBuilder {
    let gitignore = skip.gitignore;
    let mut walker = WalkBuilder::new(root);
    walker
        .standard_filters(false)
        .git_ignore(gitignore)
        .git_exclude(gitignore)
        .git_global(gitignore)
        // `.gitignore` files in the searched folder count outside a repository too.
        .require_git(false)
        .follow_links(false)
        .same_file_system(true);
    let patterns = skip_lines(root, &skip.patterns);
    // The walker's own `parents` option, with `require_git(false)`, would read
    // `.gitignore` files all the way up to the drive's root.
    let above = if gitignore {
        gitignores_above(root)
    } else {
        Vec::new()
    };
    let hidden = skip.hidden;
    // The walker filters a folder's entries, never the searched folder itself.
    walker.filter_entry(move |entry| {
        let path = entry.path();
        let is_dir = entry.file_type().is_some_and(|t| t.is_dir());
        let skipped_above = above
            .iter()
            .map(|lines| lines.matched(path, is_dir))
            .find(|found| !found.is_none())
            .is_some_and(|found| found.is_ignore());
        // A Mac's data volume is mounted there under the same device number as `/`, where
        // firmlinks already show its folders (`/Users`, `/Applications`).
        let shown_at_root = cfg!(target_os = "macos") && path == Path::new("/System/Volumes/Data");
        !(hidden && hidden_entry(entry))
            && !patterns.matched(path, is_dir).is_ignore()
            && !skipped_above
            && !shown_at_root
    });
    walker
}

/// `text` as the matcher takes it, one position per char, so the positions
/// it lights are the row's chars. (nucleo's own conversion keeps only the
/// first char of each grapheme, as of a flag's two.)
fn chars(text: &str) -> Utf32String {
    if text.is_ascii() {
        Utf32String::from(text)
    } else {
        Utf32String::Unicode(text.chars().collect())
    }
}

/// Whether the walk's `entry` is hidden as the panes hide items
/// ([`crate::is_hidden`]). Only Windows and macOS have flags that hide an
/// item, so only they look at its metadata; on Windows the walk has it
/// already.
fn hidden_entry(entry: &ignore::DirEntry) -> bool {
    let name = entry.file_name().to_string_lossy();
    if name.starts_with('.') || cfg!(not(any(windows, target_os = "macos"))) {
        return name.starts_with('.');
    }
    crate::hidden_by(&name, entry.metadata().ok().as_ref())
}

/// `lines`, written as in a `.gitignore` in `root`. They ignore case on
/// Windows and macOS, as git does there by default. A line that isn't a
/// pattern is left out; the settings file reports it.
fn skip_lines(root: &Path, lines: &[String]) -> Gitignore {
    let mut skip = GitignoreBuilder::new(root);
    let _ = skip.case_insensitive(cfg!(any(windows, target_os = "macos")));
    for line in lines {
        let _ = skip.add_line(None, line);
    }
    skip.build().unwrap_or_else(|_| Gitignore::empty())
}

/// The `.gitignore` files in the folders above `root` up to the top of its
/// git repository, deepest first, then that repository's
/// `.git/info/exclude`; none when `root` isn't inside a repository below
/// its top, as git reads none there.
fn gitignores_above(root: &Path) -> Vec<Gitignore> {
    let mut above = Vec::new();
    if root.join(".git").exists() {
        return above;
    }
    for dir in root.ancestors().skip(1) {
        above.extend(read_lines(dir, dir.join(".gitignore")));
        if dir.join(".git").exists() {
            above.extend(read_lines(
                dir,
                dir.join(".git").join("info").join("exclude"),
            ));
            return above;
        }
    }
    Vec::new()
}

/// The lines of `file`, read as a `.gitignore` in `dir`; `None` without it.
fn read_lines(dir: &Path, file: PathBuf) -> Option<Gitignore> {
    if !file.is_file() {
        return None;
    }
    let mut lines = GitignoreBuilder::new(dir);
    lines.add(file);
    lines.build().ok()
}

/// `n` with its thousands set apart as the current language does, as `41,207` in English.
pub fn grouped(n: u32) -> String {
    let digits = n.to_string();
    let separator = crate::t!("thousands-separator");
    let mut grouped = String::new();
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            grouped.push_str(&separator);
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::{MAIN_SEPARATOR, Path, PathBuf},
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        thread,
        time::{Duration, Instant},
    };

    /// A folder for one test, removed when dropped.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Path;

        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A scratch folder holding `paths`, each made empty: a folder when it
    /// ends in `/`, else a file.
    fn tree(name: &str, paths: &[&str]) -> Scratch {
        let root = std::env::temp_dir().join(format!("spud-find-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for path in paths {
            let at = root.join(path);
            if path.ends_with('/') {
                fs::create_dir_all(&at).unwrap();
            } else {
                fs::create_dir_all(at.parent().unwrap()).unwrap();
                fs::write(&at, "").unwrap();
            }
        }
        Scratch(root)
    }

    fn put(root: &Path, path: &str, text: &str) {
        let at = root.join(path);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        fs::write(at, text).unwrap();
    }

    /// `path` with the OS's separators.
    fn sep(path: &str) -> String {
        path.replace('/', std::path::MAIN_SEPARATOR_STR)
    }

    fn quiet() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }

    /// Hidden items skipped and nothing else. The tests of `.gitignore`
    /// files turn those on themselves: they read this machine's global git
    /// excludes too, which other tests mustn't depend on.
    fn usual() -> Skip {
        Skip {
            gitignore: false,
            hidden: true,
            patterns: Vec::new(),
        }
    }

    fn with_gitignore() -> Skip {
        Skip {
            gitignore: true,
            ..usual()
        }
    }

    /// A walk that stops at each item found until [`Gate::open`].
    struct Gate(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

    impl Gate {
        fn new() -> Gate {
            Gate(Arc::default())
        }

        fn notify(&self) -> Arc<dyn Fn() + Send + Sync> {
            let gate = self.0.clone();
            Arc::new(move || {
                // nucleo's threads call this too, holding a lock a changed query's tick waits
                // on; only the walk waits here.
                let name = thread::current().name().map(str::to_owned);
                if name.is_some_and(|name| name.starts_with("nucleo worker")) {
                    return;
                }
                let (open, opened) = &*gate;
                let open = open.lock().unwrap();
                drop(opened.wait_while(open, |open| !*open).unwrap());
            })
        }

        fn open(&self) {
            *self.0.0.lock().unwrap() = true;
            self.0.1.notify_all();
        }
    }

    /// Ticks until the walk and the matching are both done.
    fn settled(search: &mut Search) {
        let start = Instant::now();
        loop {
            search.tick();
            if !search.busy() {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "search never settled"
            );
            thread::sleep(Duration::from_millis(1));
        }
    }

    /// The rows `query` finds under `root`, best first.
    fn find(root: &Path, skip: &Skip, query: &str) -> Vec<String> {
        let mut search = Search::start(root, skip, quiet());
        search.set_query(query);
        settled(&mut search);
        search.rows(1000).into_iter().map(|row| row.shown).collect()
    }

    fn sorted(mut rows: Vec<String>) -> Vec<String> {
        rows.sort();
        rows
    }

    #[test]
    fn a_query_finds_a_file_by_letters_across_its_whole_path() {
        let root = tree(
            "whole-path",
            &[
                "crates/app/src/pane.rs",
                "crates/app/src/main.rs",
                "docs/pane.md",
            ],
        );
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("apppane");
        settled(&mut search);
        assert_eq!(search.matched(), 1);
        let row = search.rows(10).remove(0);
        assert_eq!(row.shown, sep("crates/app/src/pane.rs"));
        assert_eq!(row.path, root.join("crates/app/src/pane.rs"));
        assert!(!row.is_dir);
    }

    #[test]
    fn the_matched_letters_are_lit() {
        let root = tree("lit", &["ab/cd.txt"]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("acd");
        settled(&mut search);
        let row = search.rows(10).remove(0);
        assert_eq!(row.shown, sep("ab/cd.txt"));
        assert_eq!(row.lit, [0, 3, 4]);
    }

    #[test]
    fn letters_lit_by_several_terms_come_in_order_once() {
        let root = tree("lit-terms", &["a/one.rs"]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("rs on one");
        settled(&mut search);
        let row = search.rows(10).remove(0);
        assert_eq!(row.lit, [2, 3, 4, 6, 7]);
    }

    #[test]
    fn the_walk_counts_as_going_until_it_ends() {
        let root = tree("going", &["a", "b"]);
        let gate = Gate::new();
        let mut search = Search::start(&root, &usual(), gate.notify());
        thread::sleep(Duration::from_millis(50));
        search.tick();
        assert!(search.walking());
        gate.open();
        settled(&mut search);
        assert!(!search.walking());
        assert_eq!(search.found(), 2);
    }

    #[test]
    fn a_query_grown_while_matches_stream_in_finds_what_comes_later() {
        let mut paths: Vec<String> = (0..200).map(|i| format!("d/n{i}.txt")).collect();
        paths.push("z/needle.txt".into());
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let root = tree("grown-mid-walk", &paths);
        let gate = Gate::new();
        let mut search = Search::start(&root, &usual(), gate.notify());
        // The first item is in and the walk is held, so matches exist before the query grows.
        thread::sleep(Duration::from_millis(50));
        search.set_query("n");
        search.tick();
        thread::sleep(Duration::from_millis(20));
        search.tick();
        assert!(search.walking());
        search.set_query("needle");
        search.tick();
        gate.open();
        settled(&mut search);
        assert_eq!(search.matched(), 1);
        assert_eq!(search.rows(10)[0].shown, sep("z/needle.txt"));
    }

    #[test]
    fn typing_never_waits_for_the_matcher() {
        let root = tree("no-wait", &["a.txt", "b.txt"]);
        let held = Arc::new((std::sync::Mutex::new(true), std::sync::Condvar::new()));
        let hold = held.clone();
        // Whichever thread tells the news is stuck in it.
        let notify = Arc::new(move || {
            let (held, freed) = &*hold;
            let held = held.lock().unwrap();
            drop(freed.wait_while(held, |held| *held).unwrap());
        });
        let search = LiveSearch::start(&root, &usual(), 10, notify);
        let (typed, done) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for query in ["a", "ab", "a"] {
                search.results();
                // Time for the matcher to finish and get stuck.
                thread::sleep(Duration::from_millis(50));
                search.set_query(query);
                search.results();
            }
            typed.send(()).unwrap();
        });
        let typing = done.recv_timeout(Duration::from_secs(5));
        *held.0.lock().unwrap() = false;
        held.1.notify_all();
        assert!(typing.is_ok(), "typing waited for the matcher");
    }

    #[test]
    fn rows_no_longer_busy_are_those_of_what_was_typed_last() {
        let root = tree("live", &["one.txt", "two.txt"]);
        let (tell, news) = std::sync::mpsc::channel();
        let notify = Arc::new(move || {
            tell.send(()).ok();
        });
        let search = LiveSearch::start(&root, &usual(), 10, notify);
        for round in 0..60 {
            let [first, last] = [["two", "one"], ["one", "two"]][round % 2];
            search.set_query(first);
            // The search has it, or is at work on it, when the next one is typed.
            let typed = Instant::now();
            while typed.elapsed() < Duration::from_micros(round as u64 * 5) {}
            search.set_query(last);
            let results = loop {
                let results = search.results();
                if !results.busy {
                    break results;
                }
                news.recv_timeout(Duration::from_secs(5))
                    .expect("no news of the rows");
            };
            let rows: Vec<_> = results.rows.iter().map(|row| row.shown.clone()).collect();
            assert_eq!(rows, [format!("{last}.txt")]);
            assert_eq!((results.matched, results.found), (1, 2));
            assert!(!results.walking);
        }
    }

    #[test]
    fn a_dropped_live_search_ends_its_thread() {
        let root = tree("live-drop", &["a"]);
        let notify = quiet();
        let search = LiveSearch::start(&root, &usual(), 10, notify.clone());
        let start = Instant::now();
        while search.results().busy {
            assert!(start.elapsed() < Duration::from_secs(5), "never settled");
            thread::sleep(Duration::from_millis(1));
        }
        drop(search);
        // The thread holds the other one for as long as it runs.
        while Arc::strong_count(&notify) > 1 {
            assert!(start.elapsed() < Duration::from_secs(5), "still running");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_slash_typed_matches_a_backslash_with_fzf_terms() {
        let root = tree("slash", &["src/pane.rs", "docs/app/x"]);
        assert_eq!(find(&root, &usual(), "src/ pane"), [sep("src/pane.rs")]);
        assert_eq!(find(&root, &usual(), "app/$"), [sep("docs/app/")]);
    }

    /// Finder's hidden flag, as `chflags hidden` sets it.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_file_flagged_hidden_on_a_mac_is_skipped() {
        let root = tree("flagged", &["Icon", "shown"]);
        let flagged = std::process::Command::new("chflags")
            .arg("hidden")
            .arg(root.join("Icon"))
            .status()
            .unwrap();
        assert!(flagged.success());
        assert_eq!(find(&root, &usual(), ""), ["shown"]);
    }

    #[test]
    fn folders_are_listed_ending_in_a_separator() {
        let root = tree("folders", &["src/"]);
        let mut search = Search::start(&root, &usual(), quiet());
        settled(&mut search);
        let rows = search.rows(10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].shown, format!("src{MAIN_SEPARATOR}"));
        assert!(rows[0].is_dir);
    }

    #[test]
    fn equal_matches_put_the_shorter_path_first() {
        let root = tree("shorter", &["abc-and-more.txt", "abc.txt"]);
        assert_eq!(
            find(&root, &usual(), "abc"),
            ["abc.txt", "abc-and-more.txt"]
        );
    }

    #[test]
    fn fzf_terms_all_have_to_match() {
        let root = tree("terms", &["a/one.rs", "b/one.md"]);
        assert_eq!(find(&root, &usual(), "one .rs$"), [sep("a/one.rs")]);
        assert_eq!(find(&root, &usual(), "one !md"), [sep("a/one.rs")]);
    }

    #[test]
    fn lower_case_ignores_case_and_a_capital_doesnt() {
        let root = tree("case", &["Read.md", "read.txt"]);
        assert_eq!(find(&root, &usual(), "read").len(), 2);
        assert_eq!(find(&root, &usual(), "Read"), ["Read.md"]);
    }

    #[test]
    fn a_letter_typed_finds_a_name_that_spells_it_with_a_mark() {
        // ї as і and a combining diaeresis, as Macs write names.
        let marked = "Киі\u{308}в.txt";
        let root = tree("marked", &[marked]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("київ");
        settled(&mut search);
        let row = search.rows(10).remove(0);
        assert_eq!(row.shown, "Київ.txt");
        assert_eq!(row.path, root.join(marked));
    }

    #[test]
    fn a_letter_typed_with_a_mark_finds_a_name_spelled_as_one() {
        let root = tree("one-char", &["Київ.txt"]);
        assert_eq!(find(&root, &usual(), "киі\u{308}в"), ["Київ.txt"]);
    }

    #[test]
    fn letters_after_a_mark_are_lit_where_they_are() {
        let root = tree("lit-marked", &["fjo\u{308}rd.txt"]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("rd");
        settled(&mut search);
        let row = search.rows(10).remove(0);
        assert_eq!(row.shown, "fjörd.txt");
        assert_eq!(row.lit, [3, 4]);
    }

    #[test]
    fn letters_after_a_flag_are_lit_where_they_are() {
        // A flag is two chars that show as one.
        let root = tree("lit-flag", &["\u{1F1FA}\u{1F1E6}x.txt"]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("x.");
        settled(&mut search);
        assert_eq!(search.rows(10).remove(0).lit, [2, 3]);
    }

    #[test]
    fn a_plain_letter_finds_an_accented_one() {
        let root = tree("accent", &["fjörd.txt"]);
        assert_eq!(find(&root, &usual(), "fjord"), ["fjörd.txt"]);
    }

    #[test]
    fn what_a_gitignore_lists_is_skipped_even_outside_a_git_repository() {
        let root = tree("gitignore", &["target/x.rs", "src/x.rs"]);
        put(&root, ".gitignore", "target/\n");
        assert_eq!(find(&root, &with_gitignore(), "x.rs"), [sep("src/x.rs")]);
        assert_eq!(
            sorted(find(&root, &Skip::nothing(), "x.rs")),
            [sep("src/x.rs"), sep("target/x.rs")]
        );
    }

    #[test]
    fn a_gitignore_above_counts_up_to_the_repositorys_top() {
        // A name no global git excludes would list, so only this .gitignore skips it.
        let root = tree(
            "above",
            &["top/.git/", "top/sub/skip-me.txt", "top/sub/b.txt"],
        );
        put(&root, "top/.gitignore", "skip-me.txt\n");
        assert_eq!(
            find(&root.join("top/sub"), &with_gitignore(), ""),
            ["b.txt"]
        );
    }

    #[test]
    fn a_gitignore_above_a_repository_is_ignored() {
        // A repository inside another, as a submodule is.
        let root = tree(
            "above-repo",
            &["outer/.git/", "outer/repo/.git/", "outer/repo/a.txt"],
        );
        put(&root, "outer/.gitignore", "*\n");
        assert_eq!(
            find(&root.join("outer/repo"), &with_gitignore(), ""),
            ["a.txt"]
        );
    }

    #[test]
    fn a_gitignore_above_a_folder_outside_any_repository_is_ignored() {
        let root = tree("above-plain", &["outer/plain/a.txt"]);
        put(&root, "outer/.gitignore", "*\n");
        assert_eq!(
            find(&root.join("outer/plain"), &with_gitignore(), ""),
            ["a.txt"]
        );
    }

    #[test]
    fn a_hidden_folder_searched_from_inside_lists_whats_in_it() {
        let root = tree("hidden-root", &[".config/x"]);
        assert_eq!(find(&root.join(".config"), &usual(), ""), ["x"]);
    }

    #[test]
    fn a_query_cut_short_finds_again_what_it_had_dropped() {
        let root = tree("shorter-query", &["pane.md", "panes.md"]);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("panes");
        settled(&mut search);
        assert_eq!(search.matched(), 1);
        search.set_query("pane");
        settled(&mut search);
        assert_eq!(search.matched(), 2);
    }

    #[test]
    fn rows_stop_at_the_count_asked_for() {
        let root = tree("cap", &["a", "b", "c"]);
        let mut search = Search::start(&root, &usual(), quiet());
        settled(&mut search);
        assert_eq!(search.rows(2).len(), 2);
    }

    #[test]
    fn a_folder_the_gitignore_skips_is_searched_from_inside() {
        let root = tree("inside-ignored", &["p/.git/", "p/target/debug/x.rs"]);
        put(&root, "p/.gitignore", "target/\n");
        assert_eq!(
            sorted(find(&root.join("p/target"), &with_gitignore(), "")),
            [sep("debug/"), sep("debug/x.rs")]
        );
    }

    #[test]
    fn skip_patterns_are_gitignore_lines_from_the_searched_folder() {
        let root = tree("patterns", &["build/a", "src/build/b", "c.log"]);
        let skip = Skip {
            patterns: vec!["/build".into(), "*.log".into()],
            ..usual()
        };
        assert_eq!(
            sorted(find(&root, &skip, "")),
            [sep("src/"), sep("src/build/"), sep("src/build/b")]
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn skip_patterns_ignore_case_where_the_os_does() {
        let root = tree("patterns-case", &["Node_Modules/x"]);
        let skip = Skip {
            patterns: vec!["node_modules".into()],
            ..usual()
        };
        assert_eq!(find(&root, &skip, ""), Vec::<String>::new());
    }

    #[test]
    fn hidden_items_are_skipped_only_when_asked() {
        let root = tree("hidden", &[".env", "a.txt"]);
        assert_eq!(find(&root, &usual(), ""), ["a.txt"]);
        let shown = Skip {
            hidden: false,
            ..usual()
        };
        assert_eq!(sorted(find(&root, &shown, "")), [".env", "a.txt"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_folder_is_listed_not_followed() {
        let root = tree("symlink", &["real/x"]);
        std::os::unix::fs::symlink("real", root.join("link")).unwrap();
        let mut search = Search::start(&root, &usual(), quiet());
        settled(&mut search);
        let rows = search.rows(10);
        let link = rows.iter().find(|row| row.shown == "link/").unwrap();
        assert!(link.is_dir);
        assert!(rows.iter().all(|row| row.shown != "link/x"));
    }

    #[test]
    fn a_query_typed_mid_walk_still_finds_what_comes_later() {
        let mut paths: Vec<String> = (0..2000).map(|i| format!("d{}/f{i}.txt", i % 40)).collect();
        paths.push("zz/needle.txt".into());
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let root = tree("mid-walk", &paths);
        let mut search = Search::start(&root, &usual(), quiet());
        search.set_query("needle");
        settled(&mut search);
        assert_eq!(search.matched(), 1);
        assert_eq!(search.rows(10)[0].shown, sep("zz/needle.txt"));
    }

    #[test]
    fn an_odd_name_keeps_its_real_path() {
        let root = tree("odd", &["a [b] ö.txt"]);
        let odd = vec![root.join("a [b] ö.txt")];
        // Linux allows a name that isn't Unicode.
        #[cfg(target_os = "linux")]
        let odd = {
            use std::os::unix::ffi::OsStrExt as _;
            let bad = root.join(std::ffi::OsStr::from_bytes(b"bad\xff.txt"));
            fs::write(&bad, "").unwrap();
            [odd, vec![bad]].concat()
        };
        let mut search = Search::start(&root, &usual(), quiet());
        settled(&mut search);
        let rows = search.rows(10);
        for path in odd {
            assert!(
                rows.iter().any(|row| row.path == path),
                "{path:?} not found"
            );
        }
    }

    #[test]
    fn a_folder_that_isnt_there_finds_nothing() {
        let root = std::env::temp_dir().join(format!("spud-find-{}-nowhere", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let mut search = Search::start(&root, &usual(), quiet());
        settled(&mut search);
        assert_eq!(search.found(), 0);
        assert!(search.rows(10).is_empty());
    }

    /// Lists the Mac's data volume no deeper than `levels` below the
    /// searched folder, as it holds everyone's files.
    #[cfg(target_os = "macos")]
    fn down_to(levels: usize) -> Skip {
        Skip {
            patterns: vec!["/*".repeat(levels + 1)],
            ..Skip::nothing()
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_data_volume_isnt_walked_again_where_its_also_mounted() {
        let volumes = Path::new("/System/Volumes");
        let found = find(volumes, &down_to(2), "data/users");
        assert_eq!(found, Vec::<String>::new());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_data_volume_is_searched_from_inside() {
        let data = Path::new("/System/Volumes/Data");
        assert_eq!(find(data, &down_to(1), "^Users/$"), ["Users/"]);
    }

    #[test]
    fn dropping_the_search_stops_the_walk() {
        let paths: Vec<String> = (0..5000).map(|i| format!("d{}/f{i}", i % 50)).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        let root = tree("stop", &paths);
        let pushed = Arc::new(AtomicUsize::new(0));
        let notify = {
            let pushed = pushed.clone();
            Arc::new(move || {
                pushed.fetch_add(1, Ordering::Relaxed);
            })
        };
        drop(Search::start(&root, &usual(), notify));
        thread::sleep(Duration::from_millis(300));
        assert!(pushed.load(Ordering::Relaxed) < 5000);
    }

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(41207), "41,207");
        assert_eq!(grouped(1234567), "1,234,567");
    }
}
