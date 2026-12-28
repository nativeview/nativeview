//! Form state, dynamic field arrays, canonical [`FieldRef`], typed values, runtime schemas,
//! async controller, and hardened draft persistence.

mod array_ops;
pub mod arrays;
mod async_validation;
pub(crate) mod coerce;
pub mod controller;
pub mod draft;
pub(crate) use draft::codec as draft_codec;
pub use draft::scope as draft_scope;
#[cfg(test)]
mod hardening_tests;
pub mod ref_key;
pub mod schema;
mod schema_ops;
mod state;
pub mod value;

pub use arrays::{ArrayRowState, ArrayValidationToken, FieldArrayState};
pub use draft::{
    DraftStorageAtomicity, default_native_draft_path, set_default_draft_storage_factory,
    set_default_native_draft_path,
};
pub use draft_scope::{
    DEFAULT_FORM_DRAFT_TTL_MS, DraftMetadata, DraftPolicy, DraftScope, DraftSyncEvent,
    DraftSyncSubscription, FORM_DRAFT_V2_MAGIC, FORM_DRAFT_V2_SCHEMA_VERSION, FormDraftSyncHub,
    MAX_DRAFT_MATERIALIZED_CELLS, TypedFormDraft, current_epoch_ms, decode_typed_form_draft,
    encode_typed_form_draft, encode_typed_form_draft_with_arrays, filter_draft_fields,
    load_typed_draft_with_ttl,
};
pub use ref_key::{ArrayRowId, DraftArraySnapshot, FieldRef, FieldValidationToken, FormClock};
pub use schema::{FieldKindSchema, FieldRule, FieldSchema, FormSchema, SchemaCustomValidator};
pub use state::*;
pub use value::{
    DraftValue, FieldPathIter, FormPathSegment, MAX_FORM_ARRAY_PROJECTION_INDEX,
    MAX_FORM_NESTED_PROJECTION_NODES, MAX_FORM_PATH_DEPTH, NestedValue, build_nested_values,
    format_array_field_path, is_valid_field_path, parse_array_path, parse_field_path,
};
