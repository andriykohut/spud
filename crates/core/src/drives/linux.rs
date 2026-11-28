//! Volumes from the kernel's mount table, named by their labels, plus the
//! shares GVfs mounts for the desktop under `/run/user/{uid}/gvfs`.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use super::{Details, Kind, Space, Volume, gvfs_name, linux_kind, shown_mounts, unhex};

pub fn list() -> Vec<Volume> {
    let Ok(mountinfo) = fs::read_to_string("/proc/self/mountinfo") else {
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
            let device = mount
                .source
                .starts_with("/dev/")
                .then(|| fs::canonicalize(&mount.source).ok())
                .flatten();
            let sys = device
                .as_deref()
                .and_then(Path::file_name)
                .and_then(|name| fs::canonicalize(Path::new("/sys/class/block").join(name)).ok());
            let removable = sys.as_deref().is_some_and(removable);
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
            }
        })
        .collect();
    let gvfs = Path::new("/run/user")
        .join(rustix::process::getuid().as_raw().to_string())
        .join("gvfs");
    volumes.extend(
        fs::read_dir(gvfs)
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
            }),
    );
    volumes
}

pub fn details(volume: &Volume) -> Details {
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

/// Whether the disk the block device at `sys` is on says it's removable; a
/// partition asks the disk it's part of.
fn removable(sys: &Path) -> bool {
    let read = |dir: &Path| fs::read_to_string(dir.join("removable")).ok();
    read(sys)
        .or_else(|| read(sys.parent()?))
        .is_some_and(|r| r.trim() == "1")
}

fn folder_name(root: &Path) -> String {
    root.file_name()
        .map_or_else(|| "/".to_string(), |n| n.to_string_lossy().into_owned())
}
