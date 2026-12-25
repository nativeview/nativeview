//! Compiles the canonical OS-native capability core(s) for `nativeview-media-picker`.

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    if !nativeview_module_build::native_feature_enabled() {
        return;
    }
    nativeview_module_build::compile_apple_core(&nativeview_module_build::AppleCoreConfig {
        source: "apple/Sources/NativeViewMediaPickerAppleCore/common.m",
        header: "apple/Sources/NativeViewMediaPickerAppleCore/include/nv/media_picker/apple/impl.h",
        include_dir: "apple/Sources/NativeViewMediaPickerAppleCore/include",
        extra_files: &[
            "apple/Sources/NativeViewMediaPickerAppleCore/ios.m",
            "apple/Sources/NativeViewMediaPickerAppleCore/macos.m",
        ],
        extra_includes: &[
            std::path::Path::new("apple/Sources/NativeViewMediaPickerAppleCore"),
            std::path::Path::new("cxx/include"),
        ],
        defines: &[("NV_MEDIA_PICKER_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_media_picker_apple_core",
        frameworks: &["Foundation", "ImageIO", "UniformTypeIdentifiers"],
        macos_frameworks: &["AppKit"],
        ios_frameworks: &["UIKit", "PhotosUI"],
    });
    nativeview_module_build::compile_win_core(&nativeview_module_build::WinCoreConfig {
        source: "windows/core.c",
        header: "windows/include/nv/media_picker/windows/core.h",
        include_dir: "windows/include",
        extra_files: &[],
        extra_includes: &[std::path::Path::new("cxx/include")],
        defines: &[("NV_MEDIA_PICKER_WIN_RUST_BUILD", "1")],
        lib_name: "nv_media_picker_win_core",
        link_libs: &["ole32", "shell32", "uuid"],
    });
    nativeview_module_build::compile_linux_core(&nativeview_module_build::LinuxCoreConfig {
        source: "linux/core.c",
        header: "linux/include/nv/media_picker/linux/core.h",
        include_dir: "linux/include",
        extra_files: &[],
        extra_includes: &[std::path::Path::new("cxx/include")],
        defines: &[("NV_MEDIA_PICKER_LINUX_RUST_BUILD", "1")],
        lib_name: "nv_media_picker_linux_core",
    });
}
