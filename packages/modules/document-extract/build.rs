//! Emits multi-language bindings from `src/spec.rs`, configures dynamic linking against the
//! shared `libnv_runtime` when building `nativeview-document-extract` as a loadable per-module
//! `cdylib`, and compiles the optional Apple PDFKit + Vision core when feature `native` is enabled.

use nativeview_module_build::{
    AppleCoreConfig, compile_apple_core, configure_rust_module_cdylib, native_feature_enabled,
};

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    configure_rust_module_cdylib("nativeview_document_extract");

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
