//! Sets portable dynamic-library install names / SONAMEs on `libnv_runtime` so per-module
//! `cdylib`s and host shells (`libnv_android_shell`, SwiftPM XCFrameworks, Dart/C++ hosts) link
//! dynamically against one shared `libnv_runtime` copy per app.

use std::env;

fn main() {
    println!("cargo:rerun-if-env-changed=NV_RUNTIME_INSTALL_NAME");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "macos" | "ios" | "tvos" | "watchos" | "visionos" => {
            let install_name = env::var("NV_RUNTIME_INSTALL_NAME")
                .ok()
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| "@rpath/libnv_runtime.dylib".to_owned());
            println!("cargo:rustc-cdylib-link-arg=-Wl,-install_name,{install_name}");
        }
        "android" | "linux" | "freebsd" => {
            println!("cargo:rustc-cdylib-link-arg=-Wl,-soname,libnv_runtime.so");
        }
        _ => {}
    }
}
