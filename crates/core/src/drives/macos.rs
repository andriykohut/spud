//! Volumes as Finder lists them: Foundation's mounted volumes without the
//! hidden ones, with file systems from `getfsstat`.

use std::{
    ffi::{CStr, OsStr},
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
};

use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{
    NSArray, NSFileManager, NSNumber, NSString, NSURL, NSURLResourceKey,
    NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeAvailableCapacityKey,
    NSURLVolumeIsEjectableKey, NSURLVolumeIsLocalKey, NSURLVolumeIsRemovableKey,
    NSURLVolumeLocalizedNameKey, NSURLVolumeTotalCapacityKey, NSVolumeEnumerationOptions,
};

use super::{Details, Space, Volume, mac_kind, whole_disk};

pub fn list() -> Vec<Volume> {
    autoreleasepool(|_| {
        // SAFETY: these are Foundation's constant key strings.
        let [name, ejectable, removable, local] = unsafe {
            [
                NSURLVolumeLocalizedNameKey,
                NSURLVolumeIsEjectableKey,
                NSURLVolumeIsRemovableKey,
                NSURLVolumeIsLocalKey,
            ]
        };
        let keys = NSArray::from_slice(&[name, ejectable, removable, local]);
        let Some(urls) = NSFileManager::defaultManager()
            .mountedVolumeURLsIncludingResourceValuesForKeys_options(
                Some(&keys),
                NSVolumeEnumerationOptions::SkipHiddenVolumes,
            )
        else {
            return Vec::new();
        };
        let file_systems = file_systems();
        urls.iter()
            .filter_map(|url| {
                let root = url.to_file_path()?;
                // The values were fetched with the list, so this doesn't touch the volume.
                let values = url.resourceValuesForKeys_error(&keys).ok()?;
                let flag = |key: &NSURLResourceKey| {
                    values
                        .objectForKey(key)
                        .and_then(|v| v.downcast::<NSNumber>().ok())
                        .is_some_and(|n| n.as_bool())
                };
                let kind = mac_kind(flag(local), flag(ejectable), flag(removable));
                let name = values
                    .objectForKey(name)
                    .and_then(|v| v.downcast::<NSString>().ok())
                    .map_or_else(|| folder_name(&root), |n| n.to_string());
                let mount = file_systems.iter().find(|m| m.point == root);
                Some(Volume {
                    root,
                    letter: None,
                    name,
                    kind,
                    file_system: mount.map(|m| m.file_system.clone()),
                    offline: false,
                    device: mount.and_then(|m| whole_disk(&m.from)),
                    mounted: true,
                })
            })
            .collect()
    })
}

pub fn details(volume: &Volume) -> Details {
    let Ok(space) = capacities(&volume.root) else {
        return Details::Unreachable;
    };
    Details::Ready {
        label: None,
        file_system: volume.file_system.clone(),
        space,
    }
}

pub fn space(path: &Path) -> Option<Space> {
    capacities(path).ok().flatten()
}

/// Ejects with Finder's call: it unmounts every volume on the device, then
/// ejects it. Disk images detach, and shares unmount.
pub fn eject(volume: &Volume) -> Result<(), String> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(&volume.root).ok_or("macOS can't read its path")?;
        NSWorkspace::sharedWorkspace()
            .unmountAndEjectDeviceAtURL_error(&url)
            .map_err(|e| {
                // `fBsyErr`, which comes with no reason in words.
                if e.code() == -47 && e.domain().to_string() == "NSOSStatusErrorDomain" {
                    return "a program has a file open on it".to_string();
                }
                e.localizedFailureReason()
                    .unwrap_or_else(|| e.localizedDescription())
                    .to_string()
            })
    })
}

pub fn mount(volume: &Volume) -> Result<PathBuf, String> {
    Ok(volume.root.clone())
}

/// The space Finder shows for `path`'s volume: free counts what macOS can
/// purge. `Err` when the volume didn't answer; `Ok(None)` when it doesn't
/// say.
fn capacities(path: &Path) -> Result<Option<Space>, ()> {
    autoreleasepool(|_| {
        let url = NSURL::from_file_path(path).ok_or(())?;
        // SAFETY: these are Foundation's constant key strings.
        let [important, available, total] = unsafe {
            [
                NSURLVolumeAvailableCapacityForImportantUsageKey,
                NSURLVolumeAvailableCapacityKey,
                NSURLVolumeTotalCapacityKey,
            ]
        };
        let keys = NSArray::from_slice(&[important, available, total]);
        let values = url.resourceValuesForKeys_error(&keys).map_err(|_| ())?;
        let number = |key: &NSURLResourceKey| {
            values
                .objectForKey(key)
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .map(|n| n.as_u64())
        };
        // Shares often leave out the important-usage figure.
        let free = number(important).or_else(|| number(available));
        Ok(free
            .zip(number(total))
            .map(|(free, total)| Space { free, total }))
    })
}

/// A mounted file system, as `getfsstat` has it.
struct Mounted {
    /// Where it's mounted.
    point: PathBuf,
    file_system: String,
    /// What's mounted: `/dev/disk4s1`, `//user@nas/media`.
    from: String,
}

/// The mounted file systems, read without waiting on any of them.
fn file_systems() -> Vec<Mounted> {
    // SAFETY: a null buffer only asks how many there are.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    let mut stats: Vec<libc::statfs> = Vec::with_capacity(count);
    let bytes = libc::c_int::try_from(count * size_of::<libc::statfs>()).unwrap_or(0);
    // SAFETY: `stats` has room for `bytes` bytes of `statfs` records.
    let filled = unsafe { libc::getfsstat(stats.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    let Ok(filled) = usize::try_from(filled) else {
        return Vec::new();
    };
    // SAFETY: getfsstat filled `filled` records, never more than there was room for.
    unsafe { stats.set_len(filled.min(count)) };
    stats
        .iter()
        .map(|s| {
            // SAFETY: the fields are NUL-terminated C strings.
            let (point, fs, from) = unsafe {
                (
                    CStr::from_ptr(s.f_mntonname.as_ptr()),
                    CStr::from_ptr(s.f_fstypename.as_ptr()),
                    CStr::from_ptr(s.f_mntfromname.as_ptr()),
                )
            };
            Mounted {
                point: PathBuf::from(OsStr::from_bytes(point.to_bytes())),
                file_system: fs.to_string_lossy().into_owned(),
                from: from.to_string_lossy().into_owned(),
            }
        })
        .collect()
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
