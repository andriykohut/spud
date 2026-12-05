//! Comparing two files by content, for the compare view. Text is compared
//! line by line into a patch that carries every line of both files, so the
//! view can fold the unchanged runs and still unfold all of them. Anything
//! else, a file with a NUL byte or one too big to show as text, is compared
//! byte for byte, which says only whether the files match and where they
//! first part.

use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::Duration,
};

use similar::TextDiff;

/// The biggest file compared as text, the most quick preview shows.
pub const MAX_TEXT: u64 = 2 * 1024 * 1024;
/// How much of each file a byte comparison reads at a time.
const CHUNK: u64 = 64 * 1024;
/// How long the line comparison looks for the smallest set of changes
/// before it settles for a quicker, coarser one.
const DIFF_TIME: Duration = Duration::from_secs(2);

/// How two files compare.
#[derive(Debug, PartialEq)]
pub enum Compared {
    /// Their text differs: a unified patch from the first file to the
    /// second, headed with their names, that holds every line of both.
    Patch(String),
    /// Their text is the same; `line_endings` when the files still differ,
    /// one ending its lines in CRLF where the other has LF.
    SameText { line_endings: bool },
    /// Compared byte for byte: the offset of the first byte that differs,
    /// or `None` when the files are identical.
    Bytes(Option<u64>),
}

/// Compares the files at `a` and `b`. Stops with an `Interrupted` error once
/// `stop` is set.
pub fn compare(a: &Path, b: &Path, stop: &AtomicBool) -> io::Result<Compared> {
    let (Some(old), Some(new)) = (text(a)?, text(b)?) else {
        return first_difference(a, b, stop).map(Compared::Bytes);
    };
    let (old_lf, new_lf) = (lf_endings(&old), lf_endings(&new));
    if old_lf == new_lf {
        return Ok(Compared::SameText {
            line_endings: old != new,
        });
    }
    let (old_text, new_text) = (
        String::from_utf8_lossy(&old_lf),
        String::from_utf8_lossy(&new_lf),
    );
    // Bytes that aren't UTF-8 all read as U+FFFD, so files that differ only in those have no
    // line to show the change on.
    if old_text == new_text {
        return first_difference(a, b, stop).map(Compared::Bytes);
    }
    let every_line = old_text.lines().count().max(new_text.lines().count());
    let patch = TextDiff::configure()
        .timeout(DIFF_TIME)
        .diff_lines(old_text.as_ref(), new_text.as_ref())
        .unified_diff()
        .context_radius(every_line)
        .header(&name(a), &name(b))
        .to_string();
    Ok(Compared::Patch(patch))
}

/// The bytes of the file at `path`, if it can be compared as text: at most
/// [`MAX_TEXT`] of them, none of them NUL.
fn text(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_TEXT + 1)
        .read_to_end(&mut bytes)?;
    // Text never holds a NUL byte; nearly every binary format does early on.
    Ok((bytes.len() as u64 <= MAX_TEXT && !bytes.contains(&0)).then_some(bytes))
}

/// `bytes` with each CRLF line ending turned into LF.
fn lf_endings(bytes: &[u8]) -> Vec<u8> {
    let mut lf = Vec::with_capacity(bytes.len());
    let mut rest = bytes.iter().peekable();
    while let Some(&byte) = rest.next() {
        if byte != b'\r' || rest.peek() != Some(&&b'\n') {
            lf.push(byte);
        }
    }
    lf
}

/// The offset of the first byte where the files at `a` and `b` differ, a
/// shorter file's end included; `None` when they're identical.
fn first_difference(a: &Path, b: &Path, stop: &AtomicBool) -> io::Result<Option<u64>> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut a_chunk, mut b_chunk) = (Vec::new(), Vec::new());
    let mut at = 0;
    loop {
        if stop.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        a_chunk.clear();
        b_chunk.clear();
        (&mut a).take(CHUNK).read_to_end(&mut a_chunk)?;
        (&mut b).take(CHUNK).read_to_end(&mut b_chunk)?;
        let same = a_chunk.iter().zip(&b_chunk).take_while(|(x, y)| x == y);
        let same = same.count();
        if same < a_chunk.len().max(b_chunk.len()) {
            return Ok(Some(at + same as u64));
        }
        if a_chunk.is_empty() {
            return Ok(None);
        }
        at += a_chunk.len() as u64;
    }
}

fn name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use std::{fs, path::PathBuf};

    use super::*;

    /// A folder for one test, removed when dropped.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Writes `a` and `b` into a folder for `test` as a.txt and b.txt and compares them.
    fn compared(test: &str, a: &[u8], b: &[u8]) -> Compared {
        let dir = std::env::temp_dir().join(format!("spud-compare-{}-{test}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let scratch = Scratch(dir);
        let (a_path, b_path) = (scratch.0.join("a.txt"), scratch.0.join("b.txt"));
        fs::write(&a_path, a).unwrap();
        fs::write(&b_path, b).unwrap();
        compare(&a_path, &b_path, &AtomicBool::new(false)).unwrap()
    }

    #[test]
    fn text_that_differs_is_a_patch_holding_every_line() {
        let a: String = (1..=10).map(|n| format!("{n}\n")).collect();
        let b = a.replace("5\n", "five\n");
        let Compared::Patch(patch) = compared("patch", a.as_bytes(), b.as_bytes()) else {
            panic!("not a patch");
        };
        assert!(patch.starts_with("--- a.txt\n+++ b.txt\n"), "{patch}");
        assert!(patch.contains("-5\n+five\n"), "{patch}");
        assert!(patch.contains(" 1\n") && patch.contains(" 10\n"), "{patch}");
    }

    #[test]
    fn the_same_text_is_said_to_be() {
        assert_eq!(
            compared("same", b"a\nb\n", b"a\nb\n"),
            Compared::SameText {
                line_endings: false
            }
        );
    }

    #[test]
    fn text_differing_only_in_line_endings_says_so() {
        assert_eq!(
            compared("endings", b"a\r\nb\r\n", b"a\nb\n"),
            Compared::SameText { line_endings: true }
        );
    }

    #[test]
    fn files_that_arent_text_give_the_first_byte_that_differs() {
        assert_eq!(
            compared("binary", b"ab\0cd", b"ab\0xd"),
            Compared::Bytes(Some(3))
        );
        assert_eq!(
            compared("binary-same", b"ab\0cd", b"ab\0cd"),
            Compared::Bytes(None)
        );
        assert_eq!(
            compared("binary-short", b"ab\0", b"ab\0cd"),
            Compared::Bytes(Some(3))
        );
    }

    #[test]
    fn text_too_big_to_show_is_compared_byte_for_byte() {
        let big = vec![b'x'; MAX_TEXT as usize + 1];
        let mut changed = big.clone();
        changed[CHUNK as usize + 7] = b'y';
        let at = CHUNK + 7;
        assert_eq!(compared("big", &big, &changed), Compared::Bytes(Some(at)));
    }

    #[test]
    fn text_differing_only_in_bytes_that_arent_utf8_is_compared_byte_for_byte() {
        // "й" and "ц" in Windows-1251.
        assert_eq!(
            compared("not-utf8", b"\xe9\n", b"\xf6\n"),
            Compared::Bytes(Some(0))
        );
    }
}
