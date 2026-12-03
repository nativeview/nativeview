use std::env;

use nve_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core,
};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveSecureStoreAppleCore/nve_secure_store_apple_core.m",
        header: "apple/Sources/NveSecureStoreAppleCore/include/nve_secure_store_apple_core.h",
        include_dir: "apple/Sources/NveSecureStoreAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NVE_SECURE_STORE_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_secure_store_apple_core",
        frameworks: &["Foundation", "CoreFoundation", "Security"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nve_secure_store_win_core.c",
        header: "windows/nve_secure_store_win_core.h",
        include_dir: "windows",
        extra_includes: &[],
        defines: &[("NVE_SECURE_STORE_WIN_RUST_BUILD", "1")],
        lib_name: "nve_secure_store_win_core",
        link_libs: &["advapi32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nve_linux_gio",
        source: "linux/nve_secure_store_linux_core.c",
        header: "linux/nve_secure_store_linux_core.h",
        include_dir: "linux",
        extra_includes: &[],
        defines: &[
            ("NVE_SECURE_STORE_LINUX_HAS_GIO", "1"),
            ("NVE_SECURE_STORE_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nve_secure_store_linux_core",
    });
}
