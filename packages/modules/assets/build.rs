use nativeview_module_build::{
    AppleCoreConfig, compile_apple_core, configure_rust_module_cdylib, native_feature_enabled,
    rerun_if_changed,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    configure_rust_module_cdylib("nativeview_assets");

    if !native_feature_enabled() {
        return;
    }
    rerun_if_changed(&[
        "cxx/include/nv/assets/path.h",
        "cxx/include/nv/assets/apple.h",
        "cxx/include/nv/assets/manifest.h",
        "cxx/include/nv/assets/apple_remote.h",
    ]);
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewAssetsAppleCore/core.m",
        header: "apple/Sources/NativeViewAssetsAppleCore/include/nv/assets/apple/core.h",
        include_dir: "apple/Sources/NativeViewAssetsAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_ASSETS_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_assets_apple_core",
        frameworks: &["Foundation", "CoreGraphics", "CoreText"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
}
