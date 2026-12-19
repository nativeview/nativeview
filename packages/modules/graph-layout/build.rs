//! Emits multi-language bindings from `src/spec.rs` and configures dynamic linking against the
//! shared `libnv_runtime` when building `nativeview-graph-layout` as a loadable per-module `cdylib`
//! (`cargo xtask module build graph-layout`).

fn main() {
    nativeview_codegen::build::emit_spec_bindings();
    nativeview_module_build::configure_rust_module_cdylib("nativeview_graph_layout");
}
