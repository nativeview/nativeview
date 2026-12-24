//! Shared `build.rs` helper for `impl = "rust"` capability modules that ship their own dynamic
//! library (`libnativeview_<cap>.{dylib,so,dll}`) linked dynamically against the shared
//! `libnv_runtime` without duplicating runtime, codec, or transport code.

use std::env;
use std::path::PathBuf;

/// Configures dynamic linking against the shared `libnv_runtime` and portable install_name /
/// SONAME metadata when building an `impl = "rust"` module as a loadable `cdylib`.
///
/// Always registers `cargo:rustc-check-cfg=cfg(nv_runtime_module)` so `#[cfg(nv_runtime_module)]`
/// compiles cleanly under normal `rlib` / `--all-features` / test builds without linking
/// `libnv_runtime`.
///
/// Activated when `NV_BUILD_RUST_MODULE` is set (and `CARGO_FEATURE_CDYLIB` is enabled, if
/// present):
/// - Emits `cargo:rustc-cfg=nv_runtime_module` (on both native and `wasm32` targets).
/// - On non-`wasm32` targets, links dynamically against `libnv_runtime` from `NV_RUNTIME_LIB_DIR`
///   (defaulting to Cargo's profile output directory `OUT_DIR/../../..`) and sets portable
///   `@rpath/lib<lib_stem>.dylib` / `SONAME lib<lib_stem>.so` metadata (`NV_MODULE_INSTALL_NAME`
///   overrides Apple install names for `.xcframework` packaging).
pub fn configure_rust_module_cdylib(lib_stem: &str) {
    println!("cargo:rustc-check-cfg=cfg(nv_runtime_module)");
    println!("cargo:rerun-if-env-changed=NV_BUILD_RUST_MODULE");
    println!("cargo:rerun-if-env-changed=NV_RUNTIME_LIB_DIR");
    println!("cargo:rerun-if-env-changed=NV_MODULE_INSTALL_NAME");

    let build_module = matches!(
        env::var("NV_BUILD_RUST_MODULE").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes")
    );
    if !build_module {
        return;
    }

    println!("cargo:rustc-cfg=nv_runtime_module");

    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if target_arch == "wasm32" {
        return;
    }

    let runtime_dir = env::var_os("NV_RUNTIME_LIB_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            // Walk up from `OUT_DIR` past the `build` directory to `<target_dir>[/<triple>]/<profile>/`
            // (handles both classic `build/<pkg>-<hash>/out` and Cargo's `build/<pkg>/<hash>/out`).
            let out_dir = PathBuf::from(env::var_os("OUT_DIR")?);
            out_dir
                .ancestors()
                .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
                .and_then(|p| p.parent())
                .map(PathBuf::from)
        });

    if let Some(dir) = runtime_dir {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    // On Windows `nv_runtime.lib` in that directory is the static library; the import library of the
    // DLL is `nv_runtime.dll.lib` (MSVC) or `libnv_runtime.dll.a` (GNU).
    let runtime_lib = if target_os == "windows" { "nv_runtime.dll" } else { "nv_runtime" };
    println!("cargo:rustc-link-lib=dylib={runtime_lib}");

    match target_os.as_str() {
        "macos" | "ios" | "tvos" | "watchos" | "visionos" => {
            let install_name = env::var("NV_MODULE_INSTALL_NAME")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| format!("@rpath/lib{lib_stem}.dylib"));
            println!("cargo:rustc-link-arg=-Wl,-install_name,{install_name}");
            if target_os == "macos" {
                println!("cargo:rustc-link-arg=-Wl,-rpath,@loader_path");
            }
        }
        "android" => {
            println!("cargo:rustc-link-arg=-Wl,-soname,lib{lib_stem}.so");
        }
        "linux" | "freebsd" => {
            println!("cargo:rustc-link-arg=-Wl,-soname,lib{lib_stem}.so");
            println!("cargo:rustc-link-arg=-Wl,-rpath,$ORIGIN");
        }
        _ => {}
    }
}
