//! Compiles the tiny `GrContextOptions::PersistentCache` C++ ABI bridge on Unix when a Ganesh
//! GPU backend (`skia-metal` / `skia-vulkan`) is enabled.

use std::env;

fn main() {
    println!("cargo:rerun-if-changed=src/gpu/pso/cache_bridge.cpp");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_SKIA_METAL");
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_SKIA_VULKAN");
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");

    let is_unix = env::var_os("CARGO_CFG_UNIX").is_some();
    let has_ganesh = env::var_os("CARGO_FEATURE_SKIA_METAL").is_some()
        || env::var_os("CARGO_FEATURE_SKIA_VULKAN").is_some();
    if !is_unix || !has_ganesh {
        return;
    }

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .file("src/gpu/pso/cache_bridge.cpp")
        .flag_if_supported("-std=c++17")
        .flag_if_supported("-fno-exceptions")
        .flag_if_supported("-fno-rtti")
        .warnings(true);

    // Match rustc's default macOS deployment target when `MACOSX_DEPLOYMENT_TARGET` is unset so
    // `ld64.lld` does not warn that `cache_bridge.o` targets the newer host SDK version.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && env::var_os("MACOSX_DEPLOYMENT_TARGET").is_none_or(|v| v.is_empty())
    {
        let min_ver = if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("aarch64") {
            "11.0"
        } else {
            "10.15"
        };
        build.flag(format!("-mmacosx-version-min={min_ver}"));
    }

    build.compile("nv_skia_pso_cache_bridge");
}
