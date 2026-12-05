//! What macOS needs to show the app's own parts in spud's language: the language it picks the
//! app's localized resources in, and which menu its window list goes in.

use objc2::{MainThreadMarker, runtime::AnyObject};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSString, NSUserDefaults};

pub fn set_app_language(code: Option<&str>) {
    let defaults = NSUserDefaults::standardUserDefaults();
    let key = NSString::from_str("AppleLanguages");
    match code {
        Some(code) => {
            let languages = NSArray::from_retained_slice(&[NSString::from_str(code)]);
            let languages: &AnyObject = &languages;
            // SAFETY: AppleLanguages holds an array of language codes, most wanted first.
            unsafe { defaults.setObject_forKey(Some(languages), &key) };
        }
        None => defaults.removeObjectForKey(&key),
    }
}

pub fn set_windows_menu(title: &str) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main);
    let menu = app
        .mainMenu()
        .and_then(|menu| menu.itemWithTitle(&NSString::from_str(title)))
        .and_then(|item| item.submenu());
    if let Some(menu) = menu {
        app.setWindowsMenu(Some(&menu));
    }
}
