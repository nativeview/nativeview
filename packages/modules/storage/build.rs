//! Configures dynamic linking against the shared `libnv_runtime` when building
//! `nativeview-storage` as a loadable per-module `cdylib` (`cargo xtask module build storage`).

fn main() {
    nativeview_codegen::build::emit_spec_bindings();
    nativeview_module_build::configure_rust_module_cdylib("nativeview_storage");
}
