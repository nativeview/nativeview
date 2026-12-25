//! Emits Swift, Kotlin/JNI, Dart, C/C++, and TypeScript SDK bindings from `src/spec.rs`.

fn main() {
    if !std::path::Path::new("Cargo.toml.orig").exists() {
        nativeview_codegen::build::emit_spec_bindings();
    }
}
