//! Drive letters as Explorer shows them, with mapped drives that are
//! remembered but not connected.

use std::{
    ffi::c_void,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use windows_sys::{
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                CM_DEVCAP_REMOVABLE, CM_DRP_CAPABILITIES, CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
                CM_Get_DevNode_Registry_PropertyW, CM_Get_Device_Interface_List_SizeW,
                CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_PropertyW, CM_Get_Parent,
                CM_LOCATE_DEVNODE_NORMAL, CM_Locate_DevNodeW, CM_Request_Device_EjectW,
                CR_REMOVE_VETOED, CR_SUCCESS, PNP_VETO_TYPE,
            },
            Properties::DEVPKEY_Device_InstanceId,
        },
        Foundation::{
            CloseHandle, ERROR_CONNECTION_UNAVAIL, ERROR_NO_MEDIA_IN_DRIVE, ERROR_NOT_READY, FALSE,
            GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE, INVALID_HANDLE_VALUE, NO_ERROR,
        },
        NetworkManagement::WNet::{
            NETRESOURCEW, RESOURCE_REMEMBERED, RESOURCETYPE_DISK, WNetAddConnection2W,
            WNetCancelConnection2W, WNetCloseEnum, WNetEnumResourceW, WNetGetConnectionW,
            WNetOpenEnumW,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_DEVICE_CD_ROM, FILE_DEVICE_DVD, FILE_SHARE_READ, FILE_SHARE_WRITE,
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
            OPEN_EXISTING,
        },
        Storage::Vhd::{
            DETACH_VIRTUAL_DISK_FLAG_NONE, DetachVirtualDisk,
            GET_STORAGE_DEPENDENCY_FLAG_HOST_VOLUMES, GetStorageDependencyInformation,
            OPEN_VIRTUAL_DISK_FLAG_NONE, OpenVirtualDisk, STORAGE_DEPENDENCY_INFO,
            STORAGE_DEPENDENCY_INFO_VERSION_2, VIRTUAL_DISK_ACCESS_DETACH, VIRTUAL_STORAGE_TYPE,
            VIRTUAL_STORAGE_TYPE_DEVICE_ISO,
        },
        System::{
            Diagnostics::Debug::{
                SEM_FAILCRITICALERRORS, SEM_NOOPENFILEERRORBOX, SetThreadErrorMode,
            },
            IO::DeviceIoControl,
            Ioctl::{
                FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GUID_DEVINTERFACE_DISK,
                IOCTL_STORAGE_EJECT_MEDIA, IOCTL_STORAGE_GET_DEVICE_NUMBER,
                IOCTL_STORAGE_MEDIA_REMOVAL, IOCTL_STORAGE_QUERY_PROPERTY, PREVENT_MEDIA_REMOVAL,
                PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_DEVICE_NUMBER,
                STORAGE_PROPERTY_QUERY, StorageDeviceProperty,
            },
        },
    },
    core::GUID,
};

use super::{Details, Kind, Space, Volume, share_name, veto_reason, windows_kind};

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
            let (bus, device) = if drive_type == DRIVE_REMOTE {
                (None, None)
            } else {
                storage(letter)
            };
            Some(Volume {
                root: root.into(),
                letter: Some(letter),
                name,
                kind: windows_kind(drive_type, bus),
                file_system: None,
                offline,
                device,
                mounted: true,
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
                device: None,
                mounted: true,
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
    let root = with_backslash(&volume.root);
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
            wide(&with_backslash(path)).as_ptr(),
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

/// The storage bus of the drive at `letter` (`STORAGE_BUS_TYPE`) and the
/// device it's on: `cdrom 0` or `disk 2`. Both are asked of the device opened
/// with no access, which doesn't touch its media.
fn storage(letter: char) -> (Option<u32>, Option<String>) {
    let Ok(drive) = Handle::open(&volume_path(letter), 0) else {
        return (None, None);
    };
    let device = drive.device_number().map(|(disc, number)| {
        let kind = if disc { "cdrom" } else { "disk" };
        format!("{kind} {number}")
    });
    (drive.bus_type(), device)
}

/// The drive letter's volume as a device path: `\\.\E:`.
fn volume_path(letter: char) -> Vec<u16> {
    wide(&format!(r"\\.\{letter}:"))
}

/// Ejects the device behind `volume`'s drive letter, or disconnects the
/// mapped drive there.
pub fn eject(volume: &Volume) -> Result<(), String> {
    let Some(letter) = volume.letter else {
        return Err("it has no drive letter".into());
    };
    quietly(|| match volume.kind {
        Kind::Network => disconnect(letter),
        // A USB disc drive is removable itself, but it's the disc that's ejected.
        Kind::Disc => eject_media(&volume_path(letter), GENERIC_READ),
        _ => eject_device(letter),
    })
}

pub fn mount(volume: &Volume) -> Result<PathBuf, String> {
    if let Some(letter) = volume.letter
        && volume.offline
    {
        connect(letter)?;
    }
    Ok(volume.root.clone())
}

/// Connects the mapped drive remembered at `letter`, unless it's connected by
/// now or no longer mapped. Windows asks no one for a login here.
fn connect(letter: char) -> Result<(), String> {
    let Some((remote, false)) = connection(letter) else {
        return Ok(());
    };
    let (mut local, mut remote) = (wide(&format!("{letter}:")), wide(&remote));
    let share = NETRESOURCEW {
        dwType: RESOURCETYPE_DISK,
        lpLocalName: local.as_mut_ptr(),
        lpRemoteName: remote.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: the names are NUL-terminated and outlive the call; no user or
    // password means the saved login.
    let result = unsafe { WNetAddConnection2W(&share, std::ptr::null(), std::ptr::null(), 0) };
    if result == NO_ERROR {
        Ok(())
    } else {
        Err(os_message(result))
    }
}

fn disconnect(letter: char) -> Result<(), String> {
    let local = wide(&format!("{letter}:"));
    // SAFETY: `local` is NUL-terminated.
    let result = unsafe { WNetCancelConnection2W(local.as_ptr(), 0, FALSE) };
    if result == NO_ERROR {
        Ok(())
    } else {
        Err(os_message(result))
    }
}

/// Ejects the removable device behind the drive at `letter`. Media in a
/// reader that isn't removable itself is ejected on its own.
fn eject_device(letter: char) -> Result<(), String> {
    let path = volume_path(letter);
    let drive = Handle::open(&path, 0).map_err(os_message)?;
    let device = drive.device_number();
    // An open handle on the device would veto its ejection.
    drop(drive);
    match device.and_then(|(_, number)| removable_ancestor(number)) {
        Some(node) => eject_node(node),
        None => eject_media(&path, GENERIC_READ | GENERIC_WRITE),
    }
}

/// The nearest removable ancestor of disk `number`, as a device node: the USB
/// device of a USB stick.
fn removable_ancestor(number: u32) -> Option<u32> {
    let mut node = interfaces(&GUID_DEVINTERFACE_DISK)
        .into_iter()
        .find(|path| {
            Handle::open(path, 0).is_ok_and(|disk| disk.device_number() == Some((false, number)))
        })
        .and_then(|path| device_node(&path))?;
    loop {
        let mut parent = 0;
        // SAFETY: `parent` is valid to write.
        if unsafe { CM_Get_Parent(&mut parent, node, 0) } != CR_SUCCESS {
            return None;
        }
        node = parent;
        if is_removable(node) {
            return Some(node);
        }
    }
}

/// The present device interfaces of `class`, as NUL-terminated paths.
fn interfaces(class: &GUID) -> Vec<Vec<u16>> {
    let mut len = 0;
    // SAFETY: the count and GUID are valid to read and write.
    let sized = unsafe {
        CM_Get_Device_Interface_List_SizeW(
            &mut len,
            class,
            std::ptr::null(),
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if sized != CR_SUCCESS {
        return Vec::new();
    }
    let mut list = vec![0u16; len as usize];
    // SAFETY: the buffer holds `len` characters, as the call above asked for.
    let filled = unsafe {
        CM_Get_Device_Interface_ListW(
            class,
            std::ptr::null(),
            list.as_mut_ptr(),
            len,
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
        )
    };
    if filled != CR_SUCCESS {
        return Vec::new();
    }
    list.split(|&c| c == 0)
        .filter(|path| !path.is_empty())
        .map(|path| path.iter().copied().chain([0]).collect())
        .collect()
}

/// The device node of the device at the interface path `path`.
fn device_node(path: &[u16]) -> Option<u32> {
    let mut id = [0u16; 512];
    let (mut kind, mut size) = (0, size_of_val(&id) as u32);
    // SAFETY: the buffer is `size` bytes long and `path` is NUL-terminated.
    let read = unsafe {
        CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            id.as_mut_ptr().cast::<u8>(),
            &mut size,
            0,
        )
    };
    if read != CR_SUCCESS {
        return None;
    }
    let mut node = 0;
    // SAFETY: the buffer's text is NUL-terminated and `node` is valid to write.
    let located = unsafe { CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) };
    (located == CR_SUCCESS).then_some(node)
}

/// Whether the device can be removed while Windows runs.
fn is_removable(node: u32) -> bool {
    let (mut capabilities, mut size) = (0u32, size_of::<u32>() as u32);
    // SAFETY: the buffer is `size` bytes long, as the registry value is.
    let read = unsafe {
        CM_Get_DevNode_Registry_PropertyW(
            node,
            CM_DRP_CAPABILITIES,
            std::ptr::null_mut(),
            (&raw mut capabilities).cast::<c_void>(),
            &mut size,
            0,
        )
    };
    read == CR_SUCCESS && capabilities & CM_DEVCAP_REMOVABLE != 0
}

/// Asks PnP to eject the device `node`, some times over, since what opened
/// it for a moment, such as the indexer, lets go of it again.
fn eject_node(node: u32) -> Result<(), String> {
    let mut reason = String::new();
    for attempt in 0..3 {
        if attempt > 0 {
            thread::sleep(Duration::from_millis(500));
        }
        let (mut veto, mut name): (PNP_VETO_TYPE, _) = (0, [0u16; 260]);
        // SAFETY: the veto type and name are valid to write, and the name
        // buffer keeps Windows from showing a dialog instead.
        let result = unsafe {
            CM_Request_Device_EjectW(node, &mut veto, name.as_mut_ptr(), name.len() as u32, 0)
        };
        match result {
            CR_SUCCESS if veto == 0 => return Ok(()),
            CR_SUCCESS | CR_REMOVE_VETOED => {
                reason = veto_reason(veto, &text(&name).unwrap_or_default())
            }
            other => reason = format!("Windows refused (error {other})"),
        }
    }
    Err(reason)
}

/// Ejects the media in the drive at `path`, as Microsoft's KB165721 does:
/// lock the volume, dismount it, allow the media's removal, eject. An empty
/// drive opens its tray, and a mounted image's drive goes away. A disc drive
/// takes read `access` alone; other drives need writing too.
fn eject_media(path: &[u16], access: u32) -> Result<(), String> {
    let drive = Handle::open(path, access).map_err(os_message)?;
    let image = drive.image_file();
    let mut lock = drive.control(FSCTL_LOCK_VOLUME, None::<&()>, &mut []);
    for _ in 1..3 {
        // Only a drive in use is worth trying again, not an empty one.
        if matches!(lock, Ok(_) | Err(ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE)) {
            break;
        }
        thread::sleep(Duration::from_millis(500));
        lock = drive.control(FSCTL_LOCK_VOLUME, None::<&()>, &mut []);
    }
    match lock {
        Ok(_) => {
            drive
                .control(FSCTL_DISMOUNT_VOLUME, None::<&()>, &mut [])
                .map_err(os_message)?;
        }
        Err(ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE) => {}
        Err(_) => return Err("a program has a file open on it".into()),
    }
    // Ejecting an image's media would leave its drive behind, empty.
    if let Some(image) = image {
        return detach_image(&image);
    }
    let allowed = PREVENT_MEDIA_REMOVAL {
        PreventMediaRemoval: false,
    };
    drive
        .control(IOCTL_STORAGE_MEDIA_REMOVAL, Some(&allowed), &mut [])
        .map_err(os_message)?;
    drive
        .control(IOCTL_STORAGE_EJECT_MEDIA, None::<&()>, &mut [])
        .map_err(os_message)?;
    Ok(())
}

/// Takes away the drive that the ISO file `image` is mounted as, even
/// from under open files.
fn detach_image(image: &[u16]) -> Result<(), String> {
    // All zeros: Windows tells the image's type itself.
    let any_type = VIRTUAL_STORAGE_TYPE::default();
    let mut disk: HANDLE = std::ptr::null_mut();
    // SAFETY: `image` is NUL-terminated and `disk` is valid to write.
    let opened = unsafe {
        OpenVirtualDisk(
            &any_type,
            image.as_ptr(),
            VIRTUAL_DISK_ACCESS_DETACH,
            OPEN_VIRTUAL_DISK_FLAG_NONE,
            std::ptr::null(),
            &mut disk,
        )
    };
    if opened != NO_ERROR {
        return Err(os_message(opened));
    }
    let disk = Handle(disk);
    // SAFETY: the handle is open.
    let detached = unsafe { DetachVirtualDisk(disk.0, DETACH_VIRTUAL_DISK_FLAG_NONE, 0) };
    if detached == NO_ERROR {
        Ok(())
    } else {
        Err(os_message(detached))
    }
}

/// What Windows says of the error `code`, without its number.
fn os_message(code: u32) -> String {
    let message = std::io::Error::from_raw_os_error(code as i32).to_string();
    let message = message
        .rsplit_once(" (os error ")
        .map_or(message.as_str(), |(words, _)| words);
    message.trim_end_matches('.').to_string()
}

/// A device or volume opened for control calls, closed when dropped.
struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle was opened by `open` and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

impl Handle {
    /// Opens `path`, such as `\\.\E:` or a device interface's, for `access`,
    /// sharing it with everything else. `Err` gives Windows' error code.
    fn open(path: &[u16], access: u32) -> Result<Handle, u32> {
        // SAFETY: `path` is NUL-terminated; the handle is closed when dropped.
        let handle = unsafe {
            CreateFileW(
                path.as_ptr(),
                access,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            // SAFETY: read right after the failed call.
            Err(unsafe { GetLastError() })
        } else {
            Ok(Handle(handle))
        }
    }

    /// Runs the control call `code` with `input`, its answer in `output`;
    /// gives how many bytes it answered, or Windows' error code.
    fn control<I>(&self, code: u32, input: Option<&I>, output: &mut [u64]) -> Result<usize, u32> {
        let mut returned = 0u32;
        // SAFETY: the input and output are valid for the sizes given.
        let done = unsafe {
            DeviceIoControl(
                self.0,
                code,
                input.map_or(std::ptr::null(), |i| (&raw const *i).cast::<c_void>()),
                input.map_or(0, |_| size_of::<I>() as u32),
                output.as_mut_ptr().cast::<c_void>(),
                size_of_val(output) as u32,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        if done == 0 {
            // SAFETY: read right after the failed call.
            Err(unsafe { GetLastError() })
        } else {
            Ok(returned as usize)
        }
    }

    /// The storage bus the device is on (`STORAGE_BUS_TYPE`).
    fn bus_type(&self) -> Option<u32> {
        let query = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        // The descriptor is followed by strings; 1 KB holds what's needed.
        let mut answer = [0u64; 128];
        let returned = self
            .control(IOCTL_STORAGE_QUERY_PROPERTY, Some(&query), &mut answer)
            .ok()?;
        if returned < size_of::<STORAGE_DEVICE_DESCRIPTOR>() {
            return None;
        }
        // SAFETY: the call filled at least a whole descriptor into the aligned buffer.
        let descriptor = unsafe { &*answer.as_ptr().cast::<STORAGE_DEVICE_DESCRIPTOR>() };
        u32::try_from(descriptor.BusType).ok()
    }

    /// The ISO file the volume is mounted from, as a NUL-terminated path;
    /// `None` for a real drive or another kind of image.
    fn image_file(&self) -> Option<Vec<u16>> {
        // The paths follow the records; 4 KB holds them.
        let mut answer = [0u64; 512];
        let info = answer.as_mut_ptr().cast::<STORAGE_DEPENDENCY_INFO>();
        let mut used = 0;
        // SAFETY: the buffer is aligned and as long as given, and the version
        // set says which records to fill.
        let read = unsafe {
            (*info).Version = STORAGE_DEPENDENCY_INFO_VERSION_2;
            GetStorageDependencyInformation(
                self.0,
                GET_STORAGE_DEPENDENCY_FLAG_HOST_VOLUMES,
                size_of_val(&answer) as u32,
                info,
                &mut used,
            )
        };
        // SAFETY: the call filled `info` in.
        if read != NO_ERROR || unsafe { (*info).NumberEntries } == 0 {
            return None;
        }
        // SAFETY: there's a record, and its paths point into the buffer.
        let (host, path) = unsafe {
            let record = &(*info).Anonymous.Version2Entries[0];
            // A virtual hard disk could lose what's being written to it.
            if record.VirtualStorageType.DeviceId != VIRTUAL_STORAGE_TYPE_DEVICE_ISO {
                return None;
            }
            (
                pointed(record.HostVolumeName)?,
                pointed(record.DependentVolumeRelativePath)?,
            )
        };
        Some(wide(&(host + &path)))
    }

    /// Whether the device is an optical drive, and its number.
    fn device_number(&self) -> Option<(bool, u32)> {
        let mut answer = [0u64; 2];
        let returned = self
            .control(IOCTL_STORAGE_GET_DEVICE_NUMBER, None::<&()>, &mut answer)
            .ok()?;
        if returned < size_of::<STORAGE_DEVICE_NUMBER>() {
            return None;
        }
        // SAFETY: the call filled a whole STORAGE_DEVICE_NUMBER into the aligned buffer.
        let number = unsafe { &*answer.as_ptr().cast::<STORAGE_DEVICE_NUMBER>() };
        let disc = matches!(number.DeviceType, FILE_DEVICE_CD_ROM | FILE_DEVICE_DVD);
        Some((disc, number.DeviceNumber))
    }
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

/// `path` ending in a backslash, as the volume calls want of a share's root.
fn with_backslash(path: &Path) -> String {
    let mut text = path.to_string_lossy().into_owned();
    if !text.ends_with('\\') {
        text.push('\\');
    }
    text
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
