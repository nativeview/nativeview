use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, native_feature_enabled, rerun_if_changed,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["cxx/include/nv/system_env/theme_helpers_c.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewSystemEnvAppleCore/core.m",
        header: "apple/Sources/NativeViewSystemEnvAppleCore/include/nv/system_env/apple/core.h",
        include_dir: "apple/Sources/NativeViewSystemEnvAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_SYSTEM_ENV_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_system_env_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/core.c",
        header: "windows/core.h",
        include_dir: "windows",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_SYSTEM_ENV_WIN_RUST_BUILD", "1")],
        lib_name: "nv_system_env_win_core",
        link_libs: &["advapi32", "dwmapi", "user32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/core.c",
        header: "linux/include/nv/system_env/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[
            ("NV_SYSTEM_ENV_LINUX_HAS_GIO", "1"),
            ("NV_SYSTEM_ENV_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_system_env_linux_core",
    });
}
