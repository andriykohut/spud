//! The app's icon. Its pictures are compiled into the binary from `icons/`,
//! and each OS is given the icon its own way: Windows reads it from the exe's
//! resources, which `build.rs` writes; X11 from each window; macOS from the
//! running app, as a binary outside an app bundle has no icon of its own.

use std::sync::Arc;

use image::{ImageFormat, RgbaImage};

/// The icon X11 shows for spud's windows, at 128px; the window manager scales
/// it. GPUI ignores a window's icon on other systems.
///
/// Panics if the bundled picture can't be decoded, as it ships inside the binary.
pub(crate) fn window_icon() -> Arc<RgbaImage> {
    let png = include_bytes!("../icons/app-icon-x11.png");
    let icon = image::load_from_memory_with_format(png, ImageFormat::Png)
        .expect("bundled window icon")
        .into_rgba8();
    Arc::new(icon)
}

/// Shows the icon in the Dock while spud runs.
///
/// Panics when called off the main thread, or if macOS can't read the bundled
/// picture.
#[cfg(target_os = "macos")]
pub(crate) fn show_in_dock() {
    spud_platform::set_dock_icon(include_bytes!("../icons/app-icon-macos.png"))
        .expect("bundled Dock icon");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_x11_window_icon_is_the_128px_picture() {
        assert_eq!(window_icon().dimensions(), (128, 128));
    }

    #[test]
    fn the_exe_icon_holds_pictures_up_to_256px() {
        let ico = image::load_from_memory_with_format(
            include_bytes!("../icons/app-icon.ico"),
            image::ImageFormat::Ico,
        )
        .unwrap();
        assert_eq!((ico.width(), ico.height()), (256, 256));
    }

    #[test]
    fn the_exe_icon_holds_every_size_from_16_to_256px() {
        let ico = include_bytes!("../icons/app-icon.ico");
        // An ICO file opens with a 6-byte header whose last two bytes count
        // its pictures, then a 16-byte entry per picture that starts with its
        // width, 0 standing for 256.
        let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        let widths: Vec<u32> = (0..count)
            .map(|i| match ico[6 + 16 * i] {
                0 => 256,
                width => u32::from(width),
            })
            .collect();
        assert_eq!(widths, [16, 20, 24, 32, 40, 48, 64, 96, 256]);
    }

    #[test]
    fn the_dock_icon_is_512px() {
        let png = image::load_from_memory_with_format(
            include_bytes!("../icons/app-icon-macos.png"),
            image::ImageFormat::Png,
        )
        .unwrap();
        assert_eq!((png.width(), png.height()), (512, 512));
    }
}
