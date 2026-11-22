//! Builds the app icon into the Windows exe, as icon resource 1: the one
//! Explorer shows for the exe and GPUI loads for spud's windows.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icons/app-icon.rc");
    println!("cargo:rerun-if-changed=icons/app-icon.ico");
    // The target's OS, not `cfg(windows)`: a build script is compiled for the
    // machine that builds, which differs from the target when cross-building.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "icons/app-icon.rc",
            embed_resource::ParamsIncludeDirs(["icons"]),
        )
        // Fails the build when no resource compiler is found, rather than
        // leaving the exe without its icon.
        .manifest_required()
        .unwrap();
    }
}
