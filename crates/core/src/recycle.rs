//! Sending items to the Recycle Bin (the trash on other systems) without ever
//! deleting them for good. Windows deletes an item for good when it can't
//! recycle it, asking first only in a dialog of its own; here such an item is
//! left where it is and handed back, so the caller can ask in its own way.

use std::path::PathBuf;

/// Why an item didn't go to the Recycle Bin. It's left where it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotBinned {
    /// It can't go there: its drive has no Recycle Bin, the bin is turned
    /// off, or the item is bigger than the bin.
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

#[cfg(windows)]
mod os {
    use std::{
        cell::{Cell, RefCell},
        os::windows::ffi::OsStrExt,
        path::{Path, PathBuf},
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
        if sink.refused.get() {
            return Err(NotBinned::CantGo);
        }
        if let Some(reason) = sink.failure.take() {
            return Err(NotBinned::Failed(reason));
        }
        performed.map_err(failed)?;
        if aborted.map_err(failed)?.as_bool() {
            return Err(NotBinned::Failed("Windows skipped it".into()));
        }
        Ok(())
    }

    /// Watches a delete: refuses an item Windows can't recycle, and keeps
    /// the reason the first failed item gave.
    #[implement(IFileOperationProgressSink)]
    #[derive(Default)]
    struct Sink {
        refused: Cell<bool>,
        failure: RefCell<Option<String>>,
    }

    #[allow(non_snake_case)] // the method names are COM's
    impl IFileOperationProgressSink_Impl for Sink_Impl {
        fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> Result<()> {
            // Windows clears this flag for an item it's about to delete for good.
            if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
                self.refused.set(true);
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
                    format!("Windows error {:#010x}", result.0 as u32)
                } else {
                    message
                };
                self.failure.borrow_mut().get_or_insert(reason);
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

// shortcut: an item the trash refuses comes back as Failed rather than CantGo, so Del shows the
// error instead of offering to delete it for good; tell trash-rs's errors apart when porting.
#[cfg(not(windows))]
mod os {
    use std::path::PathBuf;

    use super::NotBinned;

    pub fn to_bin(paths: &[PathBuf]) -> Vec<(PathBuf, NotBinned)> {
        // The trash crate refuses the whole list when one path in it is gone.
        let present: Vec<&PathBuf> = paths
            .iter()
            .filter(|p| p.symlink_metadata().is_ok())
            .collect();
        let reason = trash::delete_all(&present)
            .err()
            .map_or_else(|| "it's still there".into(), |e| e.to_string());
        present
            .into_iter()
            .filter(|p| p.symlink_metadata().is_ok())
            .map(|p| (p.clone(), NotBinned::Failed(reason.clone())))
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
