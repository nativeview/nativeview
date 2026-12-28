use std::path::Path;

use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core, compile_linux_pkg_core,
    compile_win_core, native_feature_enabled, rerun_if_changed,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["apple/Sources/NativeViewAppSceneAppleCore/internal.h", "windows/internal.h"]);
    compile_win_core(&WinCoreConfig {
        source: "windows/shell_core.c",
        header: "windows/include/nv/app_scene/windows/shell_core.h",
        include_dir: "windows/include",
        extra_files: &["windows/badge.c"],
        extra_includes: &[],
        defines: &[("NV_APP_SCENE_WIN_RUST_BUILD", "1")],
        lib_name: "nv_app_scene_win_core",
        link_libs: &["user32", "gdi32", "ole32", "uuid", "dwmapi"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/input_pane.c",
        header: "windows/include/nv/app_scene/windows/input_pane.h",
        include_dir: "windows/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[],
        lib_name: "nv_app_scene_win_input_pane",
        link_libs: &["user32"],
    });
    let _ = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/shell_core.c",
        header: "linux/include/nv/app_scene/linux/shell_core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[
            ("NV_APP_SCENE_LINUX_HAS_GIO", "1"),
            ("NV_APP_SCENE_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_app_scene_linux_core",
    });
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewAppSceneAppleCore/core.m",
        header: "apple/Sources/NativeViewAppSceneAppleCore/include/nv/app_scene/apple/core.h",
        include_dir: "apple/Sources/NativeViewAppSceneAppleCore/include",
        extra_files: &[
            "apple/Sources/NativeViewAppSceneAppleCore/flyout.m",
            "apple/Sources/NativeViewAppSceneAppleCore/progress.m",
        ],
        extra_includes: &[Path::new("apple/Sources/NativeViewAppSceneAppleCore")],
        defines: &[("NV_APP_SCENE_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_app_scene_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "QuartzCore"],
        ios_frameworks: &[],
    });
}
