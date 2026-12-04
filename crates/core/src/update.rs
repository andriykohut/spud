//! Whether spud should tell its user of a newer release: reading the version
//! a release's tag names, and comparing it with the running version and the
//! one the user chose to hide.

use std::fmt;

/// A release's version, `MAJOR.MINOR.PATCH`, ordered part by part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl Version {
    /// The version written as `text`, three whole numbers joined by dots
    /// (`0.3.0`); `None` for anything else.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.').map(|part| {
            // `u64::from_str` alone would also take a leading `+`.
            part.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| part.parse().ok())?
        });
        let version = Version {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
        };
        parts.next().is_none().then_some(version)
    }

    /// The version a release tag names, `v` and then [`Version::parse`]'s
    /// form (`v0.3.0`); `None` for any other tag.
    pub fn from_tag(tag: &str) -> Option<Version> {
        Version::parse(tag.strip_prefix('v')?)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Whether to tell of release `latest` while `running` runs: when it's newer,
/// and newer than the version the user hid, if any.
pub fn shows(latest: Version, running: Version, hidden: Option<Version>) -> bool {
    latest > running && hidden.is_none_or(|hidden| latest > hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(major: u64, minor: u64, patch: u64) -> Version {
        Version {
            major,
            minor,
            patch,
        }
    }

    #[test]
    fn a_tag_reads_as_its_version() {
        assert_eq!(Version::from_tag("v0.3.0"), Some(v(0, 3, 0)));
        assert_eq!(Version::from_tag("v1.12.105"), Some(v(1, 12, 105)));
        assert_eq!(v(0, 3, 0).to_string(), "0.3.0");
    }

    #[test]
    fn tags_that_arent_v_and_three_numbers_read_as_nothing() {
        for tag in [
            "0.3.0",
            "v0.3",
            "v0.3.0.1",
            "v0.3.0-rc1",
            "nightly",
            "v",
            "",
            "v0.3.x",
            "v-1.0.0",
            "v+1.0.0",
            "v 0.3.0",
        ] {
            assert_eq!(Version::from_tag(tag), None, "{tag}");
        }
    }

    #[test]
    fn versions_compare_part_by_part() {
        assert!(v(0, 10, 0) > v(0, 9, 0));
        assert!(v(1, 0, 0) > v(0, 99, 99));
    }

    #[test]
    fn a_newer_release_shows() {
        assert!(shows(v(0, 3, 0), v(0, 2, 1), None));
    }

    #[test]
    fn the_running_version_or_an_older_one_doesnt_show() {
        assert!(!shows(v(0, 2, 1), v(0, 2, 1), None));
        assert!(!shows(v(0, 2, 0), v(0, 2, 1), None));
    }

    #[test]
    fn a_hidden_version_stays_hidden_until_a_newer_one() {
        assert!(!shows(v(0, 3, 0), v(0, 2, 1), Some(v(0, 3, 0))));
        assert!(shows(v(0, 3, 1), v(0, 2, 1), Some(v(0, 3, 0))));
        assert!(!shows(v(0, 3, 0), v(0, 2, 1), Some(v(0, 3, 1))));
    }
}
