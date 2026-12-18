//! Configures dynamic linking against the shared `libnv_runtime` when building `nativeview-http`
//! as a loadable per-module `cdylib` (`cargo xtask module build http`).

fn main() {
    nativeview_codegen::build::emit_spec_bindings();
    nativeview_module_build::configure_rust_module_cdylib("nativeview_http");
}
