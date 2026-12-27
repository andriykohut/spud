use super::*;
use crate::scratch::Scratch;
use std::{
    fs,
    sync::Condvar,
    time::{Duration, Instant},
};

/// A scratch folder holding `files`, each with its text.
fn tree(name: &str, files: &[(&str, &str)]) -> Scratch {
    let root = Scratch::new(&format!("grep-{name}"));
    for (path, text) in files {
        put(&root, path, text);
    }
    root
}

fn put(root: &Path, path: &str, bytes: impl AsRef<[u8]>) {
    let at = root.join(path);
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    fs::write(at, bytes).unwrap();
}

/// Looks for `text` in every file, leaving nothing out.
fn plain(text: &str) -> Ask {
    Ask {
        text: text.into(),
        regex: false,
        files: String::new(),
        skip: Skip::nothing(),
    }
}

fn regex(text: &str) -> Ask {
    Ask {
        regex: true,
        ..plain(text)
    }
}

/// Looks for `x` in the files `files` names, with `.gitignore` and hidden
/// files left out.
fn within(files: &str) -> Ask {
    Ask {
        files: files.into(),
        skip: Skip {
            gitignore: true,
            hidden: true,
            patterns: Vec::new(),
        },
        ..plain("x")
    }
}

/// What `ask` finds under `root` once the search is done, for at most
/// `most` hits.
fn found_of(root: &Path, ask: &Ask, most: usize) -> Found {
    let search = TextSearch::start(root, ask, most, Arc::new(|| {})).unwrap();
    let start = Instant::now();
    loop {
        let found = search.found();
        if !found.searching {
            return found;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "never done");
        thread::sleep(Duration::from_millis(1));
    }
}

/// The hits as `path:number:text`, with `/` in the paths, the files in
/// order.
fn hits(root: &Path, ask: &Ask) -> Vec<String> {
    let mut hits: Vec<_> = (found_of(root, ask, 1000).hits.iter())
        .map(|hit| {
            let shown = hit.shown().replace('\\', "/");
            (shown, hit.line().number, hit.line().text.clone())
        })
        .collect();
    hits.sort();
    hits.iter()
        .map(|(shown, number, text)| format!("{shown}:{number}:{text}"))
        .collect()
}

/// The files with hits, with `/` in the paths, in order.
fn files(root: &Path, ask: &Ask) -> Vec<String> {
    let mut files: Vec<_> = (found_of(root, ask, 1000).hits.iter())
        .map(|hit| hit.shown().replace('\\', "/"))
        .collect();
    files.sort();
    files.dedup();
    files
}

fn lit(line: &Line) -> Vec<&str> {
    line.lit.iter().map(|lit| &line.text[lit.clone()]).collect()
}

#[test]
fn lines_with_the_text_are_found_in_every_folder() {
    let root = tree(
        "every",
        &[
            ("a.txt", "one\ntwo needle\nneedle needle\n"),
            ("deep/er/b.txt", "no\nneedle"),
            ("deep/none.txt", "nothing\n"),
        ],
    );
    assert_eq!(
        hits(&root, &plain("needle")),
        [
            "a.txt:2:two needle",
            "a.txt:3:needle needle",
            "deep/er/b.txt:2:needle"
        ]
    );
    let found = found_of(&root, &plain("needle"), 1000);
    assert_eq!(found.files, 2);
    let both = found.hits.iter().find(|hit| hit.line().number == 3);
    let both = both.unwrap();
    assert_eq!(both.line().lit, [0..6, 7..13]);
    assert_eq!(both.path(), root.join("a.txt"));
}

#[test]
fn lower_case_finds_any_case_and_a_capital_only_itself() {
    let root = tree("case", &[("a", "Київ\nкиїв\nКИЇВ\n")]);
    assert_eq!(hits(&root, &plain("київ")).len(), 3);
    assert_eq!(hits(&root, &plain("Київ")), ["a:1:Київ"]);
}

#[test]
fn plain_text_has_no_special_characters() {
    let root = tree("plain", &[("a", "f(x)\nfx\n a.b*\n")]);
    assert_eq!(hits(&root, &plain("f(")), ["a:1:f(x)"]);
    assert_eq!(hits(&root, &plain("a.b*")), ["a:3: a.b*"]);
}

#[test]
fn a_regular_expression_matches_within_lines_whatever_their_breaks() {
    let root = tree(
        "regex",
        &[("unix", "ab1\nab\n"), ("windows", "ab1\r\nab\r\n")],
    );
    assert_eq!(
        hits(&root, &regex(r"^ab\d$")),
        ["unix:1:ab1", "windows:1:ab1"]
    );
    assert_eq!(hits(&root, &regex("^")).len(), 4);
}

#[test]
fn a_broken_regular_expression_says_whats_wrong() {
    let wrong = TextSearch::start(Path::new("/"), &regex("f("), 1, Arc::new(|| {}));
    assert_eq!(wrong.err(), Some(Wrong::Text("unclosed group".into())));
}

#[test]
fn what_the_finder_skips_isnt_read() {
    let root = tree(
        "skips",
        &[
            (".gitignore", "target/\n"),
            ("target/a", "x"),
            (".hidden", "x"),
            ("vendor/a", "x"),
            ("src/a", "x"),
        ],
    );
    let mut ask = within("");
    ask.skip.patterns = vec!["vendor".into()];
    assert_eq!(files(&root, &ask), ["src/a"]);
    ask.skip = Skip::nothing();
    assert_eq!(
        files(&root, &ask),
        [".hidden", "src/a", "target/a", "vendor/a"]
    );
}

#[test]
fn a_file_that_a_pattern_names_is_read_even_if_its_skipped() {
    let root = tree(
        "named",
        &[
            (".gitignore", "*.log\ntarget/\n"),
            ("a.log", "x"),
            ("sub/b.log", "x"),
            ("sub/.c.log", "x"),
            ("target/d.log", "x"),
            ("e.txt", "x"),
        ],
    );
    assert_eq!(
        files(&root, &within("*.log")),
        ["a.log", "sub/.c.log", "sub/b.log"]
    );
    assert_eq!(files(&root, &within("target")), ["target/d.log"]);
}

#[test]
fn patterns_name_files_and_folders_and_leave_some_out() {
    let root = tree(
        "patterns",
        &[
            ("docs/a.md", "x"),
            ("docs/deep/b.txt", "x"),
            ("src/docs/c.rs", "x"),
            ("src/old/d.rs", "x"),
            ("src/old-e.rs", "x"),
            ("src/f.rs", "x"),
        ],
    );
    for docs in ["docs", "docs/"] {
        assert_eq!(
            files(&root, &within(docs)),
            ["docs/a.md", "docs/deep/b.txt", "src/docs/c.rs"]
        );
    }
    assert_eq!(files(&root, &within("src/docs")), ["src/docs/c.rs"]);
    for order in ["*.rs, !old*", "!old*,*.rs"] {
        assert_eq!(files(&root, &within(order)), ["src/docs/c.rs", "src/f.rs"]);
    }
    assert_eq!(
        files(&root, &within("!src, ")),
        ["docs/a.md", "docs/deep/b.txt"]
    );
}

#[test]
fn a_broken_pattern_is_named() {
    let wrong = TextSearch::start(Path::new("/"), &within("*.rs, [a"), 1, Arc::new(|| {}));
    assert_eq!(wrong.err(), Some(Wrong::Files("[a".into())));
}

#[test]
fn utf_16_text_with_a_mark_is_read() {
    let root = tree("utf16", &[]);
    let units = "\u{feff}перший\r\nдругий рядок\r\n".encode_utf16();
    let bytes: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
    put(&root, "a.txt", bytes);
    assert_eq!(hits(&root, &plain("другий")), ["a.txt:2:другий рядок"]);
}

#[test]
fn a_file_with_a_nul_byte_anywhere_shows_nothing() {
    let root = tree("binary", &[("text", "needle\n")]);
    let mut late = "needle\n".repeat(100_000).into_bytes();
    late.push(0);
    put(&root, "late.bin", late);
    // Room for all its lines, so that the search gets to the NUL.
    let found = found_of(&root, &plain("needle"), 200_000);
    assert_eq!(found.files, 1);
    assert_eq!(found.hits[0].shown(), "text");
}

#[test]
fn the_search_stops_at_the_most_hits_asked_for() {
    let root = tree(
        "most",
        &[("a", &"x\n".repeat(50)), ("b", &"x\n".repeat(50))],
    );
    let found = found_of(&root, &plain("x"), 60);
    assert_eq!((found.hits.len(), found.full), (60, true));
    let found = found_of(&root, &plain("x"), 101);
    assert_eq!((found.hits.len(), found.full), (100, false));
}

#[test]
fn a_hit_comes_with_the_lines_around_it() {
    let text: String = (1..=30).map(|n| format!("line {n}.\n")).collect();
    let root = tree("around", &[("a", &text)]);
    let around = |ask: &str| {
        let hits = found_of(&root, &plain(ask), 1000).hits;
        let lines = hits[0].around().iter().map(|line| line.number);
        lines.collect::<Vec<_>>()
    };
    assert_eq!(around("line 15."), (10..=20).collect::<Vec<_>>());
    assert_eq!(around("line 2."), (1..=7).collect::<Vec<_>>());
    // Every line matches here, and only those near the first one are around it.
    assert_eq!(around("line"), (1..=6).collect::<Vec<_>>());
}

#[test]
fn a_huge_line_is_cut_around_its_match() {
    let text = format!("{}needle{}\n", "є".repeat(5_000), "ї".repeat(5_000));
    let root = tree("huge", &[("a", &text)]);
    let hits = found_of(&root, &plain("needle"), 10).hits;
    let line = hits[0].line();
    assert!(line.text.len() < WIDEST + 10, "{}", line.text.len());
    assert_eq!(lit(line), ["needle"]);
    assert!(line.text.starts_with("…є") && line.text.ends_with("ї…"));
}

#[test]
fn a_row_starts_at_the_text_or_shortly_before_a_far_match() {
    let row = |text: &str, needle: &str| {
        let at = text.find(needle).unwrap();
        let lit = at..at + needle.len();
        let line = Line::new(1, text.as_bytes(), std::slice::from_ref(&lit));
        let (row, lit) = line.row();
        assert_eq!(&row[lit[0].clone()], needle);
        row
    };
    assert_eq!(row("\t\tlet\tx = 1;", "x"), "let x = 1;");
    let far = format!("  {} needle", "ї".repeat(80));
    let start = format!("…{} needle", "ї".repeat(19));
    assert_eq!(row(&far, "needle"), start);
}

/// Opening a pipe to read it waits for someone to write to it.
#[cfg(unix)]
#[test]
fn links_and_pipes_arent_read() {
    let root = tree("links", &[("a", "x")]);
    std::os::unix::fs::symlink(root.join("a"), root.join("link")).unwrap();
    let pipe = std::process::Command::new("mkfifo")
        .arg(root.join("pipe"))
        .status();
    assert!(pipe.unwrap().success());
    assert_eq!(files(&root, &plain("x")), ["a"]);
}

#[cfg(windows)]
#[test]
fn files_that_are_only_online_are_counted_not_read() {
    let root = tree("online", &[("a", "x"), ("b", "x")]);
    let marked = std::process::Command::new("attrib")
        .arg("+O")
        .arg(root.join("b"))
        .status();
    assert!(marked.unwrap().success());
    let found = found_of(&root, &plain("x"), 10);
    assert_eq!((found.files, found.online_only), (1, 1));
}

#[test]
fn a_stopped_search_finds_nothing_more() {
    let names: Vec<String> = (0..500).map(|n| format!("{n}")).collect();
    let tree_of: Vec<(&str, &str)> = names.iter().map(|name| (&**name, "x")).collect();
    let root = tree("stopped", &tree_of);
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let search = TextSearch::start(&root, &plain("x"), 1000, {
        let gate = gate.clone();
        Arc::new(move || {
            let (open, opened) = &*gate;
            drop(opened.wait_while(open.lock().unwrap(), |open| !*open));
        })
    });
    let search = search.unwrap();
    let start = Instant::now();
    while search.found().hits.is_empty() {
        assert!(start.elapsed() < Duration::from_secs(5), "nothing found");
        thread::sleep(Duration::from_millis(1));
    }
    search.stop();
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    while search.found().searching {
        assert!(start.elapsed() < Duration::from_secs(5), "never stopped");
        thread::sleep(Duration::from_millis(1));
    }
    // Each thread was held in telling of its first hit.
    assert!(search.found().hits.len() < 100);
}

#[test]
fn a_stopped_search_gives_up_the_file_its_reading() {
    let root = tree("given-up", &[("a", "x\n")]);
    let matcher = matcher("x", false).unwrap();
    let shared = Shared {
        found: Mutex::default(),
        stop: AtomicBool::new(false),
    };
    let read = || read(&root.join("a"), &mut searcher(), &matcher, 10, &shared).len();
    assert_eq!(read(), 1);
    shared.stop.store(true, Ordering::Relaxed);
    assert_eq!(read(), 0);
}
