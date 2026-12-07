use std::env;

use nativeview_module_build::{
    AppleCoreConfig, LinuxCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_core, compile_linux_pkg_core, compile_win_core, native_feature_enabled,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }

    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewNotificationsAppleCore/core.m",
        header: "apple/Sources/NativeViewNotificationsAppleCore/include/nv/notifications/apple/core.h",
        include_dir: "apple/Sources/NativeViewNotificationsAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_NOTIFICATIONS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_notifications_apple_core",
        frameworks: &["Foundation", "UserNotifications"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });

    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_NOTIFICATIONS_WIN_RUST_BUILD", "1")],
        lib_name: "nv_notifications_win_core",
        link_libs: &["shell32", "user32", "kernel32"],
    });

    let compiled_gio = compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/notifications/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[
            ("NV_NOTIFICATIONS_LINUX_HAS_GIO", "1"),
            ("NV_NOTIFICATIONS_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_notifications_linux_core",
    });
    if !compiled_gio {
        compile_linux_core(&LinuxCoreConfig {
            source: "linux/core.c",
            header: "linux/include/nv/notifications/linux/core.h",
            include_dir: "linux/include",
            extra_files: &[],
            extra_includes: &[],
            defines: &[("NV_NOTIFICATIONS_LINUX_RUST_BUILD", "1")],
            lib_name: "nv_notifications_linux_core",
        });
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=pthread");
    }
}
