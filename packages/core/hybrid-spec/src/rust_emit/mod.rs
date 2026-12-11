//! Rust target of NV hybrid FFI codegen.
//!
//! Emits `<stem>_hybrid.generated.rs` holding only what a spec decides: `#[repr(u32)]` enums,
//! `#[repr(C)]` POD and owned structs, POD `NvHybridOpt*` options, `<Name>Hybrid` traits,
//! `#[repr(C)]` vtables with `extern "C"` trampolines (`build_<name>_vtable::<Impl>()`), and typed
//! view props / events. Everything static (owned C buffers, status codes, the `NvBinValue` codec
//! of every type, trampoline error plumbing) is the checked-in `nativeview_abi::hybrid` runtime.
//!
//! Generated code names every `nativeview_abi` item by its path and imports nothing, so no spec can make
//! it emit an unused (or shadowed) import.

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
use types_emitter::{emit_pod_option_structs, emit_rust_enum, emit_rust_struct};
use view_emitter::{emit_rust_module, emit_rust_view};
use wire::emitter::emit_wire_module;

/// Generated Rust source file produced by [`generate_hybrid_rust`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedRust {
    /// Output filename relative to the destination directory (e.g. `"echo_hybrid.generated.rs"`).
    pub relative_path: String,
    /// Complete generated Rust source code.
    pub content: String,
}

/// Outer lint allow attribute emitted onto generated Rust `impl`/`fn`/`mod` blocks so
/// generated files pass `-D warnings` and `-D missing_docs` both standalone and when `include!`-ed
/// from `OUT_DIR`.
pub(super) const GENERATED_ALLOW_ATTR: &str = "#[allow(missing_docs, clippy::too_many_arguments, clippy::undocumented_unsafe_blocks, clippy::missing_safety_doc, clippy::redundant_closure, clippy::needless_borrow, clippy::needless_question_mark, clippy::deref_addrof, clippy::let_unit_value)]";

/// Emits the Rust hybrid module body of `spec` (without the file-level `@generated` banner) so
/// both `#[nativeview_hybrid_spec]` proc-macro expansion and `nv codegen hybrid --target rust` execute
/// the exact same emitter.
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
    for e in &spec.enums {
        emit_rust_enum(&mut body, e, uses_legacy, has_direct);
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

/// Emits the Rust hybrid bindings of `spec` (Direct-First wire-free by default, or `nativeview_abi::hybrid`
/// when `binding = "vtable"`, views, or `HybridType::Value` are used).
///
/// # Examples
///
/// ```rust
/// use nativeview_hybrid_spec::{generate_hybrid_rust, parse_hybrid_rust_spec};
///
/// let spec = parse_hybrid_rust_spec(r#"
///     #[nativeview_hybrid_spec(namespace = "demo")]
///     pub mod ffi {
///         #[nv_hybrid_enum]
///         #[repr(u32)]
///         pub enum Mode { Off = 0, On = 1 }
///     }
/// "#).expect("parse");
/// let out = generate_hybrid_rust(&spec).expect("emit");
/// assert_eq!(out.relative_path, "demo_hybrid.generated.rs");
/// assert!(out.content.contains("pub enum Mode"));
/// ```
pub fn generate_hybrid_rust(spec: &HybridFileSpec) -> Result<GeneratedRust, SpecError> {
    let body = generate_hybrid_rust_body(spec)?;

    let mut out = CodeWriter::with_capacity(body.len() + 1024);
    writeln!(
        out,
        "// @generated by nativeview-codegen (hybrid Rust target) — DO NOT EDIT."
    );
    writeln!(
        out,
        "// Spec-specific bindings over `nativeview_abi`. Trampolines rely on the C ABI contract"
    );
    writeln!(
        out,
        "// (live handles, valid slices) rather than per-block safety comments."
    );
    writeln!(
        out,
        "// Uses outer `#[allow(...)]` on generated blocks (no inner `#![...]`) so this file"
    );
    writeln!(
        out,
        "// compiles both standalone and via `include!(concat!(env!(\"OUT_DIR\"), \"/...\"))`."
    );
    writeln!(out);
    out.push_str(&body);

    Ok(GeneratedRust {
        relative_path: format!("{}_hybrid.generated.rs", spec.stem_snake()),
        content: out.into_string(),
    })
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
