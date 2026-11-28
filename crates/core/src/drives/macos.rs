//! Volumes as Finder lists them: Foundation's mounted volumes without the
//! hidden ones, with file systems from `getfsstat`.

use std::{
    ffi::{CStr, OsStr},
    os::unix::ffi::OsStrExt as _,
    path::{Path, PathBuf},
};

use objc2::rc::autoreleasepool;
use objc2_foundation::{
    NSArray, NSFileManager, NSNumber, NSString, NSURL, NSURLResourceKey,
    NSURLVolumeAvailableCapacityForImportantUsageKey, NSURLVolumeAvailableCapacityKey,
    NSURLVolumeIsEjectableKey, NSURLVolumeIsInternalKey, NSURLVolumeIsLocalKey,
    NSURLVolumeIsRemovableKey, NSURLVolumeLocalizedNameKey, NSURLVolumeTotalCapacityKey,
    NSVolumeEnumerationOptions,
};

use super::{Details, Kind, Space, Volume};

pub fn list() -> Vec<Volume> {
    autoreleasepool(|_| {
        // SAFETY: these are Foundation's constant key strings.
        let [name, internal, ejectable, removable, local] = unsafe {
            [
                NSURLVolumeLocalizedNameKey,
                NSURLVolumeIsInternalKey,
                NSURLVolumeIsEjectableKey,
                NSURLVolumeIsRemovableKey,
                NSURLVolumeIsLocalKey,
            ]
        };
        let keys = NSArray::from_slice(&[name, internal, ejectable, removable, local]);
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
                let kind = if !flag(local) {
                    Kind::Network
                } else if flag(internal) {
                    Kind::Internal
                } else if flag(ejectable) || flag(removable) {
                    Kind::External
                } else {
                    Kind::Internal
                };
                let name = values
                    .objectForKey(name)
                    .and_then(|v| v.downcast::<NSString>().ok())
                    .map_or_else(|| folder_name(&root), |n| n.to_string());
                let file_system = file_systems
                    .iter()
                    .find(|(point, _)| *point == root)
                    .map(|(_, fs)| fs.clone());
                Some(Volume {
                    root,
                    letter: None,
                    name,
                    kind,
                    file_system,
                    offline: false,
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

/// Each mounted file system's mount folder and type, read without waiting
/// on any of them.
fn file_systems() -> Vec<(PathBuf, String)> {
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
            // SAFETY: both fields are NUL-terminated C strings.
            let (point, fs) = unsafe {
                (
                    CStr::from_ptr(s.f_mntonname.as_ptr()),
                    CStr::from_ptr(s.f_fstypename.as_ptr()),
                )
            };
            (
                PathBuf::from(OsStr::from_bytes(point.to_bytes())),
                fs.to_string_lossy().into_owned(),
            )
        })
        .collect()
}

fn folder_name(root: &Path) -> String {
    root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}
