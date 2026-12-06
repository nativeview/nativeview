use nativeview_module_build::{AppleCoreConfig, compile_apple_core, native_feature_enabled, rerun_if_changed};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&["cxx/include/nv/assets/nv_asset_path.h", "cxx/include/nv/assets/nv_asset_apple.h"]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewAssetsAppleCore/nv_assets_apple_core.m",
        header: "apple/Sources/NativeViewAssetsAppleCore/include/nv_assets_apple_core.h",
        include_dir: "apple/Sources/NativeViewAssetsAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_ASSETS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_assets_apple_core",
        frameworks: &["Foundation"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
}
