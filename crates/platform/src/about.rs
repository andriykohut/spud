use objc2::MainThreadMarker;
use objc2_app_kit::NSApplication;

pub fn show_about_panel() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).orderFrontStandardAboutPanel(None);
    }
}
