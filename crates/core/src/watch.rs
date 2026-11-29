//! Watching a folder on Windows without locking the folders above it.
//!
//! Watching a folder means holding a handle open on it, and Windows refuses
//! to rename, move or bin any folder above an open handle: a pane showing
//! `a\b` would keep everyone, spud's other pane included, from renaming `a`.
//! So the handle carries a read-handle oplock, Windows' way for a holder to
//! hear that another program needs the folder. Renaming, moving or deleting
//! the folder or any folder above it breaks the oplock and waits for the
//! handle to close; [`Watcher`] closes it at once, reports a change, opens
//! the folder again once the other program is done, and reports a change
//! again for anything changed while it wasn't watching.
//!
//! An open handle also keeps its drive from being ejected. Windows asks those
//! who registered their handle before it ejects a drive, and tells them when a
//! program tries to lock one to eject its media; the watch closes its handle
//! then too, and stays away for a moment so the eject can go through.

use std::{
    ffi::c_void,
    io,
    mem::{size_of_val, zeroed},
    os::windows::ffi::OsStrExt,
    path::Path,
    ptr,
    sync::{Arc, mpsc},
    thread,
    time::Duration,
};

use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::{
            CM_NOTIFY_ACTION, CM_NOTIFY_ACTION_DEVICECUSTOMEVENT,
            CM_NOTIFY_ACTION_DEVICEQUERYREMOVE, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
            CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE, CM_Register_Notification,
            CM_Unregister_Notification, CR_SUCCESS, HCMNOTIFICATION,
        },
        Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OVERLAPPED, FILE_LIST_DIRECTORY,
            FILE_NOTIFY_CHANGE_ATTRIBUTES, FILE_NOTIFY_CHANGE_DIR_NAME,
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
            ReadDirectoryChangesW,
        },
        System::{
            IO::{CancelIoEx, DeviceIoControl, GetOverlappedResult, OVERLAPPED},
            Ioctl::{
                FSCTL_REQUEST_OPLOCK, OPLOCK_LEVEL_CACHE_HANDLE, OPLOCK_LEVEL_CACHE_READ,
                REQUEST_OPLOCK_CURRENT_VERSION, REQUEST_OPLOCK_INPUT_BUFFER,
                REQUEST_OPLOCK_INPUT_FLAG_REQUEST, REQUEST_OPLOCK_OUTPUT_BUFFER,
            },
            Threading::{
                CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
            },
        },
        UI::WindowsAndMessaging::GUID_IO_VOLUME_LOCK,
    },
    core::GUID,
};

/// How long a watch that let go of its folder waits before opening it again,
/// so the program that needed the folder can finish with it.
const LET_GO: Duration = Duration::from_millis(50);

/// How long a watch whose folder couldn't be opened again waits to try once
/// more, and how long one stays away from a drive being ejected.
const RETRY: Duration = Duration::from_secs(1);

/// How long Windows, asking to eject a drive, is made to wait at most for the
/// watch to close its folder.
const LEAVE_BY: Duration = Duration::from_secs(2);

/// Watches one folder from a thread of its own until dropped.
pub struct Watcher {
    stop: Arc<Event>,
}

impl Watcher {
    /// Starts watching `dir`, calling `changed` from another thread whenever
    /// an item in it may have been added, removed, renamed or changed, or the
    /// folder or one above it is being renamed, moved or deleted. Each change
    /// is usually told twice: at once, and again when the watch, which lets go
    /// of the folder for a moment after each change, is back on it.
    ///
    /// Fails when the folder can't be opened, or when its drive can't tell
    /// spud that another program needs the folder, as network shares can't:
    /// watching it there would lock the folders above it.
    pub fn new(dir: &Path, changed: impl Fn() + Send + 'static) -> io::Result<Self> {
        let stop = Arc::new(Event::new()?);
        let (started, start) = mpsc::sync_channel(1);
        thread::spawn({
            let (dir, stop) = (dir.to_path_buf(), stop.clone());
            // Windows cancels a thread's pending I/O when the thread ends, so
            // one thread opens, waits on and closes every handle.
            move || run(&dir, &stop, started, changed)
        });
        start
            .recv()
            .map_err(|_| io::Error::other("the watch ended"))??;
        Ok(Self { stop })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.set();
    }
}

/// Reports changes to `dir` until `stop` is set, letting go of the folder
/// after each one; tells `started` whether the first watch could start, and
/// ends at once if it couldn't.
fn run(dir: &Path, stop: &Event, started: mpsc::SyncSender<io::Result<()>>, changed: impl Fn()) {
    let mut started = Some(started);
    loop {
        match Watch::new(dir) {
            Ok(watch) => {
                match started.take() {
                    Some(started) => {
                        started.send(Ok(())).ok();
                    }
                    // Whatever changed while the folder was let go sent no notice.
                    None => changed(),
                }
                let woke = watch.wait(stop);
                // Closing the folder lets a program waiting for it go ahead.
                drop(watch);
                let away = match woke {
                    Woke::Stopped => return,
                    Woke::Changed => {
                        changed();
                        LET_GO
                    }
                    // Told of a change, the pane would open the folder in the eject's way.
                    Woke::Asked => RETRY,
                };
                if stop.wait(away) {
                    return;
                }
            }
            Err(error) => {
                if let Some(started) = started.take() {
                    started.send(Err(error)).ok();
                    return;
                }
                // The pane moves on from a folder that's gone; anything else
                // gets another try.
                if stop.wait(RETRY) {
                    return;
                }
            }
        }
    }
}

/// The folder open, with its oplock held and a wait for changes in it
/// started. Most changes break the oplock too, but deleting a folder inside
/// doesn't, so the wait for changes is what hears of those.
struct Watch {
    folder: HANDLE,
    oplock: Box<Pending<REQUEST_OPLOCK_OUTPUT_BUFFER>>,
    changes: Box<Pending<[u32; 256]>>,
    ejecting: Box<Ejecting>,
    /// Null when Windows couldn't register it.
    notices: HCMNOTIFICATION,
}

/// What ended a wait on a [`Watch`].
enum Woke {
    Stopped,
    /// Something changed in the folder, or another program needs it.
    Changed,
    /// Something is about to eject the folder's drive.
    Asked,
}

/// What the watch and Windows' notices about its drive tell each other.
struct Ejecting {
    asked: Event,
    closed: Event,
}

/// Takes Windows' notices about the drive of a registered folder; `ejecting`
/// is its [`Ejecting`].
unsafe extern "system" fn on_notice(
    _: HCMNOTIFICATION,
    ejecting: *const c_void,
    action: CM_NOTIFY_ACTION,
    data: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    // SAFETY: the watch unregisters before freeing it, which waits for this to return.
    let ejecting = unsafe { &*ejecting.cast::<Ejecting>() };
    match action {
        CM_NOTIFY_ACTION_DEVICEQUERYREMOVE => {
            ejecting.asked.set();
            // Windows goes on to eject once this returns.
            ejecting.closed.wait(LEAVE_BY);
        }
        // SAFETY: a custom event of a registered handle carries its GUID.
        CM_NOTIFY_ACTION_DEVICECUSTOMEVENT
            if same_guid(
                unsafe { (*data).u.DeviceHandle.EventGuid },
                GUID_IO_VOLUME_LOCK,
            ) =>
        {
            ejecting.asked.set();
        }
        _ => {}
    }
    // Zero agrees to the eject.
    0
}

fn same_guid(a: GUID, b: GUID) -> bool {
    (a.data1, a.data2, a.data3, a.data4) == (b.data1, b.data2, b.data3, b.data4)
}

impl Watch {
    fn new(dir: &Path) -> io::Result<Self> {
        let out = REQUEST_OPLOCK_OUTPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_OUTPUT_BUFFER>() as u16,
            ..Default::default()
        };
        let (oplock, changes) = (Pending::new(out)?, Pending::new([0; 256])?);
        let ejecting = Box::new(Ejecting {
            asked: Event::new()?,
            closed: Event::new()?,
        });
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: `wide` ends in a NUL.
        let folder = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OVERLAPPED,
                ptr::null_mut(),
            )
        };
        if folder == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut watch = Self {
            folder,
            oplock,
            changes,
            ejecting,
            notices: ptr::null_mut(),
        };

        let input = REQUEST_OPLOCK_INPUT_BUFFER {
            StructureVersion: REQUEST_OPLOCK_CURRENT_VERSION as u16,
            StructureLength: size_of::<REQUEST_OPLOCK_INPUT_BUFFER>() as u16,
            RequestedOplockLevel: OPLOCK_LEVEL_CACHE_READ | OPLOCK_LEVEL_CACHE_HANDLE,
            Flags: REQUEST_OPLOCK_INPUT_FLAG_REQUEST,
        };
        let oplock = &mut *watch.oplock;
        // SAFETY: the output and OVERLAPPED are boxed, and dropping the watch
        // waits for the request to end before freeing them.
        let done = unsafe {
            DeviceIoControl(
                folder,
                FSCTL_REQUEST_OPLOCK,
                (&raw const input).cast(),
                size_of_val(&input) as u32,
                (&raw mut oplock.out).cast(),
                size_of_val(&oplock.out) as u32,
                ptr::null_mut(),
                &mut oplock.overlapped,
            )
        };
        // A granted oplock stays pending until it breaks.
        let error = io::Error::last_os_error();
        if done != 0 {
            return Err(io::Error::other("oplock not granted"));
        }
        if error.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(error);
        }
        oplock.started = true;

        let changes = &mut *watch.changes;
        // SAFETY: as for the oplock request.
        let queued = unsafe {
            ReadDirectoryChangesW(
                folder,
                changes.out.as_mut_ptr().cast(),
                size_of_val(&changes.out) as u32,
                0,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES
                    | FILE_NOTIFY_CHANGE_SIZE
                    | FILE_NOTIFY_CHANGE_LAST_WRITE,
                ptr::null_mut(),
                &mut changes.overlapped,
                None,
            )
        };
        if queued == 0 {
            return Err(io::Error::last_os_error());
        }
        changes.started = true;

        // SAFETY: CM_NOTIFY_FILTER is plain data.
        let mut filter: CM_NOTIFY_FILTER = unsafe { zeroed() };
        filter.cbSize = size_of::<CM_NOTIFY_FILTER>() as u32;
        filter.FilterType = CM_NOTIFY_FILTER_TYPE_DEVICEHANDLE;
        filter.u.DeviceHandle.hTarget = folder;
        // SAFETY: the context is boxed, and dropping the watch unregisters before freeing it.
        let registered = unsafe {
            CM_Register_Notification(
                &filter,
                (&raw const *watch.ejecting).cast(),
                Some(on_notice),
                &mut watch.notices,
            )
        };
        if registered != CR_SUCCESS {
            watch.notices = ptr::null_mut();
        }
        Ok(watch)
    }

    /// Blocks until something changes in the folder, another program needs it
    /// or its drive, or `stop` is set.
    fn wait(&self, stop: &Event) -> Woke {
        let events = [
            stop.0,
            self.ejecting.asked.0,
            self.oplock.event.0,
            self.changes.event.0,
        ];
        // SAFETY: all four are open event handles.
        let woke = unsafe { WaitForMultipleObjects(4, events.as_ptr(), 0, INFINITE) };
        if woke == WAIT_OBJECT_0 {
            Woke::Stopped
        } else if woke == WAIT_OBJECT_0 + 1 {
            Woke::Asked
        } else {
            Woke::Changed
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.oplock.finish(self.folder);
        self.changes.finish(self.folder);
        // SAFETY: nothing is pending on the handle any more.
        unsafe { CloseHandle(self.folder) };
        // A notice being taken waits for this, and unregistering waits for the notice.
        self.ejecting.closed.set();
        if !self.notices.is_null() {
            // SAFETY: registered by `new`, and this isn't the notice's thread.
            unsafe { CM_Unregister_Notification(self.notices) };
        }
    }
}

/// One overlapped request and the memory Windows writes to while it's
/// pending, boxed so it stays put.
struct Pending<T> {
    overlapped: OVERLAPPED,
    out: T,
    event: Event,
    started: bool,
}

impl<T> Pending<T> {
    fn new(out: T) -> io::Result<Box<Self>> {
        let event = Event::new()?;
        // SAFETY: OVERLAPPED is plain data, and all zeros is its starting state.
        let mut overlapped: OVERLAPPED = unsafe { zeroed() };
        overlapped.hEvent = event.0;
        Ok(Box::new(Self {
            overlapped,
            out,
            event,
            started: false,
        }))
    }

    /// Cancels the request if it's still pending and waits until Windows is
    /// done with its memory.
    fn finish(&mut self, folder: HANDLE) {
        if self.started {
            let mut moved = 0;
            // SAFETY: `overlapped` is the one the request was started with.
            unsafe {
                CancelIoEx(folder, &self.overlapped);
                GetOverlappedResult(folder, &self.overlapped, &mut moved, 1);
            }
        }
    }
}

/// A manual-reset Windows event.
struct Event(HANDLE);

// SAFETY: an event handle may be set and waited on from any thread.
unsafe impl Send for Event {}
unsafe impl Sync for Event {}

impl Event {
    fn new() -> io::Result<Self> {
        // SAFETY: no attributes or name; manual reset, not set.
        let event = unsafe { CreateEventW(ptr::null(), 1, 0, ptr::null()) };
        if event.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(event))
        }
    }

    fn set(&self) {
        // SAFETY: the handle is an open event.
        unsafe { SetEvent(self.0) };
    }

    /// Waits up to `limit` for the event to be set; whether it was.
    fn wait(&self, limit: Duration) -> bool {
        // SAFETY: the handle is an open event.
        unsafe { WaitForSingleObject(self.0, limit.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is open and owned by this event.
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, sync::mpsc::Receiver};

    /// A fresh `<temp>\spud-watch-<pid>-<name>\a\b`, returned as its root.
    fn nested(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("spud-watch-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("a").join("b")).unwrap();
        root
    }

    fn watch(dir: &Path) -> io::Result<(Watcher, Receiver<()>)> {
        let (tell, heard) = mpsc::channel();
        let watcher = Watcher::new(dir, move || {
            tell.send(()).ok();
        })?;
        Ok((watcher, heard))
    }

    #[test]
    fn an_item_added_is_reported() {
        let root = nested("added");
        let (watcher, heard) = watch(&root.join("a").join("b")).unwrap();
        fs::write(root.join("a").join("b").join("new.txt"), "").unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        drop(watcher);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_folder_above_a_watched_one_can_be_renamed() {
        let root = nested("parent");
        let (watcher, heard) = watch(&root.join("a").join("b")).unwrap();
        fs::rename(root.join("a"), root.join("a2")).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        drop(watcher);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_watched_folder_can_be_watched_again_after_a_change() {
        let root = nested("again");
        let b = root.join("a").join("b");
        let (watcher, heard) = watch(&b).unwrap();
        fs::write(b.join("one.txt"), "").unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        std::thread::sleep(LET_GO * 4);
        fs::rename(root.join("a"), root.join("a2")).unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        drop(watcher);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_change_made_while_the_folder_is_let_go_is_reported() {
        let root = nested("gap");
        let b = root.join("a").join("b");
        let (watcher, heard) = watch(&b).unwrap();
        fs::write(b.join("one.txt"), "").unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        // The watch let go of the folder before telling of the first change.
        fs::write(b.join("two.txt"), "").unwrap();
        assert!(heard.recv_timeout(Duration::from_secs(2)).is_ok());
        drop(watcher);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_dropped_watcher_reports_nothing() {
        let root = nested("dropped");
        let b = root.join("a").join("b");
        let (watcher, heard) = watch(&b).unwrap();
        drop(watcher);
        fs::write(b.join("late.txt"), "").unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(500)).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_folder_on_a_share_is_not_watched() {
        let root = nested("share");
        let local = root.to_str().unwrap();
        let share = PathBuf::from(format!(r"\\localhost\{}${}", &local[..1], &local[2..]));
        assert!(watch(&share).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
