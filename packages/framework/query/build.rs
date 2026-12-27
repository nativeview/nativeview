//! Emits multi-language bindings from `src/spec.rs` and configures dynamic linking against the
//! shared `libnv_runtime` when building `nativeview-query` as a loadable per-module `cdylib`.

fn main() {
    println!("cargo:rustc-check-cfg=cfg(nv_workspace_snippets)");
    if std::path::Path::new("../../../examples/nativeview-docs-site/snippets/query.rs").exists() {
        println!("cargo:rustc-cfg=nv_workspace_snippets");
    }
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
    nativeview_module_build::configure_rust_module_cdylib("nativeview_query");
}
