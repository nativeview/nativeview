//! Emits multi-language bindings from `src/spec.rs` and configures dynamic linking against the
//! shared `libnv_runtime` when building `nativeview-media-fit` as a loadable per-module `cdylib`
//! (`cargo xtask module build media-fit`).

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    nativeview_module_build::configure_rust_module_cdylib("nativeview_media_fit");
}
