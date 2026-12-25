use std::path::Path;

use nativeview_module_build::{
    AppleCoreConfig, compile_apple_core, native_feature_enabled, rerun_if_changed,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["apple/Sources/NativeViewAppSceneAppleCore/internal.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewAppSceneAppleCore/core.m",
        header: "apple/Sources/NativeViewAppSceneAppleCore/include/nv/app_scene/apple/core.h",
        include_dir: "apple/Sources/NativeViewAppSceneAppleCore/include",
        extra_files: &["apple/Sources/NativeViewAppSceneAppleCore/flyout.m"],
        extra_includes: &[Path::new("apple/Sources/NativeViewAppSceneAppleCore")],
        defines: &[("NV_APP_SCENE_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_app_scene_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "QuartzCore"],
        ios_frameworks: &[],
    });
}
