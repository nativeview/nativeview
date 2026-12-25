use nativeview_module_build::{
    AppleCoreConfig, WinCoreConfig, compile_apple_core, compile_win_core, native_feature_enabled,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewHapticsAppleCore/core.m",
        header: "apple/Sources/NativeViewHapticsAppleCore/include/nv/haptics/apple/core.h",
        include_dir: "apple/Sources/NativeViewHapticsAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_HAPTICS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_haptics_apple_core",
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
        defines: &[("NV_HAPTICS_WIN_RUST_BUILD", "1")],
        lib_name: "nv_haptics_win_core",
        link_libs: &["kernel32"],
    });
}
