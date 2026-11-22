use std::error::Error;

use objc2::{AnyThread as _, MainThreadMarker};
use objc2_app_kit::{NSApplication, NSImage};
use objc2_foundation::NSData;

pub fn set_dock_icon(png: &[u8]) -> Result<(), Box<dyn Error>> {
    let data = NSData::with_bytes(png);
    let image = NSImage::initWithData(NSImage::alloc(), &data)
        .ok_or("macOS can't read the Dock icon's picture")?;
    let main = MainThreadMarker::new().ok_or("the Dock icon can only be set on the main thread")?;
    // SAFETY: the setter's one requirement is a non-null image.
    unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&image)) };
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_picture_macos_cannot_read_is_refused() {
        assert!(crate::set_dock_icon(b"not a picture").is_err());
    }
}
