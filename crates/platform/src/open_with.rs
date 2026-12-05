//! The apps the system says can open a file, and opening files in one of
//! them: what "Open with" offers in Finder, Explorer and Linux file managers.
//! Each system keeps its own record of which apps open which types: Launch
//! Services on macOS, the registry's file associations on Windows, and on
//! Linux the desktop entries and `mimeapps.list` files of the freedesktop.org
//! specifications.

use std::path::PathBuf;

/// An app the system says can open a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// The name people know it by.
    pub name: String,
    /// What [`open`] starts it by: the app bundle's path on macOS, the
    /// desktop entry's path on Linux, the handler's name on Windows.
    pub id: String,
    /// Whether it's the app the file opens in by default.
    pub default: bool,
}

/// The apps that can open every one of `paths`: the default app for the
/// first path first, then the rest by name. Empty when `paths` is, or when
/// no app is known to open them all.
///
/// Reads the system's records of apps, which can take a moment, so call it
/// off the UI thread.
pub fn apps(paths: &[PathBuf]) -> Vec<App> {
    let Some((first, rest)) = paths.split_first() else {
        return Vec::new();
    };
    let mut apps = os::apps(first);
    for path in rest {
        let theirs = os::apps(path);
        apps.retain(|app| theirs.iter().any(|their| their.id == app.id));
    }
    in_order(apps)
}

/// Opens `paths` in the app [`App::id`] names; on macOS that can also be any
/// app bundle's path, and on Linux any program's. Returns once the app is
/// started, not once it's done; errors with the system's reason when it
/// couldn't be started.
pub fn open(paths: &[PathBuf], id: &str) -> Result<(), String> {
    os::open(paths, id)
}

/// Shows Windows' own "Open with" dialog for `path`, where any app on the
/// computer can be picked, and opens `path` in the one picked. `window` is
/// the window the dialog belongs to. Errors when the dialog couldn't be
/// shown, not when it's cancelled.
#[cfg(windows)]
pub fn choose_and_open(path: &std::path::Path, window: isize) -> Result<(), String> {
    os::choose_and_open(path, window)
}

/// `apps` with the default first and the rest by name, each name once: some
/// systems list an app once for each place it's installed.
fn in_order(mut apps: Vec<App>) -> Vec<App> {
    apps.sort_by_cached_key(|app| (!app.default, app.name.to_lowercase()));
    apps.dedup_by(|later, kept| later.name == kept.name);
    apps
}

#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use objc2_core_foundation::{CFArray, CFRetained, CFURL};
    use std::path::Path;
    // NSWorkspace's replacements for these need macOS 12, and spud runs on 11.
    #[allow(deprecated)]
    use objc2_core_services::{
        LSCopyApplicationURLsForURL, LSCopyDefaultApplicationURLForURL, LSRolesMask,
    };

    pub fn apps(path: &Path) -> Vec<App> {
        let url = if path.is_dir() {
            CFURL::from_directory_path(path)
        } else {
            CFURL::from_file_path(path)
        };
        let Some(url) = url else {
            return Vec::new();
        };
        #[allow(deprecated)]
        // SAFETY: `url` is a valid file URL, and a null error pointer asks for no error.
        let (all, default) = unsafe {
            (
                LSCopyApplicationURLsForURL(&url, LSRolesMask::All),
                LSCopyDefaultApplicationURLForURL(&url, LSRolesMask::All, std::ptr::null_mut()),
            )
        };
        let Some(all) = all else {
            return Vec::new();
        };
        // SAFETY: Launch Services lists the apps as an array of URLs.
        let all = unsafe { CFRetained::cast_unchecked::<CFArray<CFURL>>(all) };
        let default = default.and_then(|url| url.to_file_path());
        all.iter()
            .filter_map(|url| url.to_file_path())
            .map(|app| App {
                name: app.file_stem().unwrap_or_default().to_string_lossy().into(),
                id: app.to_string_lossy().into(),
                default: default.as_ref() == Some(&app),
            })
            .collect()
    }

    pub fn open(paths: &[PathBuf], id: &str) -> Result<(), String> {
        let out = std::process::Command::new("/usr/bin/open")
            .arg("-a")
            .arg(id)
            .arg("--")
            .args(paths)
            .output()
            .map_err(|e| spud_core::i18n::error_text(&e))?;
        if out.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).trim().to_owned())
        }
    }
}

#[cfg(any(target_os = "linux", test))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod freedesktop;

#[cfg(target_os = "linux")]
mod os {
    pub use super::freedesktop::{apps, open};
}

#[cfg(windows)]
mod os {
    use super::*;
    use std::{os::windows::ffi::OsStrExt as _, path::Path};
    use windows::{
        Win32::{
            Foundation::HWND,
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, IDataObject},
            UI::Shell::{
                ASSOC_FILTER_RECOMMENDED, ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW,
                BHID_DataObject, Common::ITEMIDLIST, IAssocHandler, IShellItemArray, OAIF_EXEC,
                OAIF_HIDE_REGISTRATION, OPENASINFO, SHAssocEnumHandlers,
                SHCreateShellItemArrayFromIDLists, SHOpenWithDialog, SHParseDisplayName,
            },
        },
        core::{PCWSTR, PWSTR},
    };

    thread_local! {
        // Apartment-threaded, as the shell's handlers expect.
        static COM: () = {
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        };
    }

    fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
        text.as_ref().encode_wide().chain([0]).collect()
    }

    /// Takes a string the shell allocated, freeing it.
    fn take(text: PWSTR) -> String {
        // SAFETY: the shell hands over a NUL-terminated string the caller frees.
        let owned = unsafe { text.to_string() }.unwrap_or_default();
        unsafe { CoTaskMemFree(Some(text.0 as _)) };
        owned
    }

    /// The handlers Windows recommends for `path`'s extension; none for a
    /// folder or a file without one.
    fn handlers(path: &Path) -> Vec<IAssocHandler> {
        COM.with(|_| ());
        let Some(ext) = path.extension().filter(|_| !path.is_dir()) else {
            return Vec::new();
        };
        let ext = wide(format!(".{}", ext.to_string_lossy()));
        // SAFETY: `ext` is NUL-terminated and outlives the call.
        let Ok(found) =
            (unsafe { SHAssocEnumHandlers(PCWSTR(ext.as_ptr()), ASSOC_FILTER_RECOMMENDED) })
        else {
            return Vec::new();
        };
        let mut handlers = Vec::new();
        loop {
            let mut one = [None];
            let mut got = 0;
            // SAFETY: `one` has room for the one handler asked for.
            if unsafe { found.Next(&mut one, Some(&mut got)) }.is_err() || got == 0 {
                break;
            }
            handlers.extend(one[0].take());
        }
        handlers
    }

    /// The name of the app `path`'s extension opens in by default.
    fn default_name(path: &Path) -> Option<String> {
        let ext = wide(format!(".{}", path.extension()?.to_string_lossy()));
        let mut size = 0u32;
        // SAFETY: the first call only measures, the second fills `name`, which has that room.
        unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_FRIENDLYAPPNAME,
                PCWSTR(ext.as_ptr()),
                None,
                None,
                &mut size,
            )
        }
        .ok()
        .ok()?;
        let mut name = vec![0u16; size as usize];
        unsafe {
            AssocQueryStringW(
                ASSOCF_NONE,
                ASSOCSTR_FRIENDLYAPPNAME,
                PCWSTR(ext.as_ptr()),
                None,
                Some(PWSTR(name.as_mut_ptr())),
                &mut size,
            )
        }
        .ok()
        .ok()?;
        Some(String::from_utf16_lossy(
            &name[..size.saturating_sub(1) as usize],
        ))
    }

    pub fn apps(path: &Path) -> Vec<App> {
        let default = default_name(path);
        handlers(path)
            .into_iter()
            .filter_map(|handler| {
                // SAFETY: each call returns a string the caller frees, which `take` does.
                let id = take(unsafe { handler.GetName() }.ok()?);
                let name = take(unsafe { handler.GetUIName() }.ok()?);
                Some(App {
                    default: default.as_deref() == Some(name.as_str()),
                    name,
                    id,
                })
            })
            .collect()
    }

    /// `paths` as one shell data object, as Explorer hands files to a handler.
    fn data_object(paths: &[PathBuf]) -> windows::core::Result<IDataObject> {
        let mut items = Vec::new();
        for path in paths {
            let mut item: *mut ITEMIDLIST = std::ptr::null_mut();
            let wide = wide(path);
            // SAFETY: `wide` is NUL-terminated; `item` receives a list the shell allocated.
            unsafe { SHParseDisplayName(PCWSTR(wide.as_ptr()), None, &mut item, 0, None) }?;
            items.push(item as *const ITEMIDLIST);
        }
        // SAFETY: each item is a valid ID list, freed once the array is made.
        let array: windows::core::Result<IShellItemArray> =
            unsafe { SHCreateShellItemArrayFromIDLists(&items) };
        for item in items {
            unsafe { CoTaskMemFree(Some(item as _)) };
        }
        // SAFETY: binding asks the array for its data object.
        unsafe { array?.BindToHandler(None, &BHID_DataObject) }
    }

    pub fn open(paths: &[PathBuf], id: &str) -> Result<(), String> {
        let Some(first) = paths.first() else {
            return Ok(());
        };
        let handler = handlers(first)
            .into_iter()
            .find(|handler| {
                unsafe { handler.GetName() }
                    .ok()
                    .is_some_and(|name| take(name) == id)
            })
            .ok_or_else(|| spud_core::t!("open-with-gone"))?;
        let data = data_object(paths).map_err(|e| e.message())?;
        // SAFETY: `data` holds the files; the handler starts the app with them.
        unsafe { handler.Invoke(&data) }.map_err(|e| e.message())
    }

    pub fn choose_and_open(path: &Path, window: isize) -> Result<(), String> {
        COM.with(|_| ());
        let file = wide(path);
        let info = OPENASINFO {
            pcszFile: PCWSTR(file.as_ptr()),
            pcszClass: PCWSTR::null(),
            oaifInFlags: OAIF_EXEC | OAIF_HIDE_REGISTRATION,
        };
        // SAFETY: `info` points at `file`, which outlives the call; `window` is the caller's.
        match unsafe { SHOpenWithDialog(Some(HWND(window as _)), &info) } {
            Ok(()) => Ok(()),
            // Cancelled.
            Err(e) if e.code() == windows::Win32::Foundation::ERROR_CANCELLED.to_hresult() => {
                Ok(())
            }
            Err(e) => Err(e.message()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str, default: bool) -> App {
        App {
            name: name.into(),
            id: format!("/{name}"),
            default,
        }
    }

    #[test]
    fn the_default_goes_first_and_the_rest_by_name_whatever_the_case() {
        let apps = in_order(vec![
            app("Zed", false),
            app("atom", false),
            app("TextEdit", true),
            app("Emacs", false),
        ]);
        let names: Vec<&str> = apps.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["TextEdit", "atom", "Emacs", "Zed"]);
    }

    #[test]
    fn an_app_installed_twice_is_listed_once_as_the_default_if_either_is() {
        let mut copy = app("Xcode", false);
        copy.id = "/Volumes/Old/Xcode".into();
        let apps = in_order(vec![copy, app("Xcode", true)]);
        assert_eq!(apps, [app("Xcode", true)]);
    }
}
