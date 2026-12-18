use super::super::tests::{dated, make, scratch, secret, unbin};
use crate::{
    archive::{Problem, count, locked_under, stem, try_password},
    i18n::error_text,
    t,
    transfer::{self, Clash, Progress, Report, Transfer},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    thread,
    time::{Duration, Instant, SystemTime},
};

fn run(sources: &[PathBuf], dests: &[PathBuf], on_clash: Clash) -> Report {
    let progress = Progress::default();
    transfer::run(
        sources,
        dests,
        Transfer::Extract,
        on_clash,
        false,
        &progress,
    )
}

fn whole(archive: &Path, into: &Path, on_clash: Clash) -> Report {
    run(&[archive.to_path_buf()], &[into.to_path_buf()], on_clash)
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn every_format_extracts_whole_with_dates() {
    let dir = scratch("extract-every-format");
    let items: &[(&str, &[u8])] = &[("docs/readme.md", b"hi"), ("top.txt", b"12345")];
    for ext in ["zip", "7z", "tar", "tar.gz", "tar.xz", "tar.zst", "tar.bz2"] {
        let archive = make(&dir, &format!("a.{ext}"), items);
        let into = dir.join(format!("out-{ext}"));

        let report = whole(&archive, &into, Clash::Ask);

        let folder = into.join("a");
        assert!(!report.has_problems(), "{ext}: {report:?}");
        assert_eq!(
            fs::read(folder.join("docs").join("readme.md")).unwrap(),
            b"hi"
        );
        assert_eq!(modified(&folder.join("top.txt")), dated(), "{ext}");
        assert!(
            matches!(report.placed.as_slice(),
                [p] if p.source == archive && p.dest == folder && !p.replaced),
            "{ext}: {:?}",
            report.placed
        );
        assert_eq!(report.finished, [archive], "{ext}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn one_top_level_item_goes_straight_in() {
    let dir = scratch("extract-one-top");
    let archive = make(
        &dir,
        "a.zip",
        &[("photos/a.jpg", b"a"), ("photos/b.jpg", b"b")],
    );
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into), ["photos"]);
    assert_eq!(fs::read(into.join("photos").join("a.jpg")).unwrap(), b"a");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_archives_folder_takes_a_free_name() {
    let dir = scratch("extract-free-name");
    let archive = make(&dir, "photos.zip", &[("a.jpg", b"a"), ("b.jpg", b"b")]);
    let into = dir.join("out");
    fs::create_dir_all(into.join("photos")).unwrap();

    let report = whole(&archive, &into, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(
        fs::read(into.join("photos (2)").join("a.jpg")).unwrap(),
        b"a"
    );
    assert!(names(&into.join("photos")).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_lone_gz_extracts_its_one_file() {
    let dir = scratch("extract-lone");
    let gz = make(&dir, "notes.txt.gz", &[("", b"abc")]);
    let into = dir.join("out");

    let report = whole(&gz, &into, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into), ["notes.txt"]);
    assert_eq!(fs::read(into.join("notes.txt")).unwrap(), b"abc");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn items_go_where_a_copy_would() {
    let dir = scratch("extract-items");
    let zip = make(
        &dir,
        "a.zip",
        &[("docs/readme.md", b"hi"), ("top.txt", b"1")],
    );
    let sources = [zip.join("docs")];
    let dests = transfer::destinations(&sources, &dir, "out/");
    let into = dir.join("out");

    let report = run(&sources, &dests, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into), ["docs"]);
    assert_eq!(
        fs::read(into.join("docs").join("readme.md")).unwrap(),
        b"hi"
    );
    assert!(
        matches!(report.placed.as_slice(),
            [p] if p.source == zip.join("docs") && p.dest == into.join("docs")),
        "{:?}",
        report.placed
    );
    assert_eq!(report.made, [into]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn extracting_again_lists_only_the_files_already_there() {
    let dir = scratch("extract-again");
    let archive = make(
        &dir,
        "site.tar.gz",
        &[
            ("site/index.html", b"1"),
            ("site/css/a.css", b"22"),
            ("site/css/b.css", b"333"),
        ],
    );
    let into = dir.join("out");
    let site = into.join("site");
    assert!(!whole(&archive, &into, Clash::Ask).has_problems());
    fs::remove_file(site.join("css").join("a.css")).unwrap();

    let report = whole(&archive, &into, Clash::Ask);

    let mut clashed: Vec<_> = report
        .conflicts
        .iter()
        .map(|c| (c.source.clone(), c.dest.clone(), c.new.size))
        .collect();
    clashed.sort();
    assert_eq!(
        clashed,
        [
            (
                archive.join("site").join("css").join("b.css"),
                site.join("css").join("b.css"),
                3
            ),
            (
                archive.join("site").join("index.html"),
                site.join("index.html"),
                1
            ),
        ]
    );
    assert_eq!(fs::read(site.join("css").join("a.css")).unwrap(), b"22");
    assert!(report.failed.is_empty(), "{report:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn overwrite_sends_the_old_files_to_the_bin() {
    let dir = scratch("extract-overwrite");
    let archive = make(&dir, "a.zip", &[("a.txt", b"new")]);
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("a.txt"), "edited").unwrap();

    let report = whole(&archive, &into, Clash::Overwrite);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"new");
    assert!(unbin(&into.join("a.txt")), "the old one went to the bin");
    assert!(
        matches!(report.placed.as_slice(),
            [p] if p.source == archive.join("a.txt") && p.dest == into.join("a.txt") && p.replaced),
        "{:?}",
        report.placed
    );
    assert_eq!(names(&into), ["a.txt"], "no temporary copy left");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn keep_both_numbers_the_new_one() {
    let dir = scratch("extract-keep-both");
    let archive = make(&dir, "a.zip", &[("a.txt", b"new")]);
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("a.txt"), "old").unwrap();

    let report = whole(&archive, &into, Clash::KeepBoth);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(fs::read(into.join("a (2).txt")).unwrap(), b"new");
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"old");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_archives_replacing_one_item_both_take_its_place() {
    let dir = scratch("extract-two-replace");
    let first = make(&dir, "a.zip", &[("D/a.txt", b"a")]);
    let second = make(&dir, "b.zip", &[("D/b.txt", b"b")]);
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("D"), "old").unwrap();

    let report = run(
        &[first, second],
        &[into.clone(), into.clone()],
        Clash::Overwrite,
    );

    let went = unbin(&into.join("D"));
    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into), ["D"], "no temporary copy left");
    // A second swap would have sent one archive's folder to the bin with the old file.
    assert_eq!(names(&into.join("D")), ["a.txt", "b.txt"]);
    assert!(went, "the old file went to the bin");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_archives_of_one_name_go_to_two_folders() {
    let dir = scratch("extract-one-name");
    let zip = make(&dir, "photos.zip", &[("a.jpg", b"a"), ("b.jpg", b"b")]);
    let sz = make(&dir, "photos.7z", &[("c.jpg", b"c"), ("d.jpg", b"d")]);
    let into = dir.join("out");

    let report = run(&[zip, sz], &[into.clone(), into.clone()], Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into.join("photos")), ["a.jpg", "b.jpg"]);
    assert_eq!(names(&into.join("photos (2)")), ["c.jpg", "d.jpg"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_archive_gone_before_the_job_runs_fails_each_source_with_why() {
    let dir = scratch("extract-gone");
    let zip = make(&dir, "a.zip", &[("a.txt", b"1"), ("b.txt", b"2")]);
    let sources = [zip.join("a.txt"), zip.join("b.txt")];
    let dests = transfer::destinations(&sources, &dir, "out/");
    fs::remove_file(&zip).unwrap();

    let report = run(&sources, &dests, Clash::Ask);

    let why = error_text(&io::ErrorKind::NotFound.into());
    assert_eq!(
        report.failed,
        [(sources[0].clone(), why.clone()), (sources[1].clone(), why)]
    );
    assert!(report.finished.is_empty());
    assert!(!dir.join("out").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_archive_swapped_for_a_smaller_one_fails_the_items_it_lacks() {
    let dir = scratch("extract-swapped");
    let smaller = dir.join("smaller");
    fs::create_dir(&smaller).unwrap();
    for ext in ["7z", "tar"] {
        let name = format!("a.{ext}");
        let items: &[(&str, &[u8])] = &[("a.txt", b"a"), ("b.txt", b"b"), ("c.txt", b"c")];
        let archive = make(&dir, &name, items);
        let (size, date) = (fs::metadata(&archive).unwrap().len(), modified(&archive));
        // Planning goes by this table of contents, read while the archive held three items.
        count(&archive).unwrap();
        let mut bytes = fs::read(make(&smaller, &name, &items[..1])).unwrap();
        assert!(bytes.len() < size as usize);
        // Zeros after its end, so it has the size and date the table of contents was read at.
        bytes.resize(size as usize, 0);
        fs::write(&archive, bytes).unwrap();
        let file = fs::File::options().write(true).open(&archive).unwrap();
        file.set_modified(date).unwrap();
        drop(file);
        let into = dir.join(format!("out-{ext}"));

        let report = whole(&archive, &into, Clash::Ask);

        let gone = Problem::Unreadable(archive.clone(), t!("archive-cut-short"));
        let why = error_text(&io::Error::other(gone));
        assert_eq!(
            report.failed,
            [
                (archive.join("b.txt"), why.clone()),
                (archive.join("c.txt"), why)
            ],
            "{ext}"
        );
        assert_eq!(fs::read(into.join("a").join("a.txt")).unwrap(), b"a");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn hostile_names_write_nothing_outside() {
    let dir = scratch("extract-hostile");
    let hostile: &[(&str, &[u8])] = &[
        ("../up.txt", b"x"),
        ("/abs.txt", b"x"),
        ("C:\\drive.txt", b"x"),
        ("a/../../climb.txt", b"x"),
        ("a\\..\\..\\back.txt", b"x"),
        ("ok.txt", b"x"),
    ];
    for ext in ["zip", "7z", "tar"] {
        let work = dir.join(ext);
        fs::create_dir(&work).unwrap();
        let archive = make(&work, &format!("h.{ext}"), hostile);
        let into = work.join("out");

        let report = whole(&archive, &into, Clash::Ask);

        assert_eq!(names(&into), ["ok.txt"], "{ext}");
        assert_eq!(names(&work), [format!("h.{ext}"), "out".into()], "{ext}");
        assert_eq!(
            report.failed,
            [(archive.clone(), t!("extract-unsafe-names", count = 5))],
            "{ext}"
        );
        assert!(report.finished.is_empty(), "{ext}");
    }
    assert_eq!(names(&dir), ["7z", "tar", "zip"]);
    fs::remove_dir_all(&dir).unwrap();
}

/// As `tar -cf x.tar .` writes it.
#[test]
fn a_tar_whose_names_start_at_dot_leaves_nothing_out() {
    let dir = scratch("extract-dot");
    let archive = make(&dir, "d.tar", &[("./", b""), ("./a.txt", b"a")]);
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(fs::read(into.join("a.txt")).unwrap(), b"a");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_that_a_later_entry_writes_through_writes_nothing_outside() {
    let dir = scratch("extract-write-through");
    let archive = make(
        &dir,
        "l.tar",
        &[("link -> ../outside", b""), ("link/x.txt", b"x")],
    );
    fs::create_dir(dir.join("outside")).unwrap();
    let into = dir.join("out");

    whole(&archive, &into, Clash::Ask);

    assert!(names(&dir.join("outside")).is_empty());
    let link = into.join("link");
    assert!(link.symlink_metadata().unwrap().is_dir());
    assert!(link.join("x.txt").symlink_metadata().unwrap().is_file());
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_inside_is_made_and_one_outside_is_reported() {
    let dir = scratch("extract-links");
    for ext in ["zip", "7z", "tar"] {
        let archive = make(
            &dir,
            &format!("l.{ext}"),
            &[
                ("a.txt", b"x"),
                ("in -> a.txt", b""),
                ("up -> ../l/a.txt", b""),
                ("out -> ../../x", b""),
            ],
        );
        let into = dir.join(format!("out-{ext}"));

        let report = whole(&archive, &into, Clash::Ask);

        let folder = into.join("l");
        assert_eq!(
            fs::read_link(folder.join("in")).unwrap(),
            Path::new("a.txt")
        );
        assert_eq!(fs::read(folder.join("up")).unwrap(), b"x", "{ext}");
        assert!(folder.join("out").symlink_metadata().is_err(), "{ext}");
        assert_eq!(
            report.failed,
            [(archive.join("out"), t!("extract-link-outside"))],
            "{ext}"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_out_through_another_link_is_reported() {
    let dir = scratch("extract-link-chain");
    // Followed, l2 goes through l1 to `out`, up once more to `dir`, then to `x`.
    let archive = make(
        &dir,
        "c.tar",
        &[("top/l1 -> ..", b""), ("top/l2 -> l1/../x", b"")],
    );
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    let top = into.join("top");
    assert_eq!(fs::read_link(top.join("l1")).unwrap(), Path::new(".."));
    assert!(top.join("l2").symlink_metadata().is_err());
    assert_eq!(
        report.failed,
        [(archive.join("top").join("l2"), t!("extract-link-outside"))]
    );
    assert_eq!(names(&dir), ["c.tar", "out"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn replacing_a_link_writes_nothing_where_it_leads() {
    let dir = scratch("extract-replace-link");
    let archive = make(&dir, "a.zip", &[("docs/a.txt", b"new")]);
    let elsewhere = dir.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("a.txt"), "old").unwrap();
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    let docs = into.join("docs");
    std::os::unix::fs::symlink("../elsewhere", &docs).unwrap();

    let report = whole(&archive, &into, Clash::Overwrite);

    let went = unbin(&docs);
    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&elsewhere), ["a.txt"]);
    assert_eq!(fs::read(elsewhere.join("a.txt")).unwrap(), b"old");
    assert!(docs.symlink_metadata().unwrap().is_dir());
    assert_eq!(fs::read(docs.join("a.txt")).unwrap(), b"new");
    assert!(went, "the link went to the bin");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn links_are_reported_not_made_on_windows() {
    let dir = scratch("extract-links-windows");
    let archive = make(&dir, "l.zip", &[("a.txt", b"x"), ("in -> a.txt", b"")]);
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    assert_eq!(
        report.failed,
        [(archive.join("in"), t!("extract-link-windows"))]
    );
    assert_eq!(names(&into.join("l")), ["a.txt"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_hard_link_is_made_to_the_file_extracted_with_it() {
    let dir = scratch("extract-hard-link");
    let archive = make(&dir, "l.tar", &[("a.txt", b"x"), ("h => a.txt", b"")]);
    let into = dir.join("out");
    let alone = dir.join("alone");

    let report = whole(&archive, &into, Clash::Ask);
    let report_alone = run(&[archive.join("h")], &[alone.join("h")], Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(fs::read(into.join("l").join("h")).unwrap(), b"x");
    assert_eq!(
        report_alone.failed,
        [(archive.join("h"), t!("extract-hard-link-missing"))]
    );
    assert!(!alone.join("h").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn modes_are_kept() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("extract-modes");
    for ext in ["zip", "7z", "tar"] {
        let archive = make(&dir, &format!("m.{ext}"), &[("run.sh 0o755", b"")]);
        let into = dir.join(format!("out-{ext}"));

        whole(&archive, &into, Clash::Ask);

        let mode = fs::metadata(into.join("run.sh"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755, "{ext}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn stored_modes_follow_the_umask() {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = scratch("extract-umask");
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    // What the umask leaves of every bit, read without changing it.
    let probe = dir.join("probe");
    fs::DirBuilder::new().mode(0o777).create(&probe).unwrap();
    let allowed = mode(&probe);
    let items: &[(&str, &[u8])] = &[
        ("u/ 0o777", b""),
        ("u/run.sh 0o777", b"x"),
        ("u/ro.txt 0o444", b"r"),
    ];
    let archive = make(&dir, "u.tar", items);
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(mode(&into.join("u")), allowed);
    assert_eq!(mode(&into.join("u").join("run.sh")), allowed);
    assert_eq!(mode(&into.join("u").join("ro.txt")), 0o444 & allowed);
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_read_only_folder_gets_its_mode_after_its_contents() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("extract-read-only");
    let archive = make(&dir, "ro.tar", &[("ro/ 0o555", b""), ("ro/a.txt", b"a")]);
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    let ro = into.join("ro");
    let mode = fs::metadata(&ro).unwrap().permissions().mode();
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(mode & 0o777, 0o555);
    assert_eq!(fs::read(ro.join("a.txt")).unwrap(), b"a");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(windows)]
#[test]
fn names_windows_cant_hold_fail_alone() {
    let dir = scratch("extract-windows-names");
    let archive = make(
        &dir,
        "n.zip",
        &[
            ("con.txt", b"1"),
            ("ab:c", b"2"),
            ("x.", b"3"),
            ("ok.txt", b"4"),
        ],
    );
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    let mut failed: Vec<PathBuf> = report.failed.iter().map(|(p, _)| p.clone()).collect();
    failed.sort();
    assert_eq!(
        failed,
        [
            archive.join("ab:c"),
            archive.join("con.txt"),
            archive.join("x.")
        ]
    );
    assert_eq!(names(&into.join("n")), ["ok.txt"]);
    assert_eq!(fs::read(into.join("n").join("ok.txt")).unwrap(), b"4");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn names_differing_only_in_case_clash() {
    let dir = scratch("extract-case");
    let archive = make(&dir, "c.zip", &[("README", b"upper"), ("readme", b"lower")]);
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    let folder = into.join("c");
    assert_eq!(names(&folder), ["README"]);
    assert_eq!(fs::read(folder.join("README")).unwrap(), b"upper");
    assert!(
        matches!(report.conflicts.as_slice(), [c] if c.source == archive.join("readme")),
        "{report:?}"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn names_differing_only_in_case_clash_inside_a_replacement() {
    let dir = scratch("extract-case-replace");
    let archive = make(
        &dir,
        "c.zip",
        &[("docs/README", b"upper"), ("docs/readme", b"lower")],
    );
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    let docs = into.join("docs");
    fs::write(&docs, "old").unwrap();

    let report = whole(&archive, &into, Clash::Overwrite);

    // The replaced twin is in the bin under whichever spelling the system records.
    let temp = into.join("docs.spud-tmp");
    unbin(&temp.join("README"));
    unbin(&temp.join("readme"));
    let went = unbin(&docs);
    assert!(!report.has_problems(), "{report:?}");
    assert_eq!(names(&into), ["docs"], "no temporary copy left");
    assert_eq!(names(&docs).len(), 1);
    assert_eq!(fs::read(docs.join("readme")).unwrap(), b"lower");
    assert!(went, "the old file went to the bin");
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(any(windows, target_os = "macos"))]
#[test]
fn the_internet_mark_reaches_every_file() {
    let dir = scratch("extract-mark");
    let items: &[(&str, &[u8])] = &[
        ("a.txt", b"a"),
        ("docs/b.txt", b"b"),
        ("ro.txt 0o444", b"r"),
    ];
    let archive = make(&dir, "m.zip", items);
    #[cfg(windows)]
    let (mark, mark_of) = {
        use super::super::tests::zone;
        let mark = b"[ZoneTransfer]\r\nZoneId=3\r\n";
        fs::write(zone(&archive), mark).unwrap();
        (mark, |path: &Path| fs::read(zone(path)).unwrap())
    };
    #[cfg(target_os = "macos")]
    let (mark, mark_of) = {
        let mark = b"0081;0;spud;";
        let flags = rustix::fs::XattrFlags::empty();
        rustix::fs::setxattr(archive.as_path(), "com.apple.quarantine", mark, flags).unwrap();
        (mark, |path: &Path| {
            let mut mark = [0; 64];
            let len = rustix::fs::getxattr(path, "com.apple.quarantine", &mut mark[..]).unwrap();
            mark[..len].to_vec()
        })
    };
    let into = dir.join("out");

    whole(&archive, &into, Clash::Ask);

    let folder = into.join("m");
    assert_eq!(mark_of(&folder.join("a.txt")), mark);
    assert_eq!(mark_of(&folder.join("docs").join("b.txt")), mark);
    // macOS sets a mark only on a file its owner can write.
    assert_eq!(mark_of(&folder.join("ro.txt")), mark);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_locked_item_without_its_password_fails_as_needing_one() {
    let dir = scratch("extract-locked");
    let archive = secret(&dir, "s.zip");
    let into = dir.join("out");

    let report = whole(&archive, &into, Clash::Ask);

    let why = error_text(&io::Error::other(Problem::NeedsPassword(archive.clone())));
    assert_eq!(report.failed, [(archive.join("s.txt"), why)]);
    assert!(!into.join("s.txt").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cancelling_mid_file_leaves_no_partial_file() {
    let dir = scratch("extract-cancel");
    let archive = make(&dir, "a.zip", &[("big.bin", &[7; 3 << 20])]);
    let into = dir.join("out");
    let progress = Arc::new(Progress::default());
    progress.paused.store(true, Relaxed);
    let job = {
        let (archive, into, progress) = (archive.clone(), into.clone(), progress.clone());
        thread::spawn(move || {
            transfer::run(
                &[archive],
                &[into],
                Transfer::Extract,
                Clash::Ask,
                false,
                &progress,
            )
        })
    };
    let file = into.join("big.bin");
    let start = Instant::now();
    while !file.exists() {
        assert!(start.elapsed() < Duration::from_secs(10), "no file");
        thread::sleep(Duration::from_millis(10));
    }

    progress.cancelled.store(true, Relaxed);
    let report = job.join().unwrap();

    assert!(report.cancelled);
    assert!(!file.exists());
    assert!(report.finished.is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cancelling_a_replacement_keeps_the_old_item() {
    let dir = scratch("extract-cancel-replace");
    let archive = make(&dir, "a.zip", &[("docs/a.txt", b"new")]);
    let into = dir.join("out");
    fs::create_dir(&into).unwrap();
    fs::write(into.join("docs"), "old").unwrap();
    let progress = Arc::new(Progress::default());
    progress.paused.store(true, Relaxed);
    let job = {
        let (archive, into, progress) = (archive.clone(), into.clone(), progress.clone());
        thread::spawn(move || {
            transfer::run(
                &[archive],
                &[into],
                Transfer::Extract,
                Clash::Overwrite,
                false,
                &progress,
            )
        })
    };
    // The folder replacing `docs` is made before its file is written, which waits.
    let start = Instant::now();
    while *progress.current.lock().unwrap() != "a.txt" {
        assert!(start.elapsed() < Duration::from_secs(10), "no file");
        thread::sleep(Duration::from_millis(10));
    }

    progress.cancelled.store(true, Relaxed);
    let report = job.join().unwrap();

    assert!(report.cancelled);
    assert_eq!(fs::read(into.join("docs")).unwrap(), b"old");
    assert_eq!(names(&into), ["docs"], "no temporary copy left");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn stems_drop_only_the_archive_ending() {
    assert_eq!(stem("photos.tar.gz"), "photos");
    assert_eq!(stem("notes.txt.gz"), "notes.txt");
    assert_eq!(stem("X.ZIP"), "X");
}

#[test]
fn locked_under_finds_an_encrypted_item_in_a_folder() {
    use std::io::Write as _;
    let dir = scratch("extract-locked-under");
    let zip = dir.join("a.zip");
    let mut writer = zip::ZipWriter::new(fs::File::create(&zip).unwrap());
    let plain = zip::write::SimpleFileOptions::default();
    writer.start_file("docs/plain.txt", plain).unwrap();
    writer.write_all(b"open").unwrap();
    let locked = plain.with_aes_encryption(zip::AesMode::Aes256, "secret");
    writer.start_file("docs/secret.txt", locked).unwrap();
    writer.write_all(b"hush").unwrap();
    writer.finish().unwrap();
    let docs = [zip.join("docs")];

    assert_eq!(locked_under(&docs).unwrap(), Some(zip.clone()));
    assert!(try_password(&zip, "secret").unwrap());
    assert_eq!(locked_under(&docs).unwrap(), None);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn locked_under_leaves_a_whole_tar_unread() {
    let dir = scratch("extract-locked-under-tar");
    let archive = make(&dir, "a.tar.gz", &[("a.txt", &[b'a'; 10_000])]);
    let mut bytes = fs::read(&archive).unwrap();
    // Past gzip's 10-byte header, so only reading the stream finds it broken.
    bytes[10..].fill(0xff);
    fs::write(&archive, bytes).unwrap();

    let locked = locked_under(std::slice::from_ref(&archive));

    assert_eq!(locked.unwrap(), None);
    assert!(count(&archive).is_err(), "reading it fails");
    fs::remove_dir_all(&dir).unwrap();
}
