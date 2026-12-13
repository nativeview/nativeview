fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }

    let host_cxx_dir = std::path::Path::new("../../core/host-cxx");
    let src = host_cxx_dir.join("apple/fast_launch.m");
    let snap_hdr = host_cxx_dir.join("apple/fast_launch_snapshot.h");
    let pub_hdr = host_cxx_dir.join("include/nv/host/platform/macos_fast_launch.h");
    let xxh_hdr = host_cxx_dir.join("include/nv/host/xxh64.h");

    for path in [&src, &snap_hdr, &pub_hdr, &xxh_hdr] {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    cc::Build::new()
        .file(&src)
        .include(host_cxx_dir.join("include"))
        .flag("-fobjc-arc")
        .flag("-std=gnu11")
        .compile("nv_macos_fast_launch");

    for framework in ["Cocoa", "CoreGraphics", "QuartzCore", "Metal"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
}
