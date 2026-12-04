use nativeview_module_build::{
    AppleCoreConfig, LinuxPkgCoreConfig, WinCoreConfig, compile_apple_core,
    compile_linux_pkg_core, compile_win_core, native_feature_enabled,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewSecureStoreAppleCore/nv_secure_store_apple_core.m",
        header: "apple/Sources/NativeViewSecureStoreAppleCore/include/nv_secure_store_apple_core.h",
        include_dir: "apple/Sources/NativeViewSecureStoreAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_SECURE_STORE_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_secure_store_apple_core",
        frameworks: &["Foundation", "CoreFoundation", "Security"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nv_secure_store_win_core.c",
        header: "windows/nv_secure_store_win_core.h",
        include_dir: "windows",
        extra_includes: &[],
        defines: &[("NV_SECURE_STORE_WIN_RUST_BUILD", "1")],
        lib_name: "nv_secure_store_win_core",
        link_libs: &["advapi32", "kernel32"],
    });
    compile_linux_pkg_core(&LinuxPkgCoreConfig {
        pkg: "gio-2.0",
        rustc_cfg: "nv_linux_gio",
        source: "linux/nv_secure_store_linux_core.c",
        header: "linux/nv_secure_store_linux_core.h",
        include_dir: "linux",
        extra_includes: &[],
        defines: &[
            ("NV_SECURE_STORE_LINUX_HAS_GIO", "1"),
            ("NV_SECURE_STORE_LINUX_RUST_BUILD", "1"),
        ],
        lib_name: "nv_secure_store_linux_core",
    });
}
