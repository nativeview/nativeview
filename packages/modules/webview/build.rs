//! Emits Swift, Kotlin/JNI, Dart, C/C++, and TypeScript SDK bindings from `src/spec.rs`.

fn main() {
    nativeview_codegen::build::emit_spec_bindings();
}
