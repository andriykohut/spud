//! Sending items to the Recycle Bin (the trash on other systems) without ever
//! deleting them for good. Windows deletes an item for good when it can't
//! recycle it, asking first only in a dialog of its own; here such an item is
//! left where it is and handed back, so the caller can ask in its own way.

use std::path::PathBuf;

/// Why an item didn't go to the Recycle Bin. It's left where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotBinned {
    /// It can't go there: its drive has no Recycle Bin or trash, the bin is
    /// turned off, or the item is bigger than the bin (Windows only).
    CantGo,
    /// The OS failed on it, for this reason.
    Failed(String),
}

/// Sends `paths` to the Recycle Bin and returns the ones that didn't go, with
/// why; paths already gone are skipped. None of `paths` may be inside another
/// one: Windows asks about such an item in a dialog of its own once the outer
/// one is in the bin.
pub fn to_bin(paths: &[PathBuf]) -> Vec<(PathBuf, NotBinned)> {
    os::to_bin(paths)
}

/// Each item this process sent to the Trash that is still where it went
/// there, with that place; for a path sent more than once, only the latest.
#[cfg(target_os = "macos")]
pub fn trashed() -> Vec<(PathBuf, PathBuf)> {
    os::trashed()
}

#[cfg(windows)]
mod os {
    use std::{
        os::windows::ffi::OsStrExt,
        path::{Path, PathBuf},
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
        },
    };

    use windows::{
        Win32::{
            Foundation::E_ABORT,
            Storage::FileSystem::{GetVolumeNameForVolumeMountPointW, GetVolumePathNameW},
            System::{
                Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx},
                Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
            },
            UI::Shell::{
                FOF_ALLOWUNDO, FOF_NO_UI, FOF_WANTNUKEWARNING, FOFX_RECYCLEONDELETE, FileOperation,
                IFileOperation, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
                IShellItem, SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
            },
        },
        core::{ComObject, Error, HRESULT, PCWSTR, Ref, Result, implement, w},
    };

    use super::NotBinned;
    use crate::t;

    thread_local! {
        // Apartment-threaded, the way the trash crate sets up the threads it runs on.
        static COM: () = {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        };
    }

    pub fn to_bin(paths: &[PathBuf]) -> Vec<(PathBuf, NotBinned)> {
        let (folders, files): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
            .iter()
            .partition(|p| p.symlink_metadata().is_ok_and(|m| m.is_dir()));
        let (too_big, files): (Vec<&PathBuf>, Vec<&PathBuf>) =
            files.into_iter().partition(|p| too_big(p));
        let mut left: Vec<(PathBuf, NotBinned)> = too_big
            .into_iter()
            .map(|p| (p.clone(), NotBinned::CantGo))
            .collect();
        // Windows tells the sink about a file too big for the bin inside a folder, but only after
        // its warning would have asked about the folder in a dialog. A file too big on its own it
        // never tells the sink about: `too_big` checks those, and the warning catches the rest.
        for (batch, warn) in [(files, true), (folders, false)] {
            if let Err(why) = shell_bin(&batch, warn) {
                match batch.as_slice() {
                    [one] => left.push(((*one).clone(), why)),
                    // One item that can't go makes Windows refuse the whole batch, so each is tried alone.
                    _ => left.extend(
                        batch
                            .into_iter()
                            .filter_map(|p| Some((p.clone(), shell_bin(&[p], warn).err()?))),
                    ),
                }
            }
        }
        left
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// Whether the file at `path` is bigger than the Recycle Bin of its drive.
    fn too_big(path: &Path) -> bool {
        path.symlink_metadata()
            .is_ok_and(|meta| bin_size(path).is_some_and(|max| meta.len() > max))
    }

    /// The size of the Recycle Bin on `path`'s drive, as its properties set
    /// it; `None` for a drive that has no setting yet, where Windows' own
    /// warning is left to catch a file too big for the bin.
    fn bin_size(path: &Path) -> Option<u64> {
        let mut root = [0u16; 1024];
        unsafe { GetVolumePathNameW(PCWSTR(wide(path).as_ptr()), &mut root) }.ok()?;
        let mut volume = [0u16; 64];
        unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(root.as_ptr()), &mut volume) }.ok()?;
        // `\\?\Volume{guid}\` is filed under its `{guid}`.
        let volume = String::from_utf16_lossy(&volume);
        let guid = &volume[volume.find('{')?..=volume.find('}')?];
        let key: Vec<u16> =
            format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}")
                .encode_utf16()
                .chain([0])
                .collect();
        let (mut megabytes, mut len) = (0u32, 4u32);
        unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                w!("MaxCapacity"),
                RRF_RT_REG_DWORD,
                None,
                Some((&raw mut megabytes).cast()),
                Some(&mut len),
            )
        }
        .ok()
        .ok()?;
        Some(u64::from(megabytes) << 20)
    }

    /// Sends those of `paths` that exist to the Recycle Bin in one operation.
    /// With `warn`, Windows asks in a dialog before deleting an item for good
    /// that the sink let through; without it, it deletes it silently.
    fn shell_bin(paths: &[&PathBuf], warn: bool) -> std::result::Result<(), NotBinned> {
        COM.with(|_| {});
        let failed = |e: Error| NotBinned::Failed(e.message());
        let op: IFileOperation =
            unsafe { CoCreateInstance(&FileOperation, None, CLSCTX_ALL) }.map_err(failed)?;
        let mut flags = FOF_NO_UI | FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE;
        if warn {
            flags |= FOF_WANTNUKEWARNING;
        }
        unsafe { op.SetOperationFlags(flags) }.map_err(failed)?;
        let mut any = false;
        for path in paths.iter().filter(|p| p.symlink_metadata().is_ok()) {
            let item: IShellItem =
                unsafe { SHCreateItemFromParsingName(PCWSTR(wide(path).as_ptr()), None) }
                    .map_err(failed)?;
            unsafe { op.DeleteItem(&item, None) }.map_err(failed)?;
            any = true;
        }
        if !any {
            return Ok(());
        }
        let sink = ComObject::new(Sink::default());
        let cookie = unsafe { op.Advise(&sink.to_interface::<IFileOperationProgressSink>()) }
            .map_err(failed)?;
        let performed = unsafe { op.PerformOperations() };
        let aborted = unsafe { op.GetAnyOperationsAborted() };
        let _ = unsafe { op.Unadvise(cookie) };
        if sink.refused.load(Ordering::Relaxed) {
            return Err(NotBinned::CantGo);
        }
        if let Some(reason) = sink.failure.lock().unwrap().take() {
            return Err(NotBinned::Failed(reason));
        }
        performed.map_err(failed)?;
        if aborted.map_err(failed)?.as_bool() {
            return Err(NotBinned::Failed(t!("bin-windows-skipped")));
        }
        Ok(())
    }

    /// Watches a delete: refuses an item Windows can't recycle, and keeps
    /// the reason the first failed item gave.
    #[implement(IFileOperationProgressSink)]
    #[derive(Default)]
    struct Sink {
        // Atomic and locked because `#[implement]` needs the object to be Send + Sync.
        refused: AtomicBool,
        failure: Mutex<Option<String>>,
    }

    #[allow(non_snake_case)] // the method names are COM's
    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> Result<()> {
            // Windows clears this flag for an item it's about to delete for good.
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.refused.store(true, Ordering::Relaxed);
                // An error here also cancels the items after this one.
                return Err(E_ABORT.into());
            }
            Ok(())
        }
        fn PostDeleteItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            result: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> Result<()> {
            if result.is_err() && result != E_ABORT {
                let message = Error::from(result).message();
                let reason = if message.is_empty() {
                    let code = format!("{:#010x}", result.0 as u32);
                    t!("bin-windows-error", code = code)
                } else {
                    message
                };
                self.failure.lock().unwrap().get_or_insert(reason);
            }
            Ok(())
        }
        fn StartOperations(&self) -> Result<()> {
            Ok(())
        }
        fn FinishOperations(&self, _: HRESULT) -> Result<()> {
            Ok(())
        }
        fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostRenameItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreMoveItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostMoveItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreCopyItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
        ) -> Result<()> {
            Ok(())
        }
        fn PostCopyItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> Result<()> {
            Ok(())
        }
        fn PostNewItem(
            &self,
            _: u32,
            _: Ref<'_, IShellItem>,
            _: &PCWSTR,
            _: &PCWSTR,
            _: u32,
            _: HRESULT,
            _: Ref<'_, IShellItem>,
        ) -> Result<()> {
            Ok(())
        }
        fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
            Ok(())
        }
        fn ResetTimer(&self) -> Result<()> {
            Ok(())
        }
        fn PauseTimer(&self) -> Result<()> {
            Ok(())
        }
        fn ResumeTimer(&self) -> Result<()> {
            Ok(())
        }
    }
}

/// The freedesktop trash, through the trash crate. An item whose drive has
/// no trash of its own the crate would copy into the home trash across
/// drives, which is slow, can fill the home drive and can't be undone by
/// moving it back; such an item is refused here instead.
#[cfg(not(any(windows, target_os = "macos")))]
mod os {
    use std::{
        ffi::OsStr,
        fs, io,
        os::unix::{ffi::OsStrExt, fs::MetadataExt},
        path::{Path, PathBuf},
    };

    use super::NotBinned;
    use crate::t;

    pub fn to_bin(paths: &[PathBuf]) -> Vec<(PathBuf, NotBinned)> {
        let mounts = mount_points();
        let home = home_trash();
        let home = home.as_deref().map(|home| topdir(home, &mounts));
        // The trash crate refuses the whole list when one path in it is gone.
        let (go, cant): (Vec<&PathBuf>, Vec<&PathBuf>) = paths
            .iter()
            .filter(|p| p.symlink_metadata().is_ok())
            .partition(|p| has_trash(p, &mounts, home));
        let reason = trash::delete_all(&go)
            .err()
            .map_or_else(|| t!("bin-still-there"), |e| e.to_string());
        let mut left: Vec<(PathBuf, NotBinned)> = cant
            .into_iter()
            .map(|p| (p.clone(), NotBinned::CantGo))
            .collect();
        left.extend(
            go.into_iter()
                .filter(|p| p.symlink_metadata().is_ok())
                .map(|p| (p.clone(), NotBinned::Failed(reason.clone()))),
        );
        left
    }

    /// Whether `path` has a trash on its own mount, the one the trash crate
    /// picks: the home trash on `home`, the home trash's mount; elsewhere the
    /// mount's `.Trash/$uid` or `.Trash-$uid`, which this creates as the crate
    /// would. Where it can't tell, it answers yes and leaves the error to the crate.
    fn has_trash(path: &Path, mounts: &[PathBuf], home: Option<&Path>) -> bool {
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return true;
        };
        // The crate resolves links in the item's folder before picking a trash.
        let Ok(parent) = parent.canonicalize() else {
            return true;
        };
        let top = topdir(&parent.join(name), mounts);
        if home == Some(top) {
            return true;
        }
        let uid = rustix::process::getuid().as_raw().to_string();
        let shared = top.join(".Trash");
        // The spec trusts a shared `.Trash` only as a real folder with the sticky bit set.
        let trash = if shared
            .symlink_metadata()
            .is_ok_and(|m| m.is_dir() && m.mode() & 0o1000 != 0)
            && shared.join(&uid).is_dir()
        {
            shared.join(&uid)
        } else {
            top.join(format!(".Trash-{uid}"))
        };
        ["files", "info"].iter().all(|sub| {
            fs::create_dir_all(trash.join(sub))
                .err()
                .is_none_or(|e| e.kind() != io::ErrorKind::PermissionDenied)
        })
    }

    /// The home trash with links resolved as far as it exists.
    fn home_trash() -> Option<PathBuf> {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty());
        let data = var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(Path::new(&var("HOME")?).join(".local/share")))?;
        let trash = data.join("Trash");
        trash
            .ancestors()
            .find_map(|a| Some(a.canonicalize().ok()?.join(trash.strip_prefix(a).ok()?)))
    }

    /// The mount point holding `path`: the longest one it starts with.
    fn topdir<'a>(path: &Path, mounts: &'a [PathBuf]) -> &'a Path {
        mounts
            .iter()
            .filter(|m| path.starts_with(m))
            .max_by_key(|m| m.as_os_str().len())
            .map_or(Path::new("/"), |m| m)
    }

    /// The mount points /proc/mounts lists; none where it can't be read.
    fn mount_points() -> Vec<PathBuf> {
        fs::read("/proc/mounts")
            .unwrap_or_default()
            .split(|&b| b == b'\n')
            .filter_map(|line| line.split(|&b| b == b' ').nth(1))
            .map(|dir| PathBuf::from(OsStr::from_bytes(&unescape(dir))))
            .collect()
    }

    /// A /proc/mounts field with its `\ooo` escapes decoded, which stand for
    /// a space, tab, newline or backslash in the path.
    fn unescape(field: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(field.len());
        let mut rest = field;
        loop {
            rest = match rest {
                [
                    b'\\',
                    a @ b'0'..=b'3',
                    b @ b'0'..=b'7',
                    c @ b'0'..=b'7',
                    tail @ ..,
                ] => {
                    out.push((a - b'0') << 6 | (b - b'0') << 3 | (c - b'0'));
                    tail
                }
                [first, tail @ ..] => {
                    out.push(*first);
                    tail
                }
                [] => return out,
            };
        }
    }

    #[cfg(test)]
    #[test]
    fn mount_point_escapes_are_decoded() {
        assert_eq!(unescape(br"/media/My\040Stick\134x"), br"/media/My Stick\x");
        assert_eq!(
            unescape(br"/a\04"),
            br"/a\04",
            "a cut-off escape stays as it is"
        );
    }
}

/// The Trash, through NSFileManager, which never shows UI. It notes where
/// each item went, as macOS has no API to list the Trash for an undo.
#[cfg(target_os = "macos")]
mod os {
    use std::{
        collections::HashMap,
        os::unix::fs::MetadataExt,
        path::{Path, PathBuf},
        sync::{LazyLock, Mutex},
    };

    use objc2::rc::autoreleasepool;
    use objc2_foundation::{NSCocoaErrorDomain, NSFeatureUnsupportedError, NSFileManager, NSURL};

    use super::NotBinned;
    use crate::t;

    /// A file's device and inode, which tell an item in the Trash from one
    /// that took its place there after it left.
    type Id = (u64, u64);

    /// Each item this process sent to the Trash: where it went there, and its id.
    static WENT: LazyLock<Mutex<HashMap<PathBuf, (PathBuf, Id)>>> = LazyLock::new(Default::default);

    fn id(path: &Path) -> Option<Id> {
        let meta = path.symlink_metadata().ok()?;
        Some((meta.dev(), meta.ino()))
    }

    pub fn to_bin(paths: &[PathBuf]) -> Vec<(PathBuf, NotBinned)> {
        autoreleasepool(|_| {
            let manager = NSFileManager::defaultManager();
            paths
                .iter()
                .filter(|p| p.symlink_metadata().is_ok())
                .filter_map(|path| {
                    let Some(url) = NSURL::from_file_path(path) else {
                        let reason = NotBinned::Failed(t!("bin-not-full-path"));
                        return Some((path.clone(), reason));
                    };
                    let mut went = None;
                    match manager.trashItemAtURL_resultingItemURL_error(&url, Some(&mut went)) {
                        Ok(()) => {
                            if let Some(at) = went.and_then(|url| url.to_file_path())
                                && let Some(id) = id(&at)
                            {
                                WENT.lock().unwrap().insert(path.clone(), (at, id));
                            }
                            None
                        }
                        // What a volume without a Trash answers.
                        Err(e)
                            if e.code() == NSFeatureUnsupportedError
                                && e.domain().isEqualToString(unsafe { NSCocoaErrorDomain }) =>
                        {
                            Some((path.clone(), NotBinned::CantGo))
                        }
                        Err(e) => Some((
                            path.clone(),
                            NotBinned::Failed(e.localizedDescription().to_string()),
                        )),
                    }
                })
                .collect()
        })
    }

    pub fn trashed() -> Vec<(PathBuf, PathBuf)> {
        let went = WENT.lock().unwrap();
        went.iter()
            .filter(|(_, (at, was))| id(at) == Some(*was))
            .map(|(from, (at, _))| (from.clone(), at.clone()))
            .collect()
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        fs,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::Path,
        sync::{
            Once,
            atomic::{AtomicBool, Ordering::Relaxed},
        },
        thread,
        time::Duration,
    };

    static DIALOG_SHOWN: AtomicBool = AtomicBool::new(false);

    /// Answers any dialog box this test process shows with No, so that a
    /// broken guard never leaves one waiting for a click, and notes that one
    /// was shown.
    fn dismiss_dialogs() {
        use windows::Win32::{
            Foundation::{HWND, LPARAM, TRUE, WPARAM},
            System::Threading::GetCurrentProcessId,
            UI::WindowsAndMessaging::{
                EnumWindows, GetClassNameW, GetWindowThreadProcessId, IDCANCEL, IDNO,
                IsWindowVisible, PostMessageW, WM_CLOSE, WM_COMMAND,
            },
        };
        unsafe extern "system" fn each(hwnd: HWND, _: LPARAM) -> windows::core::BOOL {
            let mut pid = 0;
            let mut class = [0u16; 8];
            unsafe {
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                let len = GetClassNameW(hwnd, &mut class) as usize;
                // #32770 is the class of every dialog box.
                if pid == GetCurrentProcessId()
                    && IsWindowVisible(hwnd).as_bool()
                    && class[..len] == *"#32770".encode_utf16().collect::<Vec<_>>()
                {
                    DIALOG_SHOWN.store(true, Relaxed);
                    for id in [IDNO, IDCANCEL] {
                        let _ =
                            PostMessageW(Some(hwnd), WM_COMMAND, WPARAM(id.0 as usize), LPARAM(0));
                    }
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            TRUE
        }
        static START: Once = Once::new();
        START.call_once(|| {
            thread::spawn(|| {
                loop {
                    let _ = unsafe { EnumWindows(Some(each), LPARAM(0)) };
                    thread::sleep(Duration::from_millis(30));
                }
            });
        });
    }

    /// A fresh folder for one test, its Recycle Bin items purged and the
    /// folder removed when it's dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            dismiss_dialogs();
            let dir =
                std::env::temp_dir().join(format!("spud-recycle-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, "x").unwrap();
            path
        }

        /// The names of the items from this folder now in the Recycle Bin.
        fn binned(&self) -> Vec<String> {
            let mut names: Vec<String> = trash::os_limited::list()
                .unwrap()
                .into_iter()
                .filter(|i| i.original_parent == self.0)
                .map(|i| i.name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let items = trash::os_limited::list()
                .unwrap_or_default()
                .into_iter()
                .filter(|i| i.original_parent.starts_with(&self.0));
            let _ = trash::os_limited::purge_all(items);
            let _ = fs::remove_dir_all(&self.0);
            if !thread::panicking() {
                assert!(!DIALOG_SHOWN.load(Relaxed), "Windows showed a dialog");
            }
        }
    }

    /// An empty sparse file of 15 TiB at `path`: bigger than any Recycle Bin
    /// on a drive up to that size, yet taking no space.
    fn huge_file(path: &Path) {
        use windows_sys::Win32::{System::IO::DeviceIoControl, System::Ioctl::FSCTL_SET_SPARSE};
        let file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(path)
            .unwrap();
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                FSCTL_SET_SPARSE,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                &mut 0,
                std::ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        file.set_len(15 << 40).unwrap();
    }

    /// `path`, a local path, as reached through the drive's admin share, a
    /// network path that has no Recycle Bin.
    fn without_bin(path: &Path) -> PathBuf {
        let path = path.to_str().unwrap();
        PathBuf::from(format!(r"\\localhost\{}${}", &path[..1], &path[2..]))
    }

    #[test]
    fn an_item_on_a_drive_without_a_bin_is_left_alone() {
        let scratch = Scratch::new("no-bin");
        let file = without_bin(&scratch.file("a.txt"));
        assert_eq!(
            to_bin(std::slice::from_ref(&file)),
            [(file.clone(), NotBinned::CantGo)]
        );
        assert!(file.exists());
    }

    #[test]
    fn a_file_bigger_than_the_bin_is_left_while_the_rest_goes() {
        let scratch = Scratch::new("too-big");
        let big = scratch.0.join("big.bin");
        huge_file(&big);
        let small = scratch.file("small.txt");
        assert_eq!(
            to_bin(&[big.clone(), small]),
            [(big.clone(), NotBinned::CantGo)]
        );
        assert!(big.exists());
        assert_eq!(scratch.binned(), ["small.txt"]);
    }

    #[test]
    fn a_folder_holding_a_file_bigger_than_the_bin_is_left_while_the_rest_goes() {
        let scratch = Scratch::new("big-inside");
        let folder = scratch.0.join("folder");
        fs::create_dir(&folder).unwrap();
        huge_file(&folder.join("big.bin"));
        let other = scratch.0.join("other");
        fs::create_dir(&other).unwrap();
        let small = scratch.file("small.txt");
        assert_eq!(
            to_bin(&[folder.clone(), other, small]),
            [(folder.clone(), NotBinned::CantGo)]
        );
        assert!(folder.join("big.bin").exists());
        assert_eq!(scratch.binned(), ["other", "small.txt"]);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;
    use std::{fs, path::Path};

    /// A folder the user owns on a mount whose root only root can write, so
    /// it has no trash of its own; the tests that need it fail without it.
    fn no_trash_scratch() -> PathBuf {
        let mounts = fs::read_to_string("/proc/mounts").unwrap_or_default();
        let scratch = PathBuf::from("/srv/spud-notrash/scratch");
        assert!(
            mounts.contains(" /srv/spud-notrash ") && scratch.is_dir(),
            "missing test fixture /srv/spud-notrash, a mount without a trash; make it once with:\n\
             sudo mkdir -p /srv/spud-notrash/scratch && sudo chown $USER: /srv/spud-notrash/scratch \
             && echo '/srv/spud-notrash /srv/spud-notrash none bind 0 0' | sudo tee -a /etc/fstab \
             && sudo systemctl daemon-reload && sudo mount /srv/spud-notrash"
        );
        scratch
    }

    /// A fresh folder in `parent` for one test, removed with its trash items when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(parent: &Path, name: &str) -> Self {
            let dir = parent.join(format!("spud-recycle-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }

        fn file(&self, name: &str) -> PathBuf {
            let path = self.0.join(name);
            fs::write(&path, "x").unwrap();
            path
        }

        /// The names of the items from this folder in any trash.
        fn binned(&self) -> Vec<String> {
            let mut names: Vec<String> = trash::os_limited::list()
                .unwrap()
                .into_iter()
                .filter(|i| i.original_parent == self.0)
                .map(|i| i.name.to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let items = trash::os_limited::list()
                .unwrap_or_default()
                .into_iter()
                .filter(|i| i.original_parent.starts_with(&self.0));
            let _ = trash::os_limited::purge_all(items);
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_item_on_a_mount_without_a_trash_is_left_while_the_rest_goes() {
        // Next to the home trash, so on its mount.
        let home = Scratch::new(&std::env::home_dir().unwrap().join(".local/share"), "home");
        let temp = Scratch::new(&std::env::temp_dir(), "temp");
        let away = Scratch::new(&no_trash_scratch(), "away");
        let stuck = away.file("a.txt");
        assert_eq!(
            to_bin(&[home.file("b.txt"), stuck.clone(), temp.file("c.txt")]),
            [(stuck.clone(), NotBinned::CantGo)]
        );
        assert!(stuck.exists());
        assert!(away.binned().is_empty(), "not copied into the home trash");
        assert_eq!(home.binned(), ["b.txt"]);
        assert_eq!(temp.binned(), ["c.txt"]);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod mac_tests {
    use super::*;
    use std::fs;

    /// A fresh folder for one test, removed with what it sent to the Trash when dropped.
    struct Scratch(PathBuf);

    impl Drop for Scratch {
        fn drop(&mut self) {
            for (_, at) in trashed()
                .into_iter()
                .filter(|(from, _)| from.starts_with(&self.0))
            {
                let _ = fs::remove_file(at);
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn an_item_that_left_the_trash_is_not_taken_for_the_one_now_in_its_place() {
        let scratch =
            Scratch(std::env::temp_dir().join(format!("spud-recycle-{}", std::process::id())));
        // A name of its own, so the second item lands where the first one was in the Trash.
        let name = format!("spud-{}-same.txt", std::process::id());
        let (first, second) = (
            scratch.0.join("one").join(&name),
            scratch.0.join("two").join(&name),
        );
        for path in [&first, &second] {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        assert_eq!(to_bin(std::slice::from_ref(&first)), []);
        let (_, at) = trashed()
            .into_iter()
            .find(|(from, _)| *from == first)
            .unwrap();
        // Put back by someone else, as Finder's Put Back does.
        fs::rename(&at, &first).unwrap();
        assert_eq!(to_bin(std::slice::from_ref(&second)), []);
        let mine: Vec<(PathBuf, PathBuf)> = trashed()
            .into_iter()
            .filter(|(from, _)| from.starts_with(&scratch.0))
            .collect();
        assert_eq!(mine, [(second, at)]);
    }
}
