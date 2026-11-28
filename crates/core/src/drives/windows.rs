//! Drive letters as Explorer shows them, with mapped drives that are
//! remembered but not connected.

use std::{ffi::c_void, path::Path};

use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_CONNECTION_UNAVAIL, ERROR_NOT_READY, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE, NO_ERROR,
    },
    NetworkManagement::WNet::{
        NETRESOURCEW, RESOURCE_REMEMBERED, RESOURCETYPE_DISK, WNetCloseEnum, WNetEnumResourceW,
        WNetGetConnectionW, WNetOpenEnumW,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW, GetDriveTypeW,
        GetLogicalDrives, GetVolumeInformationW, OPEN_EXISTING,
    },
    System::{
        Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetThreadErrorMode},
        IO::DeviceIoControl,
        Ioctl::{
            IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR,
            STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
        },
    },
};

use super::{Details, Kind, Space, Volume, share_name, windows_kind};

/// `GetDriveTypeW`'s answers that matter here.
const DRIVE_NO_ROOT_DIR: u32 = 1;
const DRIVE_REMOTE: u32 = 4;

pub fn list() -> Vec<Volume> {
    // SAFETY: no arguments.
    let present = unsafe { GetLogicalDrives() };
    let mut volumes: Vec<Volume> = (b'A'..=b'Z')
        .filter(|l| present & (1 << (l - b'A')) != 0)
        .filter_map(|l| {
            let letter = char::from(l);
            let root = format!("{letter}:\\");
            // SAFETY: `root` is NUL-terminated by `wide`.
            let drive_type = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
            if drive_type == DRIVE_NO_ROOT_DIR {
                return None;
            }
            let (name, offline) = match (drive_type == DRIVE_REMOTE)
                .then(|| connection(letter))
                .flatten()
            {
                Some((remote, connected)) => (share_name(&remote), !connected),
                None => (String::new(), false),
            };
            let bus = (drive_type != DRIVE_REMOTE)
                .then(|| bus_type(letter))
                .flatten();
            Some(Volume {
                root: root.into(),
                letter: Some(letter),
                name,
                kind: windows_kind(drive_type, bus),
                file_system: None,
                offline,
            })
        })
        .collect();
    for (letter, remote) in remembered() {
        if !volumes.iter().any(|v| v.letter == Some(letter)) {
            volumes.push(Volume {
                root: format!("{letter}:\\").into(),
                letter: Some(letter),
                name: share_name(&remote),
                kind: Kind::Network,
                file_system: None,
                offline: true,
            });
        }
    }
    volumes
}

pub fn details(volume: &Volume) -> Details {
    quietly(|| read_details(volume))
}

pub fn space(path: &Path) -> Option<Space> {
    quietly(|| read_space(path))
}

/// Runs `read` with Windows' critical-error dialogs off on this thread, so an
/// empty card reader or disc drive fails at once instead of asking the person
/// to insert a disk.
fn quietly<T>(read: impl FnOnce() -> T) -> T {
    let mut previous = 0;
    // SAFETY: only this thread's error mode changes, and it's put back below.
    unsafe {
        SetThreadErrorMode(
            SEM_FAILCRITICALERRORS | SEM_NOOPENFILEERRORBOX,
            &mut previous,
        )
    };
    let result = read();
    // SAFETY: as above.
    unsafe { SetThreadErrorMode(previous, std::ptr::null_mut()) };
    result
}

fn read_details(volume: &Volume) -> Details {
    let mut root = volume.root.to_string_lossy().into_owned();
    if !root.ends_with('\\') {
        root.push('\\');
    }
    let (mut label, mut file_system) = ([0u16; 261], [0u16; 261]);
    // SAFETY: `root` is NUL-terminated and both buffers hold the lengths given.
    let read = unsafe {
        GetVolumeInformationW(
            wide(&root).as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            file_system.as_mut_ptr(),
            file_system.len() as u32,
        )
    };
    if read == 0 {
        // SAFETY: no arguments; read right after the failed call.
        return if unsafe { GetLastError() } == ERROR_NOT_READY {
            Details::NoMedia
        } else {
            Details::Unreachable
        };
    }
    Details::Ready {
        label: text(&label),
        file_system: text(&file_system),
        space: read_space(&volume.root),
    }
}

fn read_space(path: &Path) -> Option<Space> {
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: the path is NUL-terminated and the counts are valid to write.
    let read = unsafe {
        GetDiskFreeSpaceExW(
            wide(&path.to_string_lossy()).as_ptr(),
            &mut free,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    (read != 0).then_some(Space { free, total })
}

/// The share mapped to `letter` and whether it's connected; `None` when
/// the letter isn't a mapped drive.
fn connection(letter: char) -> Option<(String, bool)> {
    let local = wide(&format!("{letter}:"));
    let mut remote = [0u16; 1024];
    let mut len = remote.len() as u32;
    // SAFETY: `local` is NUL-terminated and `remote` holds `len` characters.
    let result = unsafe { WNetGetConnectionW(local.as_ptr(), remote.as_mut_ptr(), &mut len) };
    let connected = match result {
        NO_ERROR => true,
        ERROR_CONNECTION_UNAVAIL => false,
        _ => return None,
    };
    Some((text(&remote)?, connected))
}

/// The storage bus of the drive at `letter` (`STORAGE_BUS_TYPE`), asked of
/// the device opened with no access, which doesn't touch its media.
fn bus_type(letter: char) -> Option<u32> {
    let device = wide(&format!(r"\\.\{letter}:"));
    // SAFETY: `device` is NUL-terminated; the handle is closed below.
    let handle: HANDLE = unsafe {
        CreateFileW(
            device.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return None;
    }
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    // The descriptor is followed by strings; 1 KB holds what's needed.
    let mut buffer = [0u64; 128];
    let mut returned = 0u32;
    // SAFETY: the query and buffer are valid for the sizes given.
    let asked = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast::<c_void>(),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            buffer.as_mut_ptr().cast::<c_void>(),
            size_of_val(&buffer) as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: the handle came from CreateFileW above.
    unsafe { CloseHandle(handle) };
    if asked == 0 || (returned as usize) < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
        return None;
    }
    // SAFETY: the call filled at least a whole descriptor into the aligned buffer.
    let descriptor = unsafe { &*buffer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
    u32::try_from(descriptor.BusType).ok()
}

/// The drive letters Windows remembers mapping, with their shares.
fn remembered() -> Vec<(char, String)> {
    let mut found = Vec::new();
    let mut handle: HANDLE = std::ptr::null_mut();
    // SAFETY: the handle is closed below.
    let opened = unsafe {
        WNetOpenEnumW(
            RESOURCE_REMEMBERED,
            RESOURCETYPE_DISK,
            0,
            std::ptr::null(),
            &mut handle,
        )
    };
    if opened != NO_ERROR {
        return found;
    }
    let mut buffer = vec![0u64; 2048];
    loop {
        let (mut count, mut size) = (u32::MAX, size_of_val(buffer.as_slice()) as u32);
        // SAFETY: the buffer holds `size` bytes, aligned for NETRESOURCEW.
        let result =
            unsafe { WNetEnumResourceW(handle, &mut count, buffer.as_mut_ptr().cast(), &mut size) };
        if result != NO_ERROR {
            break;
        }
        // SAFETY: the call wrote `count` records at the start of the buffer.
        let records = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<NETRESOURCEW>(), count as usize)
        };
        for record in records {
            // SAFETY: the names point into the buffer, NUL-terminated, or are null.
            let (local, remote) =
                unsafe { (pointed(record.lpLocalName), pointed(record.lpRemoteName)) };
            if let (Some(local), Some(remote)) = (local, remote)
                && let Some(letter) = local.chars().next().filter(char::is_ascii_alphabetic)
            {
                found.push((letter.to_ascii_uppercase(), remote));
            }
        }
    }
    // SAFETY: opened above.
    unsafe { WNetCloseEnum(handle) };
    found
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The text before the first NUL in `buffer`; `None` when that's empty.
fn text(buffer: &[u16]) -> Option<String> {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    (end > 0).then(|| String::from_utf16_lossy(&buffer[..end]))
}

/// The NUL-terminated text at `pointer`.
///
/// # Safety
///
/// `pointer` is null or points to a NUL-terminated UTF-16 string.
unsafe fn pointed(pointer: *const u16) -> Option<String> {
    if pointer.is_null() {
        return None;
    }
    // SAFETY: the string ends at its NUL, as the caller promises.
    let len = (0..)
        .take_while(|&i| unsafe { *pointer.add(i) } != 0)
        .count();
    // SAFETY: `len` characters before the NUL are readable.
    text(unsafe { std::slice::from_raw_parts(pointer, len) })
}
