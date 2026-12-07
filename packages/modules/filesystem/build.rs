use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, native_feature_enabled, rerun_if_changed,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["cxx/include/nv/filesystem/helpers_c.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewFilesystemAppleCore/core.m",
        header: "apple/Sources/NativeViewFilesystemAppleCore/include/nv/filesystem/apple/core.h",
        include_dir: "apple/Sources/NativeViewFilesystemAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_FILESYSTEM_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_filesystem_apple_core",
        frameworks: &["Foundation", "UniformTypeIdentifiers"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_FILESYSTEM_WIN_RUST_BUILD", "1")],
        lib_name: "nv_filesystem_win_core",
        link_libs: &["shell32", "ole32", "uuid", "user32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/filesystem/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[
            ("NV_FILESYSTEM_LINUX_HAS_GIO", "1"),
            ("NV_FILESYSTEM_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_filesystem_linux_core",
    });
}
