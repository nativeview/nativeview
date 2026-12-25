//! Generates Direct-FFI bindings from `src/spec.rs` and configures optional `cdylib` linking
//! against `libnv_runtime`.

fn main() {
    nativeview_codegen::build::emit_spec_bindings();
    nativeview_module_build::configure_rust_module_cdylib("nativeview_updater");
}
