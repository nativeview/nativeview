use nve_module_build::{AppleCoreConfig, compile_apple_core, native_feature_enabled};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NveHapticsAppleCore/nve_haptics_apple_core.m",
        header: "apple/Sources/NveHapticsAppleCore/include/nve_haptics_apple_core.h",
        include_dir: "apple/Sources/NveHapticsAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NVE_HAPTICS_APPLE_RUST_BUILD", "1")],
        lib_name: "nve_haptics_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit"],
    });
}
