use nativeview_module_build::{
    AppleCoreConfig, WinCoreConfig, compile_apple_core, compile_win_core, native_feature_enabled,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewClipboardAppleCore/nv_clipboard_apple_core.m",
        header: "apple/Sources/NativeViewClipboardAppleCore/include/nv_clipboard_apple_core.h",
        include_dir: "apple/Sources/NativeViewClipboardAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_CLIP_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_clipboard_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nv_clipboard_win_core.c",
        header: "windows/nv_clipboard_win_core.h",
        include_dir: "windows",
        extra_includes: &[],
        defines: &[("NV_CLIP_WIN_RUST_BUILD", "1")],
        lib_name: "nv_clipboard_win_core",
        link_libs: &["user32", "kernel32"],
    });
}
