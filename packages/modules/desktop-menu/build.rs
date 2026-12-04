use std::path::Path;

use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, native_feature_enabled, rerun_if_changed,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["cxx/include/nv/desktop_menu/desktop_menu_helpers_c.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewDesktopMenuAppleCore/nv_desktop_menu_apple_core.m",
        header: "apple/Sources/NativeViewDesktopMenuAppleCore/include/nv_desktop_menu_apple_core.h",
        include_dir: "apple/Sources/NativeViewDesktopMenuAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_DESKTOP_MENU_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_desktop_menu_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "CoreFoundation"],
        ios_frameworks: &[],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nv_desktop_menu_win_core.c",
        header: "windows/nv_desktop_menu_win_core.h",
        include_dir: "windows",
        extra_includes: &[Path::new("../../../cxx/include")],
        defines: &[("NV_DESKTOP_MENU_WIN_RUST_BUILD", "1")],
        lib_name: "nv_desktop_menu_win_core",
        link_libs: &["user32", "gdi32", "shell32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/nv_desktop_menu_linux_sni_core.c",
        header: "linux/nv_desktop_menu_linux_sni_core.h",
        include_dir: "linux",
        extra_includes: &[],
        defines: &[
            ("NV_DESKTOP_MENU_LINUX_HAS_GIO", "1"),
            ("NV_DESKTOP_MENU_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_desktop_menu_linux_sni_core",
    });
}
