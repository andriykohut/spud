//! The volumes a drive picker offers: disks and partitions, removable media,
//! network shares and mounted disk images.
//!
//! Listing comes in two speeds. The cheap list says which volumes there are
//! without touching any drive's media or waiting on a share, so it can be
//! read again every second. The slow details of one volume (label, file
//! system, space) may wait out a network timeout, so each volume's are read
//! on their own. The rules that decide what shows and what kind each volume
//! is are plain functions over what the OS reports, testable on every OS.

use std::path::{Path, PathBuf};

/// What sort of volume it is, as its tag in the picker says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Internal,
    /// USB sticks, SD cards and external disks.
    External,
    Network,
    /// An optical disc drive.
    Disc,
}

impl Kind {
    /// The picker's short tag for the kind; empty for an internal disk.
    pub fn tag(self) -> &'static str {
        match self {
            Kind::Internal => "",
            Kind::External => "ext",
            Kind::Network => "net",
            Kind::Disc => "disc",
        }
    }
}

/// A volume as the cheap list knows it: nothing here came from touching the
/// drive itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    /// Where it's mounted: `E:\`, `/Volumes/KINGSTON`, `/media/u/STICK`.
    pub root: PathBuf,
    /// Its drive letter, on Windows.
    pub letter: Option<char>,
    /// What the OS calls it without reading the drive: a label, a localized
    /// name or `server/share`. Empty for a Windows drive
    /// whose label only its details give.
    pub name: String,
    pub kind: Kind,
    /// Its file system, when the list knows it without touching the drive.
    pub file_system: Option<String>,
    /// Whether it's a remembered Windows mapped drive that isn't connected.
    pub offline: bool,
}

/// Free and total bytes on a volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// What a slow read of one volume found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Details {
    Ready {
        /// The volume's label, where the cheap list doesn't name it (Windows).
        label: Option<String>,
        file_system: Option<String>,
        space: Option<Space>,
    },
    /// A drive with nothing in it: an empty disc drive or card reader.
    NoMedia,
    /// The volume didn't answer: an offline share, or a read that failed.
    Unreachable,
}

/// Puts `volumes` in the picker's order: by drive letter on Windows; elsewhere
/// `/` first, then by name, ignoring case.
pub fn sort(volumes: &mut [Volume]) {
    volumes.sort_by_cached_key(|v| (v.letter, v.root != Path::new("/"), v.name.to_lowercase()));
}

/// A mount from `/proc/self/mountinfo`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct Mount {
    /// Where it's mounted.
    pub root: PathBuf,
    /// What's mounted: `/dev/sdb1`, `nas:/export`.
    pub source: String,
    pub file_system: String,
    /// The device's `major:minor`, shared by every mount of one file system.
    pub device: (u32, u32),
}

/// File systems on another machine, shown wherever they're mounted.
const NETWORK_ANYWHERE: [&str; 5] = ["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs"];

/// The mounts of `mountinfo` a person would go to, in its order: `/`, mounts
/// under `/media`, `/run/media/{user}`, `/mnt`, or below `home` outside its
/// hidden folders, and network file systems anywhere. Where mounts stack on
/// one folder, only the top one counts, such as a share over its automount
/// placeholder. A device shows once, a network share once per server folder.
/// Malformed lines are skipped.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn shown_mounts(mountinfo: &str, home: &Path, user: &str) -> Vec<Mount> {
    let run_media = Path::new("/run/media").join(user);
    let mounts: Vec<Mount> = mountinfo.lines().filter_map(parse_mount).collect();
    let on_top: Vec<bool> = (0..mounts.len())
        .map(|ix| !mounts[ix + 1..].iter().any(|m| m.root == mounts[ix].root))
        .collect();
    let mut seen = Vec::new();
    mounts
        .into_iter()
        .zip(on_top)
        .filter(|(_, on_top)| *on_top)
        .map(|(m, _)| m)
        .filter(|m| {
            let root = m.root.as_path();
            root == Path::new("/")
                || below(root, Path::new("/media"))
                || below(root, &run_media)
                || below(root, Path::new("/mnt"))
                || below(root, home)
                    && !root.strip_prefix(home).is_ok_and(|rest| {
                        rest.to_string_lossy()
                            .split('/')
                            .any(|c| c.starts_with('.'))
                    })
                || NETWORK_ANYWHERE.contains(&m.file_system.as_str())
        })
        .filter(|m| {
            // Linux NFS gives all shares of one server file system one device number.
            let network = NETWORK_ANYWHERE.contains(&m.file_system.as_str());
            let key = (m.device, network.then(|| m.source.clone()));
            let first = !seen.contains(&key);
            seen.push(key);
            first
        })
        .collect()
}

/// Whether `path` is strictly inside `dir`.
fn below(path: &Path, dir: &Path) -> bool {
    path != dir && path.starts_with(dir)
}

/// One mountinfo line: `id parent major:minor root point options [optional…] - fs source super`.
fn parse_mount(line: &str) -> Option<Mount> {
    let (before, after) = line.split_once(" - ")?;
    let mut fields = before.split(' ');
    let (major, minor) = fields.nth(2)?.split_once(':')?;
    let point = fields.nth(1)?;
    let mut after = after.split(' ');
    Some(Mount {
        file_system: after.next()?.to_string(),
        source: unescape(after.next()?),
        root: PathBuf::from(unescape(point)),
        device: (major.parse().ok()?, minor.parse().ok()?),
    })
}

/// Undoes mountinfo's octal escapes for space, tab, newline and backslash.
fn unescape(field: &str) -> String {
    field
        .replace(r"\040", " ")
        .replace(r"\011", "\t")
        .replace(r"\012", "\n")
        .replace(r"\134", "\\")
}

/// The kind of the Linux `mount`, whose block device sits at `sys_path`
/// under `/sys` and whose disk reports `removable`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn linux_kind(mount: &Mount, sys_path: &str, removable: bool) -> Kind {
    let source = mount.source.as_str();
    if NETWORK_ANYWHERE.contains(&mount.file_system.as_str()) {
        Kind::Network
    } else if source.starts_with("/dev/sr") {
        Kind::Disc
    } else if sys_path.contains("/usb") || source.starts_with("/dev/mmcblk") || removable {
        Kind::External
    } else {
        Kind::Internal
    }
}

/// The kind of a Windows drive of `GetDriveTypeW` type `drive_type` on the
/// storage bus `bus` (`STORAGE_BUS_TYPE`), when that could be read.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_kind(drive_type: u32, bus: Option<u32>) -> Kind {
    const REMOVABLE: u32 = 2;
    const REMOTE: u32 = 4;
    const CDROM: u32 = 5;
    const USB: u32 = 0x7;
    const SD: u32 = 0xC;
    const MMC: u32 = 0xD;
    match (drive_type, bus) {
        (REMOTE, _) => Kind::Network,
        (CDROM, _) => Kind::Disc,
        (REMOVABLE, _) | (_, Some(USB | SD | MMC)) => Kind::External,
        _ => Kind::Internal,
    }
}

/// A share's `\\server\share` as the picker names it: `server/share`.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn share_name(remote: &str) -> String {
    remote
        .trim_start_matches('\\')
        .trim_end_matches('\\')
        .replace('\\', "/")
}

/// The name of a share GVfs mounts in the folder `entry`, such as
/// `smb-share:server=nas,share=media`: `nas/media`, or the host alone;
/// `entry` itself when it has neither.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn gvfs_name(entry: &str) -> String {
    let Some((_, fields)) = entry.split_once(':') else {
        return entry.to_string();
    };
    let field = |key: &str| {
        fields
            .split(',')
            .find_map(|f| f.strip_prefix(key)?.strip_prefix('='))
    };
    match (field("server").or_else(|| field("host")), field("share")) {
        (Some(host), Some(share)) => format!("{host}/{share}"),
        (Some(host), None) => host.to_string(),
        _ => entry.to_string(),
    }
}

/// Undoes udev's `\xHH` escapes, as `/dev/disk/by-label` spells labels;
/// anything else is kept as it is.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn unhex(name: &str) -> String {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let hex = tail
            .strip_prefix(b"x")
            .and_then(|t| t.get(..2))
            .and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        match hex {
            Some(byte) if first == b'\\' => {
                bytes.push(byte);
                rest = &tail[3..];
            }
            _ => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

// One module per OS, all named `os`: a module called `windows` would shadow the crate.
#[cfg(target_os = "linux")]
#[path = "drives/linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "drives/macos.rs"]
mod os;
#[cfg(windows)]
#[path = "drives/windows.rs"]
mod os;

/// Every mounted volume, sorted (see [`sort`]). Cheap enough to call every
/// second: it never touches a drive's media or waits on a share.
pub fn list() -> Vec<Volume> {
    let mut volumes = os::list();
    sort(&mut volumes);
    volumes
}

/// The slow read of one volume. It may wait out a network timeout, so it
/// belongs off the UI thread, one volume per task.
pub fn details(volume: &Volume) -> Details {
    os::details(volume)
}

/// Free and total space of the volume `path` is on, as the OS's file manager
/// reports it (on a Mac, free counts space macOS can purge); `None` when the
/// OS doesn't say. May wait on a share.
pub fn space(path: &Path) -> Option<Space> {
    os::space(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One line of `/proc/self/mountinfo`: mount `point` of `device`'s
    /// subtree `root`, file system `fs` from `source`.
    fn line(device: &str, root: &str, point: &str, fs: &str, source: &str) -> String {
        format!("30 22 {device} {root} {point} rw,relatime shared:1 - {fs} {source} rw\n")
    }

    fn roots(mounts: &[Mount]) -> Vec<String> {
        mounts
            .iter()
            .map(|m| m.root.display().to_string())
            .collect()
    }

    fn shown(mountinfo: &str) -> Vec<Mount> {
        shown_mounts(mountinfo, Path::new("/home/u"), "u")
    }

    #[test]
    fn the_linux_rule_shows_root_media_mnt_home_and_network_mounts() {
        let mountinfo: String = [
            line("0:30", "/@", "/", "btrfs", "/dev/nvme0n1p2"),
            line("259:1", "/", "/boot/efi", "vfat", "/dev/nvme0n1p1"),
            line("0:5", "/", "/proc", "proc", "proc"),
            line("0:6", "/", "/sys", "sysfs", "sysfs"),
            line("0:31", "/@home", "/home", "btrfs", "/dev/nvme0n1p2"),
            line("0:40", "/", "/run/user/1000", "tmpfs", "tmpfs"),
            line(
                "0:41",
                "/",
                "/run/user/1000/gvfs",
                "fuse.gvfsd-fuse",
                "gvfsd-fuse",
            ),
            line("7:3", "/", "/snap/core/1", "squashfs", "/dev/loop3"),
            line("8:17", "/", "/media/u/KINGSTON", "vfat", "/dev/sdb1"),
            line("179:1", "/", "/run/media/u/SD", "exfat", "/dev/mmcblk0p1"),
            line("8:1", "/", "/mnt/data", "ext4", "/dev/sda1"),
            line("0:51", "/", "/srv/share", "nfs4", "nas:/export"),
            line("0:52", "/", "/home/u/remote", "fuse.sshfs", "u@host:"),
            line("8:49", "/", "/home/u/data", "ext4", "/dev/sdd1"),
            line("0:53", "/", "/home/u/.cache/doc", "fuse.portal", "portal"),
            line("8:33", "/", "/run/media/other/X", "vfat", "/dev/sdc1"),
        ]
        .concat();
        assert_eq!(
            roots(&shown(&mountinfo)),
            [
                "/",
                "/media/u/KINGSTON",
                "/run/media/u/SD",
                "/mnt/data",
                "/srv/share",
                "/home/u/remote",
                "/home/u/data",
            ]
        );
    }

    #[test]
    fn a_bind_mount_of_a_shown_device_shows_once() {
        let mountinfo = [
            line("8:1", "/", "/mnt/data", "ext4", "/dev/sda1"),
            line("8:1", "/sub", "/mnt/data2", "ext4", "/dev/sda1"),
        ]
        .concat();
        assert_eq!(roots(&shown(&mountinfo)), ["/mnt/data"]);
    }

    #[test]
    fn two_shares_of_one_server_file_system_show_as_two() {
        // Linux NFS gives mounts of one server file system one device number.
        let mountinfo = [
            line("0:60", "/", "/mnt/media", "nfs4", "nas:/share/media"),
            line("0:60", "/", "/mnt/backup", "nfs4", "nas:/share/backup"),
            line("0:60", "/", "/mnt/media2", "nfs4", "nas:/share/media"),
        ]
        .concat();
        assert_eq!(roots(&shown(&mountinfo)), ["/mnt/media", "/mnt/backup"]);
    }

    #[test]
    fn only_the_top_mount_at_a_folder_shows() {
        // A systemd automount: its placeholder, then the share once something opened it.
        let placeholder = line("0:70", "/", "/mnt/nas", "autofs", "systemd-1");
        let share = line("0:71", "/", "/mnt/nas", "nfs4", "nas:/export");
        let before = shown(&placeholder);
        assert_eq!(roots(&before), ["/mnt/nas"]);
        assert_eq!(before[0].file_system, "autofs");
        let after = shown(&[placeholder, share].concat());
        assert_eq!(roots(&after), ["/mnt/nas"]);
        assert_eq!(after[0].file_system, "nfs4");
    }

    #[test]
    fn mountinfo_escapes_are_decoded() {
        let mountinfo = [
            line("8:17", "/", r"/media/u/My\040Stick", "vfat", "/dev/sdb1"),
            line("8:1", "/", r"/mnt/a\011b\012c\134d", "ext4", "/dev/sda1"),
        ]
        .concat();
        assert_eq!(
            roots(&shown(&mountinfo)),
            ["/media/u/My Stick", "/mnt/a\tb\nc\\d"]
        );
    }

    fn mount(fs: &str, source: &str) -> Mount {
        Mount {
            root: "/media/u/X".into(),
            source: source.into(),
            file_system: fs.into(),
            device: (8, 1),
        }
    }

    #[test]
    fn linux_kinds() {
        let block = "/sys/devices/pci0000:00/0000:00:1d.0/nvme/nvme0/nvme0n1/nvme0n1p2";
        let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb2/2-1/2-1:1.0/host0/block/sdb/sdb1";
        let kind = |fs, source, sys, removable| linux_kind(&mount(fs, source), sys, removable);
        assert_eq!(kind("iso9660", "/dev/sr0", block, false), Kind::Disc);
        assert_eq!(kind("vfat", "/dev/sdb1", usb, false), Kind::External);
        assert_eq!(
            kind("exfat", "/dev/mmcblk0p1", block, false),
            Kind::External
        );
        assert_eq!(kind("vfat", "/dev/sdb1", block, true), Kind::External);
        for fs in ["nfs4", "cifs", "smb3", "fuse.sshfs"] {
            assert_eq!(kind(fs, "nas:/export", "", false), Kind::Network, "{fs}");
        }
        assert_eq!(kind("ext4", "/dev/nvme0n1p2", block, false), Kind::Internal);
    }

    #[test]
    fn windows_kinds() {
        assert_eq!(windows_kind(4, None), Kind::Network);
        assert_eq!(windows_kind(5, None), Kind::Disc);
        assert_eq!(windows_kind(3, Some(7)), Kind::External, "a USB disk");
        assert_eq!(windows_kind(3, Some(0xC)), Kind::External, "an SD card");
        assert_eq!(windows_kind(2, None), Kind::External);
        assert_eq!(windows_kind(3, Some(0x11)), Kind::Internal, "NVMe");
        assert_eq!(windows_kind(6, None), Kind::Internal, "a RAM disk");
    }

    #[test]
    fn a_gvfs_share_reads_as_server_slash_share() {
        assert_eq!(gvfs_name("smb-share:server=nas,share=media"), "nas/media");
        assert_eq!(gvfs_name("sftp:host=box.local,user=u"), "box.local");
        assert_eq!(gvfs_name("mtp:host=Phone"), "Phone");
        assert_eq!(gvfs_name("odd"), "odd");
    }

    #[test]
    fn udev_label_escapes_are_decoded() {
        assert_eq!(unhex(r"My\x20Stick"), "My Stick");
        assert_eq!(unhex(r"a\x2fb\x5cc"), "a/b\\c");
        assert_eq!(unhex(r"plain\xzz"), r"plain\xzz");
    }

    #[test]
    fn a_share_reads_as_server_slash_share() {
        assert_eq!(share_name(r"\\nas\media"), "nas/media");
        assert_eq!(share_name(r"\\nas\media\sub"), "nas/media/sub");
    }

    fn volume(root: &str, letter: Option<char>, name: &str) -> Volume {
        Volume {
            root: root.into(),
            letter,
            name: name.into(),
            kind: Kind::Internal,
            file_system: None,
            offline: false,
        }
    }

    fn names(volumes: &[Volume]) -> Vec<&str> {
        volumes.iter().map(|v| v.name.as_str()).collect()
    }

    #[test]
    fn drives_sort_by_letter_on_windows_and_root_first_elsewhere() {
        // Names in another order than their letters.
        let mut windows = [
            volume(r"D:\", Some('D'), "Archive"),
            volume(r"C:\", Some('C'), "System"),
            volume(r"Y:\", Some('Y'), "nas/media"),
        ];
        sort(&mut windows);
        assert_eq!(names(&windows), ["System", "Archive", "nas/media"]);
        let mut unix = [
            volume("/Volumes/b", None, "b"),
            volume("/", None, "Macintosh HD"),
            volume("/Volumes/A", None, "A"),
        ];
        sort(&mut unix);
        assert_eq!(names(&unix), ["Macintosh HD", "A", "b"]);
    }

    /// The volume the OS runs from, as [`list`] gives it.
    fn boot_volume() -> Volume {
        #[cfg(windows)]
        let boot = |v: &Volume| {
            let drive = std::env::var("SystemDrive").unwrap();
            v.letter == drive.chars().next()
        };
        #[cfg(not(windows))]
        let boot = |v: &Volume| v.root == Path::new("/");
        list().into_iter().find(boot).expect("the boot volume")
    }

    #[test]
    fn the_boot_volume_is_listed() {
        let boot = boot_volume();
        assert!(!boot.offline);
        assert_eq!(boot.kind, Kind::Internal);
    }

    #[test]
    fn the_boot_volume_has_a_file_system_and_space() {
        match details(&boot_volume()) {
            Details::Ready {
                file_system: Some(fs),
                space: Some(space),
                ..
            } => {
                assert!(!fs.is_empty());
                assert!(space.total > 0 && space.free <= space.total, "{space:?}");
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_folder_has_the_space_of_its_drive() {
        let space = space(&std::env::temp_dir()).expect("the temp folder's space");
        assert!(space.total > 0 && space.free <= space.total, "{space:?}");
    }

    #[test]
    fn no_system_mount_is_listed() {
        #[cfg(target_os = "linux")]
        let gvfs = Path::new("/run/user")
            .join(rustix::process::getuid().as_raw().to_string())
            .join("gvfs");
        for volume in list() {
            let root = volume.root.as_path();
            #[cfg(target_os = "linux")]
            for system in ["/proc", "/sys", "/boot", "/snap", "/run/user"] {
                let gvfs_share = root.parent() == Some(gvfs.as_path());
                assert!(!root.starts_with(system) || gvfs_share, "{root:?}");
            }
            #[cfg(target_os = "macos")]
            assert!(!root.starts_with("/System/Volumes"), "{root:?}");
            let _ = root;
        }
    }
}
