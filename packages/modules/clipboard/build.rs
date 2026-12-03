use std::env;

use nve_module_build::{AppleCoreConfig, WinCoreConfig, compile_apple_core, compile_win_core};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveClipboardAppleCore/nve_clipboard_apple_core.m",
        header: "apple/Sources/NveClipboardAppleCore/include/nve_clipboard_apple_core.h",
        include_dir: "apple/Sources/NveClipboardAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NVE_CLIP_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_clipboard_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
    compile_win_core(&WinCoreConfig {
        source: "windows/nve_clipboard_win_core.c",
        header: "windows/nve_clipboard_win_core.h",
        include_dir: "windows",
        extra_includes: &[],
        defines: &[("NVE_CLIP_WIN_RUST_BUILD", "1")],
        lib_name: "nve_clipboard_win_core",
        link_libs: &["user32", "kernel32"],
    });
}
