//! Compiles the canonical OS-native capability core(s) for `nativeview-splash`.

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !nativeview_module_build::native_feature_enabled() {
        return;
    }
    nativeview_module_build::compile_apple_core(&nativeview_module_build::AppleCoreConfig {
        source: "apple/Sources/NativeViewSplashAppleCore/impl.m",
        header: "apple/Sources/NativeViewSplashAppleCore/include/nv/splash/apple/impl.h",
        include_dir: "apple/Sources/NativeViewSplashAppleCore/include",
        extra_files: &[],
        extra_includes: &[std::path::Path::new("cxx/include")],
        defines: &[("NV_SPLASH_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_splash_apple_core",
        frameworks: &["Foundation", "QuartzCore"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    nativeview_module_build::compile_win_core(&nativeview_module_build::WinCoreConfig {
        source: "windows/core.c",
        header: "windows/include/nv/splash/windows/core.h",
        include_dir: "windows/include",
        extra_files: &[],
        extra_includes: &[std::path::Path::new("cxx/include")],
        defines: &[("NV_SPLASH_WIN_RUST_BUILD", "1")],
        lib_name: "nv_splash_win_core",
        link_libs: &["user32", "msimg32"],
    });
    nativeview_module_build::compile_linux_core(&nativeview_module_build::LinuxCoreConfig {
        source: "linux/core.c",
        header: "linux/include/nv/splash/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[std::path::Path::new("cxx/include")],
        defines: &[("NV_SPLASH_LINUX_RUST_BUILD", "1")],
        lib_name: "nv_splash_linux_core",
    });
}
