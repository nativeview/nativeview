//! Rust target emitters (`import_rn` props/event bindings and Hybrid FFI vtables/types).

pub mod import_rn;

/// Hybrid FFI Rust emitter (delegated to [`nativeview_hybrid_spec::rust_emit`]).
pub mod hybrid {
    use crate::error::CodegenError;
    use crate::schema::export::GeneratedFile;
    use crate::schema::hybrid::HybridFileSpec;

    /// Emits the Rust hybrid bindings of `spec` via [`nativeview_hybrid_spec::generate_hybrid_rust`].
    pub fn generate_hybrid_rust(spec: &HybridFileSpec) -> Result<Vec<GeneratedFile>, CodegenError> {
        let generated = nativeview_hybrid_spec::generate_hybrid_rust(spec)?;
        Ok(vec![GeneratedFile {
            relative_path: generated.relative_path,
            content: generated.content,
        }])
    }
}

pub use hybrid::generate_hybrid_rust;
