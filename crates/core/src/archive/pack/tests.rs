use super::super::tests::{dated, scratch};
use crate::{
    Sort,
    archive::list,
    transfer::{self, Clash, Progress, Report, Transfer},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn pack(sources: &[PathBuf], archive: &Path) -> Report {
    transfer::run(
        sources,
        &[archive.to_path_buf()],
        Transfer::Pack,
        Clash::Skip,
        false,
        &Progress::default(),
    )
}

/// Extracts the whole of `archive` into the folder `into`.
fn extract(archive: &Path, into: &Path) -> Report {
    transfer::run(
        &[archive.to_path_buf()],
        &[into.to_path_buf()],
        Transfer::Extract,
        Clash::Ask,
        false,
        &Progress::default(),
    )
}

/// The names in the folder `dir` inside an archive, hidden ones included.
fn listed(dir: &Path) -> Vec<String> {
    let entries = list(dir, Sort::default(), true).unwrap();
    entries.into_iter().map(|e| e.name).collect()
}

/// A folder `dir/src` holding `a.txt`.
fn src_with_a(dir: &Path) -> PathBuf {
    let src = dir.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("a.txt"), "a").unwrap();
    src
}

/// Makes the file at `path` unreadable: on unix by taking away its permissions, on Windows by
/// holding it open with no sharing, for as long as the handle this returns lives.
fn unreadable(path: &Path) -> Option<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        None
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let opened = fs::OpenOptions::new().read(true).share_mode(0).open(path);
        Some(opened.unwrap())
    }
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

/// Starts packing `sources` into `archive` on a thread of its own, and pauses the job once it has
/// read its first bytes.
fn paused_after_first_read(
    sources: &[PathBuf],
    archive: &Path,
) -> (Arc<Progress>, JoinHandle<Report>) {
    let progress = Arc::new(Progress::default());
    let job = {
        let (sources, archive) = (sources.to_vec(), archive.to_path_buf());
        let progress = progress.clone();
        thread::spawn(move || {
            transfer::run(
                &sources,
                &[archive],
                Transfer::Pack,
                Clash::Skip,
                false,
                &progress,
            )
        })
    };
    let start = Instant::now();
    // Spinning, not sleeping, pauses the job while it is still on its first file: pausing it
    // before it starts would stop it in the walk, before any read.
    while progress.done.load(Relaxed) == 0 {
        assert!(start.elapsed() < Duration::from_secs(10), "no progress");
        std::hint::spin_loop();
    }
    progress.paused.store(true, Relaxed);
    (progress, job)
}

/// `len` bytes that barely compress, so packing them takes a while.
fn noise(len: usize) -> Vec<u8> {
    let mut x = 1u32;
    let mut xorshift = || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    };
    (0..len).map(|_| xorshift()).collect()
}

const ENDINGS: [&str; 4] = [".zip", ".tar.gz", ".tar.zst", ".7z"];

#[test]
fn each_format_round_trips_names_folders_and_dates() {
    let dir = scratch("pack-round-trip");
    let src = dir.join("src");
    fs::create_dir_all(src.join("🙂")).unwrap();
    fs::create_dir(src.join("empty")).unwrap();
    let file = src.join("звіт 1.txt");
    fs::write(&file, "hi").unwrap();
    // An even second, as zip stores dates in two-second steps.
    let date = dated() + Duration::from_secs(2);
    let opened = fs::File::options().write(true).open(&file).unwrap();
    opened.set_modified(date).unwrap();
    drop(opened);
    fs::write(src.join("🙂").join(".hidden"), "h").unwrap();
    for ending in ENDINGS {
        let archive = dir.join("out").join(format!("src{ending}"));
        let into = dir.join(format!("out2{ending}"));

        let report = pack(std::slice::from_ref(&src), &archive);
        let extracted = extract(&archive, &into);

        let got = into.join("src");
        assert!(!extracted.has_problems(), "{ending}: {extracted:?}");
        assert_eq!(fs::read(got.join("звіт 1.txt")).unwrap(), b"hi", "{ending}");
        assert_eq!(modified(&got.join("звіт 1.txt")), date, "{ending}");
        assert_eq!(
            fs::read(got.join("🙂").join(".hidden")).unwrap(),
            b"h",
            "{ending}"
        );
        assert_eq!(
            fs::read_dir(got.join("empty")).unwrap().count(),
            0,
            "{ending}"
        );
        assert!(report.failed.is_empty(), "{ending}: {report:?}");
        assert_eq!(report.finished, std::slice::from_ref(&src), "{ending}");
        assert!(
            matches!(report.placed.as_slice(),
                [p] if p.source == src && p.dest == archive && !p.replaced),
            "{ending}: {:?}",
            report.placed
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_keeps_its_mode_and_date() {
    use std::os::unix::fs::PermissionsExt;
    let dir = scratch("pack-folder-mode");
    let src = src_with_a(&dir);
    fs::set_permissions(&src, fs::Permissions::from_mode(0o700)).unwrap();
    // An even second, as zip stores dates in two-second steps.
    let date = dated() + Duration::from_secs(2);
    fs::File::open(&src).unwrap().set_modified(date).unwrap();
    for ending in ENDINGS {
        let archive = dir.join(format!("src{ending}"));
        let into = dir.join(format!("out{ending}"));

        pack(std::slice::from_ref(&src), &archive);
        extract(&archive, &into);

        let got = into.join("src");
        let mode = fs::metadata(&got).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "{ending}");
        assert_eq!(modified(&got), date, "{ending}");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn links_are_kept_in_zip_and_tar_and_followed_in_7z() {
    let dir = scratch("pack-links");
    let src = src_with_a(&dir);
    std::os::unix::fs::symlink("a.txt", src.join("l")).unwrap();
    std::os::unix::fs::symlink(".", src.join("up")).unwrap();
    for ending in ENDINGS {
        let archive = dir.join("out").join(format!("src{ending}"));
        let into = dir.join(format!("out2{ending}"));

        let report = pack(std::slice::from_ref(&src), &archive);
        extract(&archive, &into);

        let got = into.join("src");
        if ending == ".7z" {
            assert!(!got.join("l").symlink_metadata().unwrap().is_symlink());
            assert_eq!(fs::read(got.join("l")).unwrap(), b"a");
            assert!(got.join("up").symlink_metadata().is_err());
            assert_eq!(
                report.failed,
                [(src.join("up"), crate::t!("pack-link-loop"))]
            );
        } else {
            assert_eq!(
                fs::read_link(got.join("l")).unwrap(),
                Path::new("a.txt"),
                "{ending}"
            );
            assert_eq!(
                fs::read_link(got.join("up")).unwrap(),
                Path::new("."),
                "{ending}"
            );
            assert!(report.failed.is_empty(), "{ending}: {report:?}");
        }
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn packing_a_folder_into_itself_leaves_the_new_archive_out() {
    let dir = scratch("pack-into-itself");
    let src = src_with_a(&dir);
    let archive = src.join("src.zip");

    let report = pack(std::slice::from_ref(&src), &archive);

    assert_eq!(listed(&archive.join("src")), ["a.txt"]);
    assert!(report.failed.is_empty(), "{report:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_unreadable_file_is_left_out_and_reported() {
    let dir = scratch("pack-unreadable");
    let src = src_with_a(&dir);
    let b = src.join("b.txt");
    fs::write(&b, "b").unwrap();
    let held = unreadable(&b);
    for ending in [".zip", ".7z"] {
        let archive = dir.join(format!("a{ending}"));

        let report = pack(std::slice::from_ref(&src), &archive);

        let failed: Vec<&PathBuf> = report.failed.iter().map(|(path, _)| path).collect();
        assert_eq!(failed, [&b], "{ending}");
        assert!(report.finished.is_empty(), "{ending}: {report:?}");
        assert_eq!(listed(&archive.join("src")), ["a.txt"], "{ending}");
    }
    drop(held);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn nothing_packed_makes_no_archive() {
    let dir = scratch("pack-nothing");
    let src = dir.join("src");
    fs::create_dir(&src).unwrap();
    let b = src.join("b.txt");
    fs::write(&b, "b").unwrap();
    let held = unreadable(&b);
    let out = dir.join("out");
    for ending in [".zip", ".7z"] {
        let archive = out.join(format!("a{ending}"));

        let report = pack(std::slice::from_ref(&b), &archive);

        let failed: Vec<&PathBuf> = report.failed.iter().map(|(path, _)| path).collect();
        assert_eq!(failed, [&b], "{ending}");
        assert!(report.placed.is_empty(), "{ending}: {report:?}");
        assert!(
            fs::read_dir(&out).unwrap().next().is_none(),
            "{ending}: no archive, no temp"
        );
    }
    drop(held);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn seven_z_packs_small_files_together() {
    let dir = scratch("pack-solid");
    let src = dir.join("src");
    fs::create_dir(&src).unwrap();
    let mut text = String::new();
    for line in 0.. {
        let next = format!("line {line} of the same text\n");
        if text.len() + next.len() > 1024 {
            break;
        }
        text.push_str(&next);
    }
    for n in 0..500 {
        fs::write(src.join(format!("{n}.txt")), &text).unwrap();
    }
    let archive = dir.join("a.7z");

    let report = pack(std::slice::from_ref(&src), &archive);

    assert!(report.failed.is_empty(), "{report:?}");
    let size = fs::metadata(&archive).unwrap().len();
    assert!(size < 16 << 10, "{size} bytes");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_leftover_temp_is_passed_over_and_kept() {
    let dir = scratch("pack-leftover");
    let src = src_with_a(&dir);
    let out = dir.join("out");
    fs::create_dir(&out).unwrap();
    let leftover = out.join("a.zip.spud-tmp");
    fs::write(&leftover, "old").unwrap();
    let archive = out.join("a.zip");

    let report = pack(std::slice::from_ref(&src), &archive);

    assert!(report.failed.is_empty(), "{report:?}");
    assert_eq!(listed(&archive.join("src")), ["a.txt"]);
    assert_eq!(fs::read(&leftover).unwrap(), b"old");
    let mut names: Vec<_> = fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    names.sort();
    assert_eq!(names, ["a.zip", "a.zip.spud-tmp"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_taken_name_fails_and_is_left_as_it_was() {
    let dir = scratch("pack-taken");
    let src = src_with_a(&dir);
    let out = dir.join("out");
    fs::create_dir(&out).unwrap();
    let archive = out.join("a.zip");
    fs::write(&archive, "old").unwrap();

    let report = pack(std::slice::from_ref(&src), &archive);

    let failed: Vec<&PathBuf> = report.failed.iter().map(|(path, _)| path).collect();
    assert_eq!(failed, [&src]);
    assert_eq!(fs::read(&archive).unwrap(), b"old");
    assert!(!out.join("a.zip.spud-tmp").exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_name_taken_while_packing_is_left_as_it_was() {
    let dir = scratch("pack-taken-late");
    let big = dir.join("big");
    fs::write(&big, vec![7; 8 << 20]).unwrap();
    let archive = dir.join("out").join("a.zip");
    let (progress, job) = paused_after_first_read(std::slice::from_ref(&big), &archive);

    fs::write(&archive, "old").unwrap();
    progress.paused.store(false, Relaxed);
    let report = job.join().unwrap();

    let failed: Vec<&PathBuf> = report.failed.iter().map(|(path, _)| path).collect();
    assert_eq!(failed, [&big]);
    assert_eq!(fs::read(&archive).unwrap(), b"old");
    assert_eq!(fs::read_dir(dir.join("out")).unwrap().count(), 1, "no temp");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cancelling_mid_file_leaves_no_archive_and_no_temp() {
    let dir = scratch("pack-cancel");
    let src = dir.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("big"), vec![7; 8 << 20]).unwrap();
    let archive = dir.join("out").join("a.zip");
    let temp = dir.join("out").join("a.zip.spud-tmp");
    let (progress, job) = paused_after_first_read(&[src], &archive);
    assert!(temp.exists());

    progress.cancelled.store(true, Relaxed);
    let report = job.join().unwrap();

    assert!(report.cancelled);
    assert!(progress.done.load(Relaxed) < 8 << 20, "it stopped mid-file");
    assert!(!archive.exists());
    assert!(!temp.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn missing_folders_are_made_and_reported() {
    let dir = scratch("pack-made");
    let src = src_with_a(&dir);
    let out = dir.join("out");
    fs::create_dir(&out).unwrap();
    let new = out.join("new");
    let archive = new.join("deeper").join("a.zip");

    let report = pack(std::slice::from_ref(&src), &archive);

    assert_eq!(report.made, [new.clone(), new.join("deeper")]);
    assert!(archive.exists());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_date_before_1970_goes_in_a_tar_as_1970() {
    let dir = scratch("pack-1965");
    let src = src_with_a(&dir);
    // 1965-01-01 00:00:00 UTC.
    let date = UNIX_EPOCH - Duration::from_secs(157_766_400);
    let opened = fs::File::options().write(true).open(src.join("a.txt"));
    opened.unwrap().set_modified(date).unwrap();
    let archive = dir.join("a.tar.gz");
    let into = dir.join("out");

    let report = pack(std::slice::from_ref(&src), &archive);
    let extracted = extract(&archive, &into);

    assert!(report.failed.is_empty(), "{report:?}");
    assert!(!extracted.has_problems(), "{extracted:?}");
    assert_eq!(modified(&into.join("src").join("a.txt")), UNIX_EPOCH);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_file_that_ends_early_fails_the_pack_alone() {
    let dir = scratch("pack-ends-early");
    let (a, b) = (dir.join("a.bin"), dir.join("b.txt"));
    fs::write(&a, noise(256 << 10)).unwrap();
    fs::write(&b, "b").unwrap();
    let out = dir.join("out");
    // A 7z reads its files once the walk is done, so b's size is taken before a is read.
    let archive = out.join("a.7z");
    let (progress, job) = paused_after_first_read(&[a, b.clone()], &archive);

    fs::write(&b, "").unwrap();
    progress.paused.store(false, Relaxed);
    let report = job.join().unwrap();

    let failed: Vec<&PathBuf> = report.failed.iter().map(|(path, _)| path).collect();
    assert_eq!(failed, [&b]);
    assert!(report.placed.is_empty(), "{report:?}");
    assert!(
        fs::read_dir(&out).unwrap().next().is_none(),
        "no archive, no temp"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_job_cancelled_before_it_starts_reads_nothing_and_leaves_nothing() {
    let dir = scratch("pack-cancelled");
    let src = dir.join("src");
    fs::create_dir_all(src.join("empty")).unwrap();
    fs::write(src.join("none.txt"), "").unwrap();
    let file = dir.join("file.txt");
    fs::write(&file, "bytes").unwrap();
    let out = dir.join("out");
    fs::create_dir(&out).unwrap();
    for ending in ENDINGS {
        let progress = Progress::default();
        progress.cancelled.store(true, Relaxed);

        let report = transfer::run(
            &[src.clone(), file.clone()],
            &[out.join(format!("a{ending}"))],
            Transfer::Pack,
            Clash::Skip,
            false,
            &progress,
        );

        assert!(report.cancelled, "{ending}");
        assert_eq!(progress.done.load(Relaxed), 0, "{ending}: nothing read");
        assert!(
            fs::read_dir(&out).unwrap().next().is_none(),
            "{ending}: no archive, no temp"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}
