//! Lean declarative Direct-FFI / Hybrid FFI specification IR, `syn` 2 frontend,
//! shared Direct / `#[batchable]` lowering model, and Rust bindings emitter.
//!
//! Depends strictly on `nativeview-hash`, `proc-macro2`, and `syn` so proc-macro expansion in
//! `nativeview-hybrid-macros` compiles in parallel with `nativeview-abi` and `nativeview-codec` without pulling in
//! Askama templates, TOML parsing, or foreign-host emitters.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod error;
pub mod frontend;
pub mod model;
pub mod naming;
pub mod rust_emit;
pub mod schema;
pub mod writer;

pub use error::SpecError;
pub use frontend::{
    SAFE_MODULE_ATTRS, parse_hybrid_mod, parse_hybrid_rust_spec, parse_hybrid_rust_spec_file,
    source_has_hybrid_spec_attr,
};
pub use rust_emit::{
    GeneratedRust, generate_hybrid_rust, generate_hybrid_rust_body,
    generate_hybrid_rust_body_validated, wrap_rust_module,
};
pub use schema::{
    DefaultLiteral, HybridAliasSpec, HybridBinding, HybridConstSpec, HybridDefaultValue,
    HybridEnumSpec, HybridEnumVariant, HybridEventSpec, HybridFieldSpec, HybridFileSpec,
    HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridPropSpec,
    HybridStructSpec, HybridTarget, HybridType, HybridViewSpec, InterfaceId,
    NV_HYBRID_ABI_VERSION, NV_HYBRID_INTERFACE_ID_BASE, NV_HYBRID_INTERFACE_ID_MASK,
    PodOptionScope, RESERVED_BATCH_PROTOCOL_STATUSES, compute_hybrid_interface_id,
    reserved_batch_protocol_status_name,
};
pub use writer::CodeWriter;
