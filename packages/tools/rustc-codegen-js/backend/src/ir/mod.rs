//! Serializable backend IR and monomorphic type/layout tables.
//!
//! `CodegenBackend::link` does not receive a `TyCtxt`. To run whole-program type classification
//! (deciding which types live in the linear `ArrayBuffer` heap vs. idiomatic JS objects) and
//! lower reachable items consistently across `.rlib` boundaries, each crate extracts canonical
//! type layouts (`TypeTable`) and byte-observation seeds (`ByteSeed`) during `codegen_crate`
//! and serializes them into its object footer.

pub(crate) mod body;
pub(crate) mod extract;
pub(crate) mod extract_body;
mod extract_const;
pub(crate) mod types;

pub(crate) use body::IrItem;
pub(crate) use types::{ByteSeed, TypeId, TypeInfo, TypeKind, TypeTable};
