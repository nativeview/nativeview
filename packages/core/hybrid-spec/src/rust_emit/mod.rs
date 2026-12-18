//! Rust expansion engine behind the `#[nativeview_hybrid_spec]` proc macro.
//!
//! Emits the module body holding only what a spec declares: `#[repr(u32)]`/`#[repr(u8)]`/`#[repr(i32)]`
//! enums, `#[repr(C)]` POD and owned structs, POD `NvHybridOpt*` options, `<Name>Hybrid` /
//! `<Name>Backend` traits, Direct-FFI C-ABI clients/exports, batch command buffers, `#[repr(C)]`
//! vtables (`build_<name>_vtable::<Impl>()`), and typed view props / events. Everything static
//! (owned C buffers, status codes, codecs, trampoline error plumbing) lives in `nativeview_abi`.
//!
//! Emitted code names every `nativeview_abi` item by its path and imports nothing, so no spec can
//! cause an unused or shadowed import.

mod direct;
mod type_map;
mod types_emitter;
mod view_emitter;
mod vtable_emitter;
mod wire;

use crate::error::SpecError;
use crate::model::direct::{spec_has_direct_modules, spec_uses_legacy_hybrid_runtime};
use crate::naming::sanitize_single_line_comment;
use crate::schema::HybridFileSpec;
use crate::writer::CodeWriter;

use type_map::CodecSupport;
use types_emitter::{
    emit_pod_option_structs, emit_rust_enum, emit_rust_handle, emit_rust_struct,
    emit_rust_tagged_enum,
};
use view_emitter::{emit_rust_module, emit_rust_view};
use wire::emitter::emit_wire_module;

/// Outer lint allow attribute emitted onto expanded Rust `impl`/`fn`/`mod` blocks so
/// `#[nativeview_hybrid_spec]` modules pass `-D warnings` and `-D missing_docs`.
pub(super) const GENERATED_ALLOW_ATTR: &str = "#[allow(missing_docs, clippy::too_many_arguments, clippy::undocumented_unsafe_blocks, clippy::missing_safety_doc, clippy::redundant_closure, clippy::needless_borrow, clippy::needless_question_mark, clippy::deref_addrof, clippy::let_unit_value)]";

/// Validates `spec` and expands its Rust hybrid module body (Direct-First wire-free by default, or
/// `nativeview_abi::hybrid` when `binding = "vtable"`, views, or `HybridType::Value` are used).
///
/// # Examples
///
/// ```rust
/// use nativeview_hybrid_spec::{generate_hybrid_rust_body, parse_hybrid_rust_spec};
///
/// let spec = parse_hybrid_rust_spec(r#"
///     #[nativeview_hybrid_spec(namespace = "demo")]
///     pub mod ffi {
///         #[nv_hybrid_enum]
///         #[repr(u32)]
///         pub enum Mode { Off = 0, On = 1 }
///     }
/// "#).expect("parse");
/// let body = generate_hybrid_rust_body(&spec).expect("expand");
/// assert!(body.contains("pub enum Mode"));
/// ```
pub fn generate_hybrid_rust_body(spec: &HybridFileSpec) -> Result<String, SpecError> {
    spec.validate()?;
    generate_hybrid_rust_body_validated(spec)
}

/// Emits the Rust hybrid module body of an already-validated `spec` (such as one just returned by
/// [`crate::parse_hybrid_mod`]), skipping a redundant [`HybridFileSpec::validate`] pass.
pub fn generate_hybrid_rust_body_validated(spec: &HybridFileSpec) -> Result<String, SpecError> {
    let codec = CodecSupport::new(spec);
    codec.check_members(spec)?;

    let uses_legacy = spec_uses_legacy_hybrid_runtime(spec);
    let has_direct = spec_has_direct_modules(spec);

    let mut body = CodeWriter::with_capacity(16 * 1024);
    if uses_legacy {
        writeln!(body, "pub use nativeview_abi::hybrid::{{");
        writeln!(
            body,
            "    NvHybridOwnedBytes, NvHybridStatus, NvHybridValue, NV_HYBRID_ABI_VERSION,"
        );
        writeln!(body, "}};");
        writeln!(body);
    }
    writeln!(
        body,
        "/// File-wide deterministic XXH64 schema hash across all declared hybrid items."
    );
    writeln!(
        body,
        "pub const NV_HYBRID_FILE_SCHEMA_HASH: u64 = 0x{:016X};",
        spec.file_schema_hash()
    );
    writeln!(body);
    for a in spec.serializable_handles() {
        emit_rust_handle(&mut body, a, has_direct);
    }
    for e in &spec.enums {
        emit_rust_enum(&mut body, e, uses_legacy, has_direct);
    }
    for te in &spec.tagged_enums {
        emit_rust_tagged_enum(&mut body, te, spec, &codec, has_direct);
    }
    for s in spec.structs_topological() {
        emit_rust_struct(&mut body, s, spec, &codec, uses_legacy, has_direct);
    }
    emit_pod_option_structs(&mut body, spec);
    for m in &spec.modules {
        emit_rust_module(&mut body, m, spec);
    }
    for v in &spec.views {
        emit_rust_view(&mut body, v, spec);
    }
    if has_direct {
        emit_wire_module(&mut body, spec);
    }
    Ok(body.into_string())
}

/// Wraps a generated Rust body inside `{doc_attrs}#[allow(missing_docs)]\n{vis}mod {ident} {{ ... }}`
/// for proc-macro output so generated bindings never trigger `missing_docs` in consumer crates.
pub fn wrap_rust_module(doc_attrs: &str, vis: &str, ident: &str, body: &str) -> String {
    let mut out =
        CodeWriter::with_capacity(doc_attrs.len() + vis.len() + ident.len() + body.len() + 64);
    out.push_str(doc_attrs);
    writeln!(out, "#[allow(missing_docs)]");
    writeln!(out, "{vis}mod {ident} {{");
    out.push_str(body);
    writeln!(out, "}}");
    out.into_string()
}

fn emit_doc_comments(out: &mut CodeWriter, indent: &str, doc: Option<&str>) {
    for line in doc.into_iter().flat_map(str::lines) {
        let clean = sanitize_single_line_comment(line);
        if clean.is_empty() {
            writeln!(out, "{indent}///");
        } else {
            writeln!(out, "{indent}/// {clean}");
        }
    }
}
