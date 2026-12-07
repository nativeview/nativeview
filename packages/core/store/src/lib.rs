//! Data-oriented word-table `NodeStore`.
//!
//! - Every node is a bare [`NodeId`] with attached tables; no component kinds. Backends derive a
//!   native realizing slot (`primary_slot`) from the attached tables via [`RealizationOrder`].
//! - Tables are `#[derive(NvTable)]` structs: fixed rows of `<= 32` `u32` words (dense or paged
//!   sparse), strings in one [`StrArena`], children in one flat [`SpanPool`], blobs in the
//!   refcounted, deduplicated [`ResourceStore`].
//! - Writes go through a [`Transaction`] (branchless word write + dirty mask + first-dirty append);
//!   [`Transaction::commit_into`] yields a reusable [`ChangeSet`] that in-process backends consume
//!   with `&NodeStore` (zero copies, zero encoding). Across process / `dlopen` / network
//!   boundaries [`wire`] encodes the same `ChangeSet` as table-major `NV02` and applies it to a
//!   replica store.

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

extern crate self as nativeview_store;

/// Maximum tree depth any walk over a `NodeStore` (ancestor chains, DFS, layout, hit-testing,
/// semantics, publication) descends before truncating; guards corrupt cyclic parent pointers.
pub const MAX_TREE_DEPTH: usize = 512;

mod ascii;
mod changes;
mod column;
mod commit;
pub mod events;
mod id;
mod inherited;
pub mod lru;
mod node;
mod resource;
mod row;
mod slot_table;
mod span_pool;
mod store;
mod table;
mod tx;
mod value;
pub mod wire;

pub use ascii::strip_prefix_ascii_ci;
pub use changes::{ChangeSet, TableChanges};
pub use events::SurfaceEventTracker;
pub use id::{next_nonzero_u64, Idx, IndexVec, NodeId, NodeIndex, ResourceId, TableSet, TableSetIter};
pub use inherited::{InheritedTable, ResolvedRow};
pub use node::edit::{NodeMut, TempResources};
pub use node::read::NodeRef;
pub use nativeview_abi::{
    EventBatchBuf, EventEnum, EventFlags, EventId, EventSet, NvEvent, NvEventBatch, SurfaceId,
    TimestampUs, ValidatedEvent, ValidatedEvents,
};
pub use nativeview_abi::table::{
    effect, table_flags, FieldDesc, FieldKind, OptEncoding, Storage, TableDesc, TableKey,
    ValueSetDesc, Word,
};
pub use nativeview_abi_macros::{NvTable, ReprEnum, WordEnum};
pub use resource::{words_as_le_bytes, FlatResource, ResourceStore, MAX_RESOURCE_WORDS};
pub use resource::ingress::{
    padded_word_len, read_bytes_words, read_fixed_str_pack, read_fixed_str_pack_unchecked,
    read_str_words, read_str_words_unchecked, sort_dedup_str_pairs, validate_bytes_words,
    validate_fixed_str_pack, validate_str_pairs_words, validate_str_words, write_bytes_words,
    write_fixed_str_pack, write_str_pairs_words, write_str_words, PrevalidatedWords, StrPairsIter,
    ValidatedWords,
};
pub use row::{DirtyList, RowRef, RowWriter};
pub use slot_table::NodeSlotTable;
pub use row::patch::{
    prop_written, RowPatch, RowPatchView, TableOpsIter, TableOpsView, WordMask, WordOp, WordOpKind,
    WordOpsIter, MAX_PATCH_TABLES, WORD_OP_RESOURCE, WORD_OP_SCALAR,
};
pub use span_pool::{class_cap, ChildSpan, Span, SpanPool, StrArena, StrSpan};
pub use node::row::{NodeRow, CONNECTED, INLINE, LIVE};
pub use store::NodeStore;
pub use store::types::{RealizationOrder, StoreStats, TableStorage};
pub use table::{
    desc, slot_of, tables_schema_hash, HasEvents, NvTable, Prop, RegistryError, Res, ResProp,
    ScalarField, Str, StrProp, TableField, TableSlot, TableValue, MAX_STATIC_TABLE_SLOTS,
};
pub use tx::{Transaction, TxCore};
pub use value::{ContainerUnit, GridLine, Length, OptWord, Rgba, WordValue};

#[doc(hidden)]
pub mod __private {
    pub use crate::table::register_static;
    pub use crate::value::{
        bitflags_width, opt_bool_to_word, opt_i16_to_word, opt_i8_to_word, opt_node_to_word,
        opt_nz_u16_to_word, opt_nz_u32_to_word, opt_nz_u8_to_word, opt_surf_to_word,
        opt_u16_to_word, opt_u8_to_word,
    };
    pub use nativeview_abi::define_bitflags;
    pub use nativeview_abi::table::{
        compute_table_schema_hash, finalize_table_flags, pack_table, trim_bytes, trim_words,
        FieldDesc, FieldKind, OptEncoding, PackInput, PackKind, PackLayout, Storage, TableDesc,
        ValueSetDesc, NO_VAL_WORD,
    };
    pub use nativeview_hash::{const_id, Key64};
}

#[cfg(test)]
mod tests;
