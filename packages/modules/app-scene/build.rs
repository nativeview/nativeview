use std::env;
use std::path::Path;

use nve_module_build::{AppleCoreConfig, compile_apple_core, rerun_if_changed};

fn main() {
    println!("cargo:rerun-if-env-changed=CARGO_FEATURE_NATIVE");
    if env::var_os("CARGO_FEATURE_NATIVE").is_none() {
        return;
    }
    rerun_if_changed(&["apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_core_internal.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_core.m",
        header: "apple/Sources/NveAppSceneAppleCore/include/nve_app_scene_apple_core.h",
        include_dir: "apple/Sources/NveAppSceneAppleCore/include",
        extra_files: &["apple/Sources/NveAppSceneAppleCore/nve_app_scene_apple_flyout.m"],
        extra_includes: &[Path::new("apple/Sources/NveAppSceneAppleCore")],
        defines: &[("NVE_APP_SCENE_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_app_scene_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit", "QuartzCore"],
        ios_frameworks: &[],
    });
}
