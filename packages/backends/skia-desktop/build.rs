fn main() -> Result<(), nativeview_module_build::MissingHeader> {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return Ok(());
    }

    let host_cxx_dir = std::path::Path::new("../../core/host-cxx");
    let src = host_cxx_dir.join("apple/fast_launch.m");
    let snap_hdr = host_cxx_dir.join("apple/fast_launch_snapshot.h");
    let pub_hdr = host_cxx_dir.join("include/nv/host/platform/macos_fast_launch.h");
    let xxh_hdr = host_cxx_dir.join("include/nv/host/xxh64.h");

    // `xxh64.h` includes the gitignored `nv/generated/nv_wire_c11.generated.h`.
    let wire_hdr = host_cxx_dir.join("include/nv/generated/nv_wire_c11.generated.h");
    nativeview_module_build::require_headers([&src, &snap_hdr, &pub_hdr, &xxh_hdr, &wire_hdr])?;

    cc::Build::new()
        .file(&src)
        .include(host_cxx_dir.join("include"))
        .flag("-fobjc-arc")
        .flag("-std=gnu11")
        .compile("nv_macos_fast_launch");

    for framework in ["Cocoa", "CoreGraphics", "QuartzCore", "Metal"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    Ok(())
}
