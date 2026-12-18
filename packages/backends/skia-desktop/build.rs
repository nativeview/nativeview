fn main() -> Result<(), nativeview_module_build::MissingHeader> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }

    // The macOS Hyper-Fast Launch core ships in `nativeview-module-build`'s mirror of
    // `packages/core/host-cxx` (written by `cargo xtask codegen abi`).
    let include = nativeview_module_build::core_include_dir();
    let src = nativeview_module_build::core_source("apple/fast_launch.m");
    let snap_hdr = nativeview_module_build::core_source("apple/fast_launch_snapshot.h");
    let pub_hdr = include.join("nv/host/platform/macos_fast_launch.h");
    nativeview_module_build::require_headers([&src, &snap_hdr, &pub_hdr])?;

    cc::Build::new()
        .file(&src)
        .include(include)
        .flag("-fobjc-arc")
        .flag("-std=gnu11")
        .compile("nv_macos_fast_launch");

    for framework in ["Cocoa", "CoreGraphics", "QuartzCore", "Metal"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    Ok(())
}
