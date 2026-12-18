//! Lean declarative Direct-FFI / Hybrid FFI specification IR, `syn` 2 frontend,
//! shared Direct / `#[batchable]` lowering model, and Rust bindings emitter.
//!
//! `nativeview-hybrid-spec` is the dependency-light core shared by the
//! [`nativeview-hybrid-macros`](https://docs.rs/nativeview-hybrid-macros) proc-macro crate
//! and the multi-language [`nativeview-codegen`](https://docs.rs/nativeview-codegen) compiler.
//! Keeping it strictly on `nativeview-hash`, `proc-macro2`, and `syn` lets proc-macro
//! expansion compile in parallel with `nativeview-abi` and `nativeview-codec` without pulling
//! in Askama templates, TOML parsing, or foreign-host emitters.
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate (`features = ["codegen"]` re-exports this crate under `nativeview::codegen::hybrid_spec`).
//!
//! ![Module Platform Host Pipeline](https://nativeview.org/assets/docs/module-platform-host.svg)
//!
//! ## Quick Start
//!
//! Parse a declarative `#[nativeview_hybrid_spec]` Rust source string into a validated
//! [`HybridFileSpec`] and expand the Rust module body produced by the proc macro:
//!
//! ```rust
//! use nativeview_hybrid_spec::{
//!     generate_hybrid_rust_body, parse_hybrid_rust_spec,
//! };
//!
//! let source = r#"
//!     #[nativeview_hybrid_spec(namespace = "echo")]
//!     pub mod ffi {
//!         #[nv_hybrid_module(name = "Echo", binding = "direct", impl = "rust", stateless = true)]
//!         pub trait EchoSpec {
//!             fn ping(value: i32) -> i32;
//!         }
//!     }
//! "#;
//!
//! let spec = parse_hybrid_rust_spec(source).expect("valid hybrid spec");
//! assert_eq!(spec.stem_snake(), "echo");
//! assert_eq!(spec.modules.len(), 1);
//!
//! let body = generate_hybrid_rust_body(&spec).expect("expand rust bindings");
//! assert!(body.contains("EchoHybrid"));
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`schema`]: Intermediate representation ([`HybridFileSpec`], [`HybridModuleSpec`],
//!   [`HybridViewSpec`], [`HybridStructSpec`], [`HybridEnumSpec`], [`HybridType`]),
//!   deterministic XXH64 schema hashing, [`InterfaceId`] derivation, and strict validation.
//! - [`frontend`]: `syn` 2 parser supporting inline proc-macro modules ([`parse_hybrid_mod`])
//!   and standalone `.rs` spec files ([`parse_hybrid_rust_spec`], [`parse_hybrid_rust_spec_file`]).
//! - [`model`]: Shared Direct-First ([`model::direct`]) and `#[batchable]` command-buffer
//!   ([`model::batch`]) lowering consumed by Rust and all foreign-host emitters.
//! - [`rust_emit`]: Proc-macro Rust expansion engine ([`generate_hybrid_rust_body`],
//!   [`generate_hybrid_rust_body_validated`], [`wrap_rust_module`]).
//! - [`naming`] & [`writer`]: Cross-language identifier/casing helpers and [`CodeWriter`].
//! - [`error`]: Span-preserving [`SpecError`] diagnostics.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod error;
pub mod frontend;
pub mod model;
pub mod naming;
pub mod rust_emit;
pub mod schema;
pub mod writer;

pub use error::SpecError;
pub use frontend::{
    SAFE_MODULE_ATTRS, parse_hybrid_mod, parse_hybrid_mod_in, parse_hybrid_rust_spec,
    parse_hybrid_rust_spec_file, parse_hybrid_rust_spec_file_with_includes,
    source_has_hybrid_spec_attr,
};
pub use rust_emit::{
    generate_hybrid_rust_body, generate_hybrid_rust_body_validated, wrap_rust_module,
};
pub use schema::{
    DefaultLiteral, HybridAliasSpec, HybridBinding, HybridConstSpec, HybridDefaultValue,
    HybridEnumSpec, HybridEnumVariant, HybridEventSpec, HybridFieldSpec, HybridFileSpec,
    HybridImpl, HybridMethodSpec, HybridModuleSpec, HybridParamSpec, HybridPropSpec,
    HybridStructSpec, HybridTaggedEnumSpec, HybridTaggedVariantFields, HybridTaggedVariantSpec,
    HybridTarget, HybridType, HybridViewSpec, InterfaceId, NV_HYBRID_ABI_VERSION,
    NV_HYBRID_INTERFACE_ID_BASE, NV_HYBRID_INTERFACE_ID_MASK, PodOptionScope,
    RESERVED_BATCH_PROTOCOL_STATUSES, compute_hybrid_interface_id,
    reserved_batch_protocol_status_name,
};
pub use writer::CodeWriter;
