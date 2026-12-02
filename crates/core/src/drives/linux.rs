//! Volumes from the kernel's mount table, named by their labels, plus the
//! shares GVfs mounts for the desktop under `/run/user/{uid}/gvfs` and the
//! filesystems on removable devices that aren't mounted. `udisksctl`, the
//! udisks front end desktops ship, mounts and ejects them.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
};

use super::{
    Block, Details, Kind, Space, Volume, disk_name, gvfs_name, linux_kind, mounted_at, os_reason,
    shown_mounts, unhex, unmounted,
};

pub fn list() -> Vec<Volume> {
    let Some(mountinfo) = mountinfo() else {
        return Vec::new();
    };
    let home = dirs::home_dir().unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_else(|_| {
        home.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let labels = labels();
    let mut volumes: Vec<Volume> = shown_mounts(&mountinfo, &home, &user)
        .into_iter()
        .map(|mount| {
            let device = block_device(&mount.source);
            let sys = device
                .as_deref()
                .and_then(sys_path)
                .or_else(|| sys_path_of(mount.device));
            let removable = sys.as_deref().is_some_and(removable);
            let disk = sys.as_deref().and_then(disk);
            let sys = sys.map(|s| s.to_string_lossy().into_owned());
            let kind = linux_kind(&mount, sys.as_deref().unwrap_or_default(), removable);
            let name = device
                .and_then(|d| labels.get(&d).cloned())
                .unwrap_or_else(|| folder_name(&mount.root));
            Volume {
                root: mount.root,
                letter: None,
                name,
                kind,
                file_system: Some(mount.file_system),
                offline: false,
                device: disk,
                mounted: true,
            }
        })
        .collect();
    if has_udisksctl() {
        volumes.extend(unmounted(&blocks(), &mountinfo));
    }
    volumes.extend(
        fs::read_dir(gvfs_dir())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| Volume {
                name: gvfs_name(&entry.file_name().to_string_lossy()),
                root: entry.path(),
                letter: None,
                kind: Kind::Network,
                file_system: None,
                offline: false,
                device: None,
                mounted: true,
            }),
    );
    volumes
}

/// Ejects `volume`'s device with the `udisksctl` front end: every filesystem
/// mounted from it is unmounted, then a USB disk is powered off and a disc's
/// tray opened; other disks, such as an SD card in a built-in reader, stay.
/// When a step fails, what was unmounted is mounted again. A share is unmounted instead, with `gio` when GVfs mounted it, else `umount`.
pub fn eject(volume: &Volume) -> Result<(), String> {
    let root = volume.root.to_string_lossy();
    if volume.kind == Kind::Network {
        return if volume.root.starts_with(gvfs_dir()) {
            run("gio", &["mount", "-u", &root])
        } else {
            run("umount", &[&root])
        };
    }
    let Some(disk) = volume.device.as_deref() else {
        return Err("spud can't tell which device it's on".into());
    };
    let mounted = mounted_on(disk);
    if mounted.is_empty() && !disk.starts_with("sr") && !on_usb(disk) {
        return Err("it isn't mounted".into());
    }
    let mut unmounted = Vec::new();
    let ejected = mounted
        .into_iter()
        .try_for_each(|source| {
            run("udisksctl", &["unmount", "-b", &source])?;
            unmounted.push(source);
            Ok(())
        })
        .and_then(|()| release(disk));
    if ejected.is_err() {
        for source in unmounted {
            let _ = run("udisksctl", &["mount", "-b", &source]);
        }
    }
    ejected
}

/// Powers off the USB disk `disk`, or opens a disc's tray.
fn release(disk: &str) -> Result<(), String> {
    let device = format!("/dev/{disk}");
    if disk.starts_with("sr") {
        run("eject", &[&device])
    } else if on_usb(disk) {
        run("udisksctl", &["power-off", "-b", &device])
    } else {
        Ok(())
    }
}

/// Mounts the filesystem `volume` stands for, unless something else mounted
/// it meanwhile.
pub fn mount(volume: &Volume) -> Result<PathBuf, String> {
    if volume.mounted {
        return Ok(volume.root.clone());
    }
    let source = volume.root.to_string_lossy();
    let mounted = run("udisksctl", &["mount", "-b", &source]);
    match mountinfo().and_then(|m| mounted_at(&m, &source)) {
        Some(root) => Ok(root),
        None => Err(mounted
            .err()
            .unwrap_or_else(|| "it mounted somewhere spud can't see".into())),
    }
}

/// Whether `disk` hangs off a USB port.
fn on_usb(disk: &str) -> bool {
    fs::canonicalize(Path::new("/sys/block").join(disk))
        .is_ok_and(|s| s.to_string_lossy().contains("/usb"))
}

/// Runs `tool`, which must not read the terminal; `Err` gives its reason.
fn run(tool: &str, args: &[&str]) -> Result<(), String> {
    let output = Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => format!("{tool} isn't installed"),
            _ => e.to_string(),
        })?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    Err(os_reason(if stderr.trim().is_empty() {
        &stdout
    } else {
        &stderr
    }))
}

/// The device nodes of the filesystems mounted from `disk`, such as
/// `/dev/sdb1` for `sdb`.
fn mounted_on(disk: &str) -> Vec<String> {
    let mut sources = Vec::new();
    for mount in mountinfo().as_deref().into_iter().flat_map(mounts) {
        let Some(device) = block_device(&mount.source) else {
            continue;
        };
        let on_disk = sys_path(&device).is_some_and(|s| self::disk(&s).as_deref() == Some(disk));
        let source = device.to_string_lossy().into_owned();
        if on_disk && !sources.contains(&source) {
            sources.push(source);
        }
    }
    sources
}

/// The block devices `/sys` has, with what udev knows of them.
fn blocks() -> Vec<Block> {
    fs::read_dir("/sys/class/block")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = fs::canonicalize(entry.path()).ok()?;
            let numbers = fs::read_to_string(path.join("dev")).ok()?;
            let (major, minor) = numbers.trim().split_once(':')?;
            let device = (major.parse().ok()?, minor.parse().ok()?);
            Some(Block {
                udev: fs::read_to_string(format!("/run/udev/data/b{major}:{minor}"))
                    .unwrap_or_default(),
                partition: path.join("partition").exists(),
                removable: removable(&path),
                sys_path: path.to_string_lossy().into_owned(),
                name,
                device,
            })
        })
        .collect()
}

/// Whether the `udisksctl` command is on `PATH`.
fn has_udisksctl() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        std::env::var_os("PATH")
            .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join("udisksctl").is_file()))
    })
}

fn mountinfo() -> Option<String> {
    fs::read_to_string("/proc/self/mountinfo").ok()
}

/// The mounts of `mountinfo`, in its order.
fn mounts(mountinfo: &str) -> Vec<super::Mount> {
    mountinfo.lines().filter_map(super::parse_mount).collect()
}

/// The device node of a mounted block device, such as `/dev/sdb1`; links to
/// it, such as `/dev/disk/by-uuid/…`, are followed.
fn block_device(source: &str) -> Option<PathBuf> {
    source
        .starts_with("/dev/")
        .then(|| fs::canonicalize(source).ok())
        .flatten()
}

/// Where the block device at `device` is under `/sys`.
fn sys_path(device: &Path) -> Option<PathBuf> {
    fs::canonicalize(Path::new("/sys/class/block").join(device.file_name()?)).ok()
}

/// Where the block device numbered `major:minor` is under `/sys`. It finds the
/// device of a mount whose source names no device node, such as `/dev/root`
/// on a system booted without an initramfs.
fn sys_path_of((major, minor): (u32, u32)) -> Option<PathBuf> {
    fs::canonicalize(format!("/sys/dev/block/{major}:{minor}")).ok()
}

/// The disk the block device at `sys` is on, such as `sdb` for a partition.
fn disk(sys: &Path) -> Option<String> {
    disk_name(&sys.to_string_lossy(), sys.join("partition").exists())
}

/// Where GVfs mounts shares for the desktop session.
fn gvfs_dir() -> PathBuf {
    Path::new("/run/user")
        .join(rustix::process::getuid().as_raw().to_string())
        .join("gvfs")
}

pub fn details(volume: &Volume) -> Details {
    if volume.file_system.as_deref() == Some("autofs") {
        // `statvfs` would mount the share the placeholder stands for.
        return Details::Ready {
            label: None,
            file_system: volume.file_system.clone(),
            space: None,
        };
    }
    match statvfs(&volume.root) {
        Some(space) => Details::Ready {
            label: None,
            file_system: volume.file_system.clone(),
            space: Some(space),
        },
        None => Details::Unreachable,
    }
}

pub fn space(path: &Path) -> Option<Space> {
    statvfs(path)
}

fn statvfs(path: &Path) -> Option<Space> {
    let stat = rustix::fs::statvfs(path).ok()?;
    Some(Space {
        free: stat.f_bavail * stat.f_frsize,
        total: stat.f_blocks * stat.f_frsize,
    })
}

/// Each labelled device, such as `/dev/sdb1`, and its label.
fn labels() -> HashMap<PathBuf, String> {
    fs::read_dir("/dev/disk/by-label")
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let device = fs::canonicalize(entry.path()).ok()?;
            Some((device, unhex(&entry.file_name().to_string_lossy())))
        })
        .collect()
}

/// Whether the disk the block device at `sys` is on says it's removable, or is
/// an SD card, which doesn't; a partition asks the disk it's part of.
fn removable(sys: &Path) -> bool {
    let read = |file: &str| {
        let of = |dir: &Path| fs::read_to_string(dir.join(file)).ok();
        of(sys).or_else(|| of(sys.parent()?))
    };
    read("removable").is_some_and(|r| r.trim() == "1")
        || read("device/type").is_some_and(|kind| kind.starts_with("SD"))
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map_or_else(|| "/".to_string(), |n| n.to_string_lossy().into_owned())
}
