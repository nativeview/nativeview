//! Data-oriented word-table scene graph ([`NodeStore`]), transactional diffs ([`ChangeSet`]),
//! flat deduplicated blobs ([`ResourceStore`]), and the `NV02` table-major binary wire codec for
//! Native View Engine.
//!
//! ![NodeStore Data-Oriented Layout](https://nativeview.org/assets/docs/nodestore-layout.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-store` directly when defining custom `#[derive(NvTable)]`
//! capability tables, implementing layout/render backends that read `&NodeStore` + `&ChangeSet`
//! zero-copy, or streaming scene frames across process/network boundaries via [`wire`].
//!
//! ## Quick Start
//!
//! Define a typed word table, mutate nodes inside a [`Transaction`], commit into a reusable
//! [`ChangeSet`], and read back typed rows with zero heap allocations:
//!
//! ```rust
//! use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Rgba};
//!
//! #[derive(NvTable)]
//! #[nv_table(name = "docs.box_style", storage = "dense")]
//! struct BoxStyle {
//!     #[effect(paint)]
//!     fill: Rgba,
//!     #[effect(layout)]
//!     padding: f32,
//! }
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//!
//! let card = {
//!     let mut tx = store.tx();
//!     let card = tx.create();
//!     tx.append_child(NodeId::ROOT, card);
//!     tx.edit::<BoxStyle>(card)
//!         .fill(Rgba::rgb(30, 64, 175))
//!         .padding(12.0);
//!     tx.commit_into(&mut changes);
//!     card
//! };
//!
//! assert_eq!(changes.created, &[NodeId::ROOT, card]);
//! let row = store.row::<BoxStyle>(card);
//! assert_eq!(row.fill(), Rgba::rgb(30, 64, 175));
//! assert_eq!(row.padding(), 12.0);
//! ```
//!
//! ## Architecture & Key Types
//!
//! - [`NodeStore`] — Single owner of every 32-byte [`NodeRow`], dense/sparse word columns,
//!   contiguous child [`SpanPool`], UTF-8 [`StrArena`], and refcounted [`ResourceStore`].
//! - [`Transaction`] / [`TxCore`] / [`NodeMut`] — Branchless word writes, per-row dirty bitmasks,
//!   and effect accumulation committed into a reusable [`ChangeSet`].
//! - [`NvTable`] / [`Prop`] / [`StrProp`] / [`ResProp`] — Compile-time packed word schemas (`<= 32`
//!   `u32` words per row) with typed zero-copy [`RowRef`] readers and [`RowPatch`] overlays.
//! - [`FlatResource`] / [`ResourceStore`] — Refcounted, `xxh64`-deduplicated 4-byte-aligned word
//!   blobs with transitive child tracking and zero dynamic trait objects.
//! - [`wire`] — Closed, 4-byte-aligned `NV02` binary framing ([`wire::WireEncoder`] /
//!   [`wire::WireDecoder`]) for replicating committed frames across processes or networks.
//! - [`lru`] / [`NodeSlotTable`] — Zero-allocation intrusive LRU caches and generational node maps.
//! - [`events::SurfaceEventTracker`] — Incremental surface-level listener interest bitsets.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

extern crate self as nativeview_store;

/// Maximum tree depth any walk over a `NodeStore` (ancestor chains, DFS, layout, hit-testing,
/// semantics, publication) descends before truncating; guards corrupt cyclic parent pointers.
pub const MAX_TREE_DEPTH: usize = nativeview_abi::NV_MAX_TREE_DEPTH as usize;

mod ascii;
mod changes;
mod column;
mod commit;
pub mod events;
mod id;
mod inherited;
#[cfg(feature = "devtools")]
pub mod inspect;
pub mod lines;
pub mod lru;
mod node;
#[cfg(feature = "origins")]
pub mod origins;
#[cfg(feature = "origins")]
use nativeview_abi_macros::origins;
#[cfg(not(feature = "origins"))]
use nativeview_abi_macros::without_origins as origins;
mod resource;
mod row;
mod shared_slot_table;
mod slot_table;
mod span_pool;
mod store;
mod table;
mod tokens;
mod tx;
mod usage;
mod value;
pub mod wire;

pub use ascii::StackStr;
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
pub use resource::{
    words_as_le_bytes, FlatResource, FlatRuleList, FlatStrideList, ResourceStore, TextRes,
    TextResView, MAX_RESOURCE_WORDS, MAX_TEXT_RES_BYTES,
};
pub use resource::option_list::{
    OptionItem, OptionList, OptionListIter, OptionListKind, OptionListView, OptionRef,
    OPTION_FLAG_DISABLED,
};
pub use resource::ingress::{
    padded_word_len, read_bytes_words, read_fixed_str_pack, read_fixed_str_pack_unchecked,
    read_str_words, read_str_words_unchecked, sort_dedup_str_pairs, validate_bytes_words,
    validate_fixed_str_pack, validate_str_pairs_words, validate_str_words, write_bytes_words,
    write_fixed_str_pack, write_str_pairs_words, write_str_words, PrevalidatedWords, StrPairsIter,
    ValidatedWords,
};
pub use row::{DirtyList, RowRef, RowWriter};
pub use shared_slot_table::SharedNodeSlotTable;
pub use slot_table::NodeSlotTable;
pub use row::patch::{
    encode_table_header, prop_written, ConstPatchBuf, RowPatch, RowPatchView, TableOpsIter,
    TableOpsView, WordMask, WordOp, WordOpKind, WordOpsIter, MAX_CONST_PATCH_TABLES,
    MAX_PATCH_TABLES, WORD_OP_RESOURCE, WORD_OP_SCALAR, WORD_OP_SEMANTIC_COLOR,
};
pub use span_pool::{class_cap, ChildSpan, Span, SpanPool, StrArena, StrSpan};
pub use node::row::{NodeRow, CONNECTED, INLINE, LIVE};
pub use store::NodeStore;
pub use store::types::{RealizationOrder, StoreStats, TableStorage};
pub use table::{
    desc, slot_of, tables_schema_hash, try_desc, HasEvents, NvTable, Prop, RegistryError, Res, ResProp,
    ScalarField, Str, StrProp, TableField, TableSlot, TableValue, MAX_STATIC_TABLE_SLOTS,
};
pub use nativeview_abi::{impl_variant_cases, CssPropertySyntax, VariantCases};
pub use tokens::{
    sanitize_css_property_initial, sanitize_css_property_name, sanitize_theme_attr_id,
    CssPropertyRecord, SemanticColorBindings, SemanticColorSlot, TokenPalette, TokenPaletteId,
    TokenTable, MAX_CSS_PROPERTY_INITIAL_LEN, MAX_CSS_PROPERTY_NAME_LEN, MAX_THEME_ATTR_ID_LEN,
    SEMANTIC_COLOR_COUNT,
};
pub use tx::{Transaction, TxCore};
pub use usage::{
    UsageWitness, ALWAYS_USED_WITNESS, CONST_PATCH_WITNESS, TOKEN_PALETTE_WITNESS,
    WIRE_DECODER_WITNESS,
};
pub use value::{ContainerUnit, GridLine, Length, OptWord, Rgba, ViewportUnit, WordValue};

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
