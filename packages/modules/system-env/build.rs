use std::env;

use nve_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, rerun_if_changed,
};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    rerun_if_changed(&["cxx/include/nve/system_env/theme_helpers_c.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveSystemEnvAppleCore/nve_system_env_apple_core.m",
        header: "apple/Sources/NveSystemEnvAppleCore/include/nve_system_env_apple_core.h",
        include_dir: "apple/Sources/NveSystemEnvAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NVE_SYSTEM_ENV_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_system_env_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nve_system_env_win_core.c",
        header: "windows/nve_system_env_win_core.h",
        include_dir: "windows",
        extra_includes: &[],
        defines: &[("NVE_SYSTEM_ENV_WIN_RUST_BUILD", "1")],
        lib_name: "nve_system_env_win_core",
        link_libs: &["advapi32", "dwmapi", "user32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nve_linux_gio",
        source: "linux/nve_system_env_linux_core.c",
        header: "linux/nve_system_env_linux_core.h",
        include_dir: "linux",
        extra_includes: &[],
        defines: &[
            ("NVE_SYSTEM_ENV_LINUX_HAS_GIO", "1"),
            ("NVE_SYSTEM_ENV_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nve_system_env_linux_core",
    });
}
