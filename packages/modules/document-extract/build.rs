use nativeview_module_build::{
    AppleCoreConfig, compile_apple_core, native_feature_enabled,
};

fn main() {
    if !native_feature_enabled() {
        return;
    }
    compile_apple_core(&AppleCoreConfig {
        source: "apple/Sources/NativeViewDocumentExtractAppleCore/core.m",
        header: "apple/Sources/NativeViewDocumentExtractAppleCore/include/nv/document_extract/apple/core.h",
        include_dir: "apple/Sources/NativeViewDocumentExtractAppleCore/include",
        extra_files: &[],
        extra_includes: &[],
        defines: &[("NV_DOCUMENT_EXTRACT_APPLE_RUST_BUILD", "1")],
        lib_name: "nv_document_extract_apple_core",
        frameworks: &["Foundation", "CoreGraphics", "ImageIO", "PDFKit", "Vision"],
        macos_frameworks: &[],
        ios_frameworks: &[],
    });
}
