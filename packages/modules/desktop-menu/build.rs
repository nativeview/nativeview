use std::env;
use std::path::Path;

use nve_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, rerun_if_changed,
};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    rerun_if_changed(&["cxx/include/nve/desktop_menu/desktop_menu_helpers_c.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveDesktopMenuAppleCore/nve_desktop_menu_apple_core.m",
        header: "apple/Sources/NveDesktopMenuAppleCore/include/nve_desktop_menu_apple_core.h",
        include_dir: "apple/Sources/NveDesktopMenuAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NVE_DESKTOP_MENU_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_desktop_menu_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "CoreFoundation"],
        ios_frameworks: &[],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nve_desktop_menu_win_core.c",
        header: "windows/nve_desktop_menu_win_core.h",
        include_dir: "windows",
        extra_includes: &[Path::new("../../../cxx/include")],
        defines: &[("NVE_DESKTOP_MENU_WIN_RUST_BUILD", "1")],
        lib_name: "nve_desktop_menu_win_core",
        link_libs: &["user32", "gdi32", "shell32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nve_linux_gio",
        source: "linux/nve_desktop_menu_linux_sni_core.c",
        header: "linux/nve_desktop_menu_linux_sni_core.h",
        include_dir: "linux",
        extra_includes: &[],
        defines: &[
            ("NVE_DESKTOP_MENU_LINUX_HAS_GIO", "1"),
            ("NVE_DESKTOP_MENU_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nve_desktop_menu_linux_sni_core",
    });
}
