//! The volumes a drive picker offers: disks and partitions, removable media,
//! network shares and mounted disk images.
//!
//! Listing comes in two speeds. The cheap list says which volumes there are
//! without touching any drive's media or waiting on a share, so it can be
//! read again every second. The slow details of one volume (label, file
//! system, space) may wait out a network timeout, so each volume's are read
//! on their own. The rules that decide what shows and what kind each volume
//! is are plain functions over what the OS reports, testable on every OS.

use crate::t;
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
    /// The picker's short tag for the kind, in the current language; empty for an internal disk.
    pub fn tag(self) -> String {
        match self {
            Kind::Internal => String::new(),
            Kind::External => t!("drive-tag-external"),
            Kind::Network => t!("drive-tag-network"),
            Kind::Disc => t!("drive-tag-disc"),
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
    /// The physical device it's on, as its OS names it: `disk 2` or `cdrom 0`
    /// (Windows), `disk4` (macOS), `sdb` (Linux). Volumes with one device eject
    /// together. `None` for a network volume, or where it can't be told; such a
    /// volume ejects alone.
    pub device: Option<String>,
    /// False for a Linux filesystem that isn't mounted: its `root` is then its
    /// block device, such as `/dev/sdb1`.
    pub mounted: bool,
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
/// `/` first, then by name, ignoring case. Those that aren't mounted come
/// after all the others.
pub fn sort(volumes: &mut [Volume]) {
    volumes.sort_by_cached_key(|v| {
        (
            !v.mounted,
            v.letter,
            v.root != Path::new("/"),
            v.name.to_lowercase(),
        )
    });
}

/// `volume` first, then the others of `volumes` on its device, in their order;
/// `volume` alone when its device isn't known.
pub fn ejected_with(volume: &Volume, volumes: &[Volume]) -> Vec<Volume> {
    let others = volumes
        .iter()
        .filter(|v| v.device.is_some() && v.device == volume.device && v.root != volume.root);
    std::iter::once(volume).chain(others).cloned().collect()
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

/// A block device as `/sys/class/block` and udev know it.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct Block {
    /// `sdb1`.
    pub name: String,
    /// Its `major:minor`.
    pub device: (u32, u32),
    /// Where it resolves to under `/sys`.
    pub sys_path: String,
    /// Whether it's a partition of the disk above it.
    pub partition: bool,
    /// Whether its disk says it's removable, or is an SD card.
    pub removable: bool,
    /// Its entry in udev's database.
    pub udev: String,
}

/// The filesystems on `blocks` a person can mount: those on a removable or
/// hot-plugged disk that aren't in `mountinfo` and that udisks doesn't hide,
/// in the blocks' order. Their roots are their `/dev` paths.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn unmounted(blocks: &[Block], mountinfo: &str) -> Vec<Volume> {
    let mounts: Vec<Mount> = mountinfo.lines().filter_map(parse_mount).collect();
    blocks
        .iter()
        .filter(|b| udev_property(&b.udev, "ID_FS_USAGE") == Some("filesystem"))
        .filter(|b| udev_property(&b.udev, "UDISKS_IGNORE") != Some("1"))
        // An installer stick's whole disk reads as a filesystem too, beside its partitions.
        .filter(|b| {
            !(blocks.iter().filter(|p| p.partition))
                .any(|p| disk_name(&p.sys_path, true).as_ref() == Some(&b.name))
        })
        .filter_map(|b| {
            let root = format!("/dev/{}", b.name);
            if mounts
                .iter()
                .any(|m| m.source == root || m.device == b.device)
            {
                return None;
            }
            let file_system = udev_property(&b.udev, "ID_FS_TYPE").unwrap_or_default();
            let mount = Mount {
                root: PathBuf::new(),
                source: root.clone(),
                file_system: file_system.to_string(),
                device: b.device,
            };
            let kind = linux_kind(&mount, &b.sys_path, b.removable);
            matches!(kind, Kind::External | Kind::Disc).then(|| Volume {
                name: udev_property(&b.udev, "ID_FS_LABEL_ENC")
                    .map_or_else(|| b.name.clone(), unhex),
                root: root.into(),
                letter: None,
                kind,
                file_system: Some(file_system.to_string()),
                offline: false,
                device: disk_name(&b.sys_path, b.partition),
                mounted: false,
            })
        })
        .collect()
}

/// The value of a property in a udev database entry.
fn udev_property<'a>(udev: &'a str, key: &str) -> Option<&'a str> {
    udev.lines()
        .find_map(|l| l.strip_prefix("E:")?.strip_prefix(key)?.strip_prefix('='))
}

/// Where `mountinfo` has the block device `source` mounted, its first mount.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn mounted_at(mountinfo: &str, source: &str) -> Option<PathBuf> {
    mountinfo
        .lines()
        .filter_map(parse_mount)
        .find(|m| m.source == source)
        .map(|m| m.root)
}

/// The disk a Linux block device sits on, from its `/sys` path: the parent's
/// name for a `partition`, its own otherwise.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn disk_name(sys_path: &str, partition: bool) -> Option<String> {
    let mut names = sys_path.rsplit('/');
    let name = names.next()?;
    let disk = if partition { names.next()? } else { name };
    (!disk.is_empty()).then(|| disk.to_string())
}

/// The whole disk a macOS mount comes from: `/dev/disk4s1` gives `disk4`.
/// `None` for a share.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn whole_disk(mounted_from: &str) -> Option<String> {
    let digits = mounted_from.strip_prefix("/dev/disk")?;
    let end = digits
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(digits.len());
    Some(format!("disk{}", &digits[..end]))
}

/// A command-line tool's failure in a few words: the last part, after a
/// ": ", of its first non-empty line of `output`, without a final "." or the
/// `(udisks-error-quark, 4)` udisks may add; `it failed` when it says nothing.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn os_reason(output: &str) -> String {
    output
        .lines()
        .map(str::trim)
        // Without a terminal, `udisksctl` says it can't ask for a password
        // there before it says what it was refused.
        .filter(|l| !l.starts_with("Error creating textual authentication agent"))
        .find(|l| !l.is_empty())
        .and_then(|l| l.rsplit(": ").next())
        .map(|r| match r.rsplit_once(" (") {
            Some((reason, code)) if code.contains("-quark, ") => reason,
            _ => r,
        })
        .map(|r| r.trim_end_matches('.'))
        .filter(|r| !r.is_empty())
        .map_or_else(|| t!("drive-failed"), str::to_string)
}

/// Why Windows refused to eject a device: the `PNP_VETO_TYPE` `kind`, and
/// the `name` of what vetoed it.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn veto_reason(kind: i32, name: &str) -> String {
    match kind {
        3 => t!(
            "drive-veto-program",
            name = name.rsplit(['\\', '/']).next().unwrap_or(name)
        ),
        4 => t!("drive-veto-service", name = name),
        5 => t!("drive-file-open"),
        6 => t!("drive-veto-in-use"),
        12 => t!("drive-veto-admin"),
        _ => t!("drive-veto-other", kind = kind),
    }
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
/// under `/sys` and whose disk is `removable` or an SD card.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn linux_kind(mount: &Mount, sys_path: &str, removable: bool) -> Kind {
    let source = mount.source.as_str();
    if NETWORK_ANYWHERE.contains(&mount.file_system.as_str()) {
        Kind::Network
    } else if source.starts_with("/dev/sr") {
        Kind::Disc
    } else if sys_path.contains("/usb") || removable {
        Kind::External
    } else {
        Kind::Internal
    }
}

/// The kind of a macOS volume, from its resource values.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn mac_kind(local: bool, ejectable: bool, removable: bool) -> Kind {
    if !local {
        Kind::Network
    } else if ejectable || removable {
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
    let mut details = os::details(volume);
    if let Details::Ready { space, .. } = &mut details {
        *space = sized(*space);
    }
    details
}

/// Ejects the device `volume` is on, with every volume on it; a network
/// volume is disconnected or unmounted alone. Blocks until the OS answers.
/// `Err` gives the OS's reason in words.
pub fn eject(volume: &Volume) -> Result<(), String> {
    os::eject(volume)
}

/// Mounts a volume that isn't mounted and gives where it went; one that is
/// mounted gives its root. An offline mapped drive is connected again with its
/// saved login, without asking for one. Blocks until the OS answers.
pub fn mount(volume: &Volume) -> Result<PathBuf, String> {
    os::mount(volume)
}

/// Free and total space of the volume `path` is on, as the OS's file manager
/// reports it (on a Mac, free counts space macOS can purge); `None` when the
/// OS doesn't say. May wait on a share.
pub fn space(path: &Path) -> Option<Space> {
    sized(os::space(path))
}

/// `None` for a volume that reports no size, as a GVfs share can.
fn sized(space: Option<Space>) -> Option<Space> {
    space.filter(|s| s.total > 0)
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
            kind("exfat", "/dev/mmcblk0p1", block, true),
            Kind::External,
            "an SD card"
        );
        assert_eq!(
            kind("ext4", "/dev/mmcblk0p1", block, false),
            Kind::Internal,
            "an eMMC disk"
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
    fn mac_kinds() {
        assert_eq!(mac_kind(false, true, false), Kind::Network);
        assert_eq!(mac_kind(true, true, false), Kind::External, "a USB disk");
        assert_eq!(mac_kind(true, false, true), Kind::External, "an SD card");
        assert_eq!(mac_kind(true, false, false), Kind::Internal);
    }

    #[test]
    fn a_volume_that_reports_no_size_has_no_space() {
        let space = |free, total| Some(Space { free, total });
        assert_eq!(sized(space(0, 0)), None, "a share that doesn't say");
        assert_eq!(sized(space(0, 4096)), space(0, 4096), "a full disk");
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
            device: None,
            mounted: true,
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
        assert!(!boot.offline && boot.mounted);
        assert_eq!(boot.kind, Kind::Internal);
        assert!(boot.device.is_some());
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

    #[test]
    fn drives_that_arent_mounted_sort_last() {
        let mut volumes = [
            Volume {
                mounted: false,
                ..volume("/dev/sdb1", None, "A")
            },
            volume("/media/u/Z", None, "Z"),
            volume("/", None, "/"),
        ];
        sort(&mut volumes);
        assert_eq!(names(&volumes), ["/", "Z", "A"]);
    }

    #[test]
    fn drives_on_one_device_eject_together() {
        let on = |name: &str, device: Option<&str>| Volume {
            device: device.map(str::to_string),
            ..volume(&format!("/Volumes/{name}"), None, name)
        };
        let volumes = [
            on("a", Some("disk4")),
            on("b", Some("disk4")),
            on("c", Some("disk5")),
            on("n", None),
            on("m", None),
        ];
        let together = |ix: usize| ejected_with(&volumes[ix], &volumes);
        assert_eq!(names(&together(0)), ["a", "b"]);
        assert_eq!(names(&together(1)), ["b", "a"]);
        assert_eq!(names(&together(3)), ["n"]);
    }

    #[test]
    fn a_mac_volumes_device_is_its_whole_disk() {
        let disk = |from: &str| whole_disk(from);
        assert_eq!(disk("/dev/disk4s1").as_deref(), Some("disk4"));
        assert_eq!(disk("/dev/disk12").as_deref(), Some("disk12"));
        assert_eq!(disk("/dev/disk3s1s1").as_deref(), Some("disk3"));
        assert_eq!(disk("//u@nas/media"), None);
        assert_eq!(disk("map auto_home"), None);
    }

    #[test]
    fn a_linux_devices_disk_is_the_whole_one() {
        let usb = "/sys/devices/pci0000:00/0000:00:14.0/usb1/1-1/1-1:1.0/host0/block/sdb";
        let disk = |path: &str, partition: bool| disk_name(path, partition);
        assert_eq!(
            disk(&format!("{usb}/sdb1"), true).as_deref(),
            Some("sdb"),
            "a partition"
        );
        assert_eq!(disk(usb, false).as_deref(), Some("sdb"), "a whole disk");
        assert_eq!(
            disk("/sys/devices/mmc0:0001/block/mmcblk0/mmcblk0p1", true).as_deref(),
            Some("mmcblk0")
        );
        assert_eq!(
            disk("/sys/devices/pci/nvme/nvme0/nvme0n1/nvme0n1p2", true).as_deref(),
            Some("nvme0n1"),
            "NVMe has no /block/"
        );
        assert_eq!(
            disk("/sys/devices/pci/nvme/nvme0/nvme0n1", false).as_deref(),
            Some("nvme0n1")
        );
        assert_eq!(disk("", false), None);
    }

    fn block(name: &str, device: (u32, u32), sys_path: &str, udev: &str) -> Block {
        Block {
            name: name.into(),
            device,
            sys_path: sys_path.into(),
            partition: name.ends_with(|c: char| c.is_ascii_digit()) && !name.starts_with("sr"),
            removable: false,
            udev: udev.into(),
        }
    }

    #[test]
    fn filesystems_on_removable_disks_that_arent_mounted_are_listed() {
        let usb = |path: &str| format!("/sys/devices/pci0000:00/usb1/1-1/host0/block/{path}");
        let fs = |kind: &str, label: &str| {
            format!("E:ID_FS_USAGE=filesystem\nE:ID_FS_TYPE={kind}\n{label}E:DEVLINKS=/dev/x\n")
        };
        let blocks = [
            block(
                "sdb1",
                (8, 17),
                &usb("sdb/sdb1"),
                &fs("exfat", "E:ID_FS_LABEL_ENC=MY\\x20STICK\n"),
            ),
            block("sdb2", (8, 18), &usb("sdb/sdb2"), &fs("ext4", "")),
            // An installer stick: the whole disk reads as a filesystem beside its partitions.
            block(
                "sdb",
                (8, 16),
                &usb("sdb"),
                &(fs("iso9660", "") + "E:ID_PART_TABLE_TYPE=dos\n"),
            ),
            block(
                "sdc1",
                (8, 33),
                &usb("sdc/sdc1"),
                "E:ID_FS_USAGE=other\nE:ID_FS_TYPE=swap\n",
            ),
            block(
                "sdc2",
                (8, 34),
                &usb("sdc/sdc2"),
                "E:ID_FS_USAGE=crypto\nE:ID_FS_TYPE=crypto_LUKS\n",
            ),
            Block {
                removable: true,
                ..block(
                    "mmcblk0p1",
                    (179, 1),
                    "/sys/devices/platform/mmc0:0001/block/mmcblk0/mmcblk0p1",
                    &fs("vfat", ""),
                )
            },
            // A partition of an eMMC disk, as a system has.
            block(
                "mmcblk1p1",
                (179, 9),
                "/sys/devices/platform/mmc1:0001/block/mmcblk1/mmcblk1p1",
                &fs("vfat", ""),
            ),
            block(
                "nvme0n1p3",
                (259, 3),
                "/sys/devices/pci0000:00/nvme/nvme0/nvme0n1/nvme0n1p3",
                &fs("ntfs", ""),
            ),
            block(
                "sdd1",
                (8, 49),
                &usb("sdd/sdd1"),
                &(fs("vfat", "") + "E:UDISKS_IGNORE=1\n"),
            ),
            Block {
                removable: true,
                ..block(
                    "sr0",
                    (11, 0),
                    "/sys/devices/pci0000:00/ata2/host1/target1:0:0/1:0:0:0/block/sr0",
                    &fs("iso9660", ""),
                )
            },
            block("sde1", (8, 65), &usb("sde/sde1"), &fs("btrfs", "")),
        ];
        let mountinfo = [
            line(
                "8:18",
                "/",
                "/run/media/u/DATA",
                "ext4",
                "/dev/disk/by-uuid/1234",
            ),
            line("0:45", "/", "/run/media/u/BTRFS", "btrfs", "/dev/sde1"),
        ]
        .concat();
        let listed = |root: &str, name: &str, fs: &str, kind: Kind, device: &str| Volume {
            kind,
            file_system: Some(fs.into()),
            device: Some(device.into()),
            mounted: false,
            ..volume(root, None, name)
        };
        assert_eq!(
            unmounted(&blocks, &mountinfo),
            [
                listed("/dev/sdb1", "MY STICK", "exfat", Kind::External, "sdb"),
                listed(
                    "/dev/mmcblk0p1",
                    "mmcblk0p1",
                    "vfat",
                    Kind::External,
                    "mmcblk0"
                ),
                listed("/dev/sr0", "sr0", "iso9660", Kind::Disc, "sr0"),
            ]
        );
    }

    #[test]
    fn a_mounted_device_is_found_where_it_mounted() {
        let mountinfo = [
            line(
                "8:17",
                "/",
                r"/run/media/u/MY\040STICK",
                "exfat",
                "/dev/sdb1",
            ),
            line("8:17", "/", "/srv/bind", "exfat", "/dev/sdb1"),
        ]
        .concat();
        assert_eq!(
            mounted_at(&mountinfo, "/dev/sdb1"),
            Some("/run/media/u/MY STICK".into())
        );
        assert_eq!(mounted_at(&mountinfo, "/dev/sdc1"), None);
    }

    #[test]
    fn tool_errors_read_as_their_reason() {
        let mount = "Error mounting /dev/sdb1: GDBus.Error:org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain: Not authorized to perform operation\n";
        assert_eq!(os_reason(mount), "Not authorized to perform operation");
        let agent = "Error creating textual authentication agent: Error opening current controlling terminal for the process (`/dev/tty'): No such device or address (polkit-error-quark, 0)\n";
        assert_eq!(
            os_reason(&format!("{agent}{mount}")),
            "Not authorized to perform operation"
        );
        let power_off = "Error powering off drive: GDBus.Error:org.freedesktop.UDisks2.Error.NotAuthorizedCanObtain: Not authorized to perform operation (udisks-error-quark, 4)\n";
        assert_eq!(
            os_reason(&format!("{agent}{power_off}")),
            "Not authorized to perform operation"
        );
        assert_eq!(
            os_reason("umount: /mnt/a (b, c): target is busy (x)."),
            "target is busy (x)"
        );
        assert_eq!(
            os_reason("\numount: /mnt/nas: must be superuser to unmount.\n"),
            "must be superuser to unmount"
        );
        assert_eq!(
            os_reason("umount: /mnt/nas: target is busy."),
            "target is busy"
        );
        assert_eq!(os_reason(""), "it failed");
        assert_eq!(os_reason(" \n"), "it failed");
    }

    /// Reading its space would mount the share behind it.
    #[cfg(target_os = "linux")]
    #[test]
    fn an_automount_placeholder_is_not_read() {
        let placeholder = Volume {
            root: std::env::temp_dir(),
            letter: None,
            name: "media".into(),
            kind: Kind::Internal,
            file_system: Some("autofs".into()),
            offline: false,
            device: None,
            mounted: true,
        };
        assert_eq!(
            details(&placeholder),
            Details::Ready {
                label: None,
                file_system: Some("autofs".into()),
                space: None,
            }
        );
    }

    #[test]
    fn windows_vetoes_read_as_their_reason() {
        let excel = r"C:\Program Files\Office\EXCEL.EXE";
        assert_eq!(veto_reason(3, excel), "EXCEL.EXE is using it");
        assert_eq!(veto_reason(4, "WSearch"), "the WSearch service is using it");
        assert_eq!(veto_reason(5, ""), "a program has a file open on it");
        assert_eq!(veto_reason(6, "x"), "something is still using it");
        assert_eq!(veto_reason(12, ""), "it needs administrator rights");
        assert_eq!(veto_reason(9, ""), "Windows refused (veto 9)");
    }

    /// A disk image attached to the Mac for a test. Dropping it detaches it by
    /// force, with every volume on it, and deletes it.
    #[cfg(target_os = "macos")]
    struct DiskImage {
        dir: PathBuf,
        disk: String,
    }

    #[cfg(target_os = "macos")]
    impl DiskImage {
        /// An APFS image with one volume called `name`.
        fn attach(name: &str) -> DiskImage {
            let dir = std::env::temp_dir().join(format!("spud-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            // An APFS container takes another volume only past a gigabyte.
            let dmg = dir.join("image.sparseimage");
            run(
                "hdiutil",
                &[
                    "create",
                    "-size",
                    "2g",
                    "-type",
                    "SPARSE",
                    "-fs",
                    "APFS",
                    "-volname",
                    name,
                    &dmg.to_string_lossy(),
                ],
            );
            let attached = run("hdiutil", &["attach", &dmg.to_string_lossy()]);
            // The first line names the image's own disk, then its partitions follow.
            let disk = attached.split_whitespace().next().unwrap().to_string();
            DiskImage { dir, disk }
        }

        /// The volume called `name`, once it's listed.
        fn volume(&self, name: &str) -> Volume {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if let Some(volume) = list().into_iter().find(|v| v.name == name) {
                    return volume;
                }
                assert!(std::time::Instant::now() < deadline, "{name} isn't listed");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }

    #[cfg(target_os = "macos")]
    impl Drop for DiskImage {
        fn drop(&mut self) {
            let _ = std::process::Command::new("hdiutil")
                .args(["detach", "-force", &self.disk])
                .output();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// A command's standard output; the test fails when it fails.
    #[cfg(any(windows, target_os = "macos"))]
    fn run(command: &str, args: &[&str]) -> String {
        let output = std::process::Command::new(command)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{command} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "attaches a disk image"]
    fn a_disk_image_ejects_with_every_volume_on_it() {
        let image = DiskImage::attach("SpudEjectOne");
        let one = image.volume("SpudEjectOne");
        let container = one.device.clone().expect("a device");
        run(
            "diskutil",
            &["apfs", "addVolume", &container, "APFS", "SpudEjectTwo"],
        );
        let two = image.volume("SpudEjectTwo");
        assert_eq!(one.device, two.device);
        let together = ejected_with(&one, &list());
        assert_eq!(names(&together), ["SpudEjectOne", "SpudEjectTwo"]);
        eject(&one).unwrap();
        let listed = list();
        for name in ["SpudEjectOne", "SpudEjectTwo"] {
            assert!(!names(&listed).contains(&name), "{name} is still listed");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "attaches a disk image"]
    fn ejecting_a_busy_disk_image_says_why() {
        let image = DiskImage::attach("SpudEjectBusy");
        let volume = image.volume("SpudEjectBusy");
        let file = std::fs::File::create(volume.root.join("held.txt")).unwrap();
        assert_eq!(
            eject(&volume),
            Err("a program has a file open on it".to_string())
        );
        assert!(list().iter().any(|v| v.name == "SpudEjectBusy"));
        drop(file);
    }

    /// An ISO holding `held.txt`, mounted until it's dropped.
    #[cfg(windows)]
    struct Iso {
        dir: PathBuf,
        letter: char,
    }

    #[cfg(windows)]
    impl Iso {
        fn mount(name: &str) -> Iso {
            let dir = std::env::temp_dir().join(format!("spud-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("held.txt"), "held").unwrap();
            let mut iso = Iso { dir, letter: ' ' };
            // Git's own tar, which may be first in PATH, can't write an ISO.
            let tar = Path::new(&std::env::var("SystemRoot").unwrap()).join(r"System32\tar.exe");
            run(
                &tar.to_string_lossy(),
                &[
                    "--format",
                    "iso9660",
                    "-cf",
                    &iso.image(),
                    "-C",
                    &iso.dir.to_string_lossy(),
                    "held.txt",
                ],
            );
            let mount = format!(
                "(Mount-DiskImage '{}' -PassThru | Get-Volume).DriveLetter",
                iso.image()
            );
            iso.letter = run("powershell", &["-NoProfile", "-Command", &mount])
                .chars()
                .next()
                .unwrap();
            iso
        }

        fn image(&self) -> String {
            self.dir.join("image.iso").to_string_lossy().into_owned()
        }

        /// Its drive, while that's listed.
        fn volume(&self) -> Option<Volume> {
            list().into_iter().find(|v| v.letter == Some(self.letter))
        }
    }

    #[cfg(windows)]
    impl Drop for Iso {
        fn drop(&mut self) {
            let dismount = format!("Dismount-DiskImage '{}'", self.image());
            let _ = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &dismount])
                .output();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "mounts an ISO"]
    fn ejecting_a_mounted_iso_takes_its_drive_away() {
        let iso = Iso::mount("eject-iso");
        let volume = iso.volume().expect("its drive");
        assert_eq!(volume.kind, Kind::Disc);
        eject(&volume).unwrap();
        // Its letter goes some milliseconds after it's detached.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while iso.volume().is_some() {
            assert!(std::time::Instant::now() < deadline, "it's still listed");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "mounts an ISO"]
    fn ejecting_a_busy_iso_says_why() {
        let iso = Iso::mount("busy-iso");
        let volume = iso.volume().expect("its drive");
        let file = std::fs::File::open(volume.root.join("held.txt")).unwrap();
        assert_eq!(
            eject(&volume),
            Err("a program has a file open on it".to_string())
        );
        assert_eq!(
            std::io::read_to_string(&file).unwrap(),
            "held",
            "it's still mounted"
        );
    }
}
