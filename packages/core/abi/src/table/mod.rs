//! Word-table schema ABI shared by the Rust `NodeStore`, the `NV02` wire and every foreign host.
//!
//! A table is a fixed row of `<= 32` little-endian `u32` words per node. Every word belongs to
//! exactly one effect class so a write marks precisely the pipeline stages it invalidates. Hosts
//! bind a [`TableKey`] once and read rows zero-copy through [`NvTableView`] using generated
//! word offsets.

mod pack;

use nativeview_abi_macros::NvAbi;
use nativeview_hash::{Key64, Xxh64Hasher};

pub use pack::{
    PackInput, PackKind, PackLayout, finalize_table_flags, pack_table, trim_bytes, trim_words,
};

/// One row word.
pub type Word = u32;

/// Maximum words per table row (the per-row dirty mask is one `u32`).
pub const MAX_TABLE_WORDS: usize = 32;

/// Maximum number of table slots per process (`NodeRow::tables` is a `u128`).
pub const MAX_TABLE_SLOTS: usize = 128;

nativeview_abi_macros::abi_consts! {
    pub(crate) const TABLE_ABI_CONSTS;

    /// `NvNodeRow::primary_slot` sentinel: a plain container with no realizing table. Any value in
    /// `0..MAX_TABLE_SLOTS` is a `TableSlot` index into `NvSceneView::tables`.
    #[nativeview_abi(hex)]
    pub const NV_PRIMARY_SLOT_NONE: u8 = 0xFF;

    /// `log2` of the node indices one [`NvTableView::row_index_pages`] page covers.
    pub const NV_ROW_INDEX_PAGE_BITS: u32 = 8;
    /// Entries per [`NvTableView::row_index_pages`] page.
    pub const NV_ROW_INDEX_PAGE_LEN: u32 = 1 << NV_ROW_INDEX_PAGE_BITS;
    /// [`NvTableView::row_index_dir`] entry of a node-index range that has no page.
    #[nativeview_abi(hex)]
    pub const NV_ROW_INDEX_NO_PAGE: u32 = u32::MAX;

    /// Primary 2-bit tag mask in a packed `Length` word (`00` points, `01` percent, `10` ext, `11` niche).
    pub const NV_LENGTH_TAG_MASK: u32 = 0x03;
    /// Primary `Length` tag: logical points (`px`).
    pub const NV_LENGTH_TAG_POINTS: u32 = 0x00;
    /// Primary `Length` tag: percentage (`%`).
    pub const NV_LENGTH_TAG_PERCENT: u32 = 0x01;
    /// Primary `Length` tag: extended sub-tagged unit (`auto`, `cqw`–`cqb`, viewport, intrinsic, `calc`).
    pub const NV_LENGTH_TAG_EXT: u32 = 0x02;
    /// 6-bit extended sub-tag mask when `(word & NV_LENGTH_TAG_MASK) == NV_LENGTH_TAG_EXT`.
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_MASK: u32 = 0x3F;
    /// Extended `Length` sub-tag: `auto`.
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_AUTO: u32 = 0x02;
    /// Extended `Length` sub-tag: `cqw` (1% of query container width).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_CQW: u32 = 0x06;
    /// Extended `Length` sub-tag: `cqh` (1% of query container height).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_CQH: u32 = 0x0A;
    /// Extended `Length` sub-tag: `cqi` (1% of query container inline size).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_CQI: u32 = 0x0E;
    /// Extended `Length` sub-tag: `cqb` (1% of query container block size).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_CQB: u32 = 0x12;
    /// Extended `Length` sub-tag: `vw` (1% of viewport width).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_VW: u32 = 0x16;
    /// Extended `Length` sub-tag: `vh` (1% of viewport height).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_VH: u32 = 0x1A;
    /// Extended `Length` sub-tag: `dvh` (1% of dynamic viewport height).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_DVH: u32 = 0x1E;
    /// Extended `Length` sub-tag: `svh` (1% of small viewport height).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_SVH: u32 = 0x22;
    /// Extended `Length` sub-tag: `lvh` (1% of large viewport height).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_LVH: u32 = 0x26;
    /// Extended `Length` sub-tag: `vmin` (1% of `min(vw, vh)`).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_VMIN: u32 = 0x2A;
    /// Extended `Length` sub-tag: `vmax` (1% of `max(vw, vh)`).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_VMAX: u32 = 0x2E;
    /// Extended `Length` sub-tag: `min-content` intrinsic sizing keyword.
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_MIN_CONTENT: u32 = 0x32;
    /// Extended `Length` sub-tag: `max-content` intrinsic sizing keyword.
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_MAX_CONTENT: u32 = 0x36;
    /// Extended `Length` sub-tag: `fit-content` (`0.0` = unconstrained, `> 0.0` = px limit).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_FIT_CONTENT: u32 = 0x3A;
    /// Extended `Length` sub-tag: `calc()` expression slot (`u16` key in upper 16 bits → `Layout::calc_exprs`).
    #[nativeview_abi(hex)]
    pub const NV_LENGTH_EXT_CALC: u32 = 0x3E;
}

nativeview_abi_macros::abi_aliases! {
    pub(crate) const TABLE_ABI_ALIASES;

    /// Stable 64-bit identity of a table: `xxh64(name)` baked at compile time.
    #[nativeview_abi(name = "NvTableKey", target = "u64")]
    pub type TableKey = Key64;
}

/// Pipeline stages a word invalidates.
pub mod effect {
    /// Box geometry inputs (Flexbox / Grid / position).
    pub const LAYOUT: u8 = 1 << 0;
    /// Intrinsic content size inputs (text, image natural size).
    pub const MEASURE: u8 = 1 << 1;
    /// Display-list / paint inputs.
    pub const PAINT: u8 = 1 << 2;
    /// Compositor-only inputs (opacity, transform) — no relayout, no repaint.
    pub const COMPOSITE: u8 = 1 << 3;
    /// Accessibility tree / semantic attributes.
    pub const SEMANTICS: u8 = 1 << 4;
    /// Native host class / DOM tag selection.
    pub const REALIZE: u8 = 1 << 5;
    /// Event subscription / interaction routing.
    pub const EVENTS: u8 = 1 << 6;
    /// Bitwise union of all seven effect flags (`0x7F`).
    pub const ALL: u8 = 0x7F;
}

/// Table storage strategy.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Storage {
    /// Row `i` lives at node index `i` (tables present on most nodes).
    Dense = 0,
    /// Packed rows + owner list, node → row via a paged index (rare tables).
    Sparse = 1,
}

/// `DeclareTables` flags.
pub mod table_flags {
    /// Table is owned by a host / out-of-tree module unknown to the core: pass through untouched.
    pub const HOST_SLOT: u16 = 1 << 0;
    /// Publish rows through `NvSceneView::tables`.
    pub const PUBLISH_TO_SCENE: u16 = 1 << 1;
    /// Any change to the table invalidates layout.
    pub const AFFECTS_LAYOUT: u16 = 1 << 2;
    /// Word 0 is the hidden `__explicit: u32` bitmask (`#[nv_table(inherited)]`).
    pub const INHERITED: u16 = 1 << 3;
    /// Word 0 is the `EventSet<E>` subscription bitmask (`#[nv_table(events = E)]`).
    pub const HAS_EVENTS: u16 = 1 << 4;
    /// Presence of this table on a box establishes a CSS stacking context (e.g. `nv.blur_surface`).
    pub const STACKING_CONTEXT: u16 = 1 << 5;
    /// Table establishes an inline formatting context for its descendants (e.g. `nv.text`):
    /// children of a live node carrying this table (and no [`NO_INLINE_CONTEXT`] table) receive
    /// `NV_NODE_ROW_FLAG_INLINE`.
    pub const INLINE_CONTEXT: u16 = 1 << 6;
    /// Replaced/non-paragraph host table (e.g. replaced media or control tables): prevents the node
    /// from establishing an inline formatting context even when `nv.text` is also attached.
    pub const NO_INLINE_CONTEXT: u16 = 1 << 7;
    /// Table renders text styled by ancestor `nv.typography` inheritance, so ancestor typography
    /// changes dirty nodes carrying this table in `NvSceneView::dirty_indices`.
    pub const INHERITS_TYPOGRAPHY: u16 = 1 << 8;
    /// A node carrying this table leaves every ancestor inline formatting context: it never gets
    /// `NV_NODE_ROW_FLAG_INLINE`, paragraph compilation skips its subtree, and it lays out as a
    /// box (e.g. a top-layer `nv.overlay` root anchored to a link run inside a paragraph).
    pub const OUT_OF_FLOW: u16 = 1 << 9;
}

/// Sentinel `FieldDesc::val_word` / `TableDesc::events_word` meaning "not applicable".
pub const NO_VAL_WORD: u8 = u8::MAX;

/// How a field's bits are interpreted (drives codegen getters and wire string/resource handling).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FieldKind {
    /// Unsigned 32-bit integer (`u32`).
    U32 = 0,
    /// Signed 32-bit integer (`i32`).
    I32 = 1,
    /// 32-bit IEEE 754 floating-point number (`f32`).
    F32 = 2,
    /// 1-bit boolean flag (`bool`).
    Bool = 3,
    /// Small enum / integer packed in `bits`.
    Enum = 4,
    /// Packed `RGBA8888` (`r | g<<8 | b<<16 | a<<24`).
    Color = 5,
    /// Tagged length (`Auto` / points / percent) — see `nativeview_store::Length`.
    Length = 6,
    /// Two words `{ offset, len }` into the text slab.
    Str = 7,
    /// `ResourceId` into the resource store.
    Resource = 8,
    /// Node reference (`NodeId` raw value, `0` = none).
    Node = 9,
    /// Two-word unsigned 64-bit integer (`lo`, `hi`).
    U64 = 10,
    /// Two-word signed 64-bit integer (`lo`, `hi`).
    I64 = 11,
    /// Two-word 64-bit float (`lo`, `hi`).
    F64 = 12,
    /// Packed 16-bit CSS Grid line placement (`Auto`, `Line(i16)`, `Span(u16)`).
    GridLine = 13,
}

impl FieldKind {
    /// The kind in words, for messages and as the base of the names of generated readers.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bool => "bool",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::F32 => "f32",
            Self::U64 => "u64",
            Self::I64 => "i64",
            Self::F64 => "f64",
            Self::Color => "color",
            Self::Length => "length",
            Self::GridLine => "grid_line",
            Self::Enum => "enum",
            Self::Str => "string",
            Self::Node => "node_id",
            Self::Resource => "resource",
        }
    }
}

/// Optionality and wire-bit encoding strategy for a [`FieldDesc`].
///
/// Included in [`compute_table_schema_hash`] so `T` and `Option<T>` never collide even when
/// niche encoding keeps their bit widths equal (e.g. `Length`, `GridLine`, 3-variant `WordEnum`).
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OptEncoding {
    /// Non-optional field (required value, `Str`, or `Res<R>`).
    Required = 0,
    /// Optional handle using zero as the `None` niche (`Option<NodeId>`, `Option<SurfaceId>`).
    ZeroNiche = 1,
    /// Optional sub-word integer/bitflags with presence bit at bit 0 and payload in bits `1..`.
    Bit0Present = 2,
    /// Optional `bool` or `WordEnum` where `0 = None` and `discriminant + 1 = Some(v)`.
    PlusOne = 3,
    /// Optional tagged value (`Length`, `GridLine`) XORed with its unused tag niche so `0 = None`.
    TagXor = 4,
    /// Wide optional (`Option<f32|u32|i32|Rgba>`): 1-bit presence flag in `word` + full `val_word`.
    WideBit = 5,
}

/// Named values a field holds: the variants of a `word_enum!` or the bits of a flag set. Host
/// mirrors emit one `NV_<NAME>_<VALUE>` constant each, so foreign code never hand-copies them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueSetDesc {
    /// Rust type / set name (`AriaRole`, `TextDecoration`).
    pub name: &'static str,
    /// `true` for a bit-flag set (values combine with `|`), `false` for enum variants (exactly
    /// one value at a time). Hosts mirror flags as namespaced masks and variants as enums.
    pub flags: bool,
    /// `(variant, value)` pairs in declaration order.
    pub values: &'static [(&'static str, u32)],
}

/// One field of a table row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldDesc {
    /// Rust/ABI field name.
    pub name: &'static str,
    /// Wire and codegen interpretation of the field's bits.
    pub kind: FieldKind,
    /// Optionality & bit-encoding strategy (`Required` for non-optional fields).
    pub opt_encoding: OptEncoding,
    /// First word (for wide `Option<T>`, the word holding the 1-bit presence flag).
    pub word: u8,
    /// Bit offset inside `word` (`0` for whole-word fields).
    pub shift: u8,
    /// Bit width inside `word` (`32` for whole-word fields; `64` for `Str`/64-bit; `1` for wide `Option<T>` presence bit).
    pub bits: u8,
    /// Effect class of the field's words.
    pub effects: u8,
    /// Value word for wide `Option<T>` fields (`NO_VAL_WORD` for all other fields).
    pub val_word: u8,
    /// True when marked `#[no_inherit]` on an inherited table (explicitly tracked, never inherited).
    pub no_inherit: bool,
    /// Named values (enum variants / flag bits); not part of the schema hash.
    pub values: Option<&'static ValueSetDesc>,
}

impl FieldDesc {
    /// Placeholder descriptor used to initialize fixed-size `const` arrays inside [`pack_table`].
    pub const EMPTY: Self = Self {
        name: "",
        kind: FieldKind::U32,
        opt_encoding: OptEncoding::Required,
        word: 0,
        shift: 0,
        bits: 0,
        effects: 0,
        val_word: NO_VAL_WORD,
        no_inherit: false,
        values: None,
    };
}

/// Compile-time description of a table, emitted by `#[derive(NvTable)]`.
#[derive(Debug, Clone, Copy)]
pub struct TableDesc {
    /// Stable 64-bit table identity (`Key64::of(name)`).
    pub key: TableKey,
    /// Canonical dotted table name (e.g. `"nv.layout"`).
    pub name: &'static str,
    /// `xxh64` over the canonical field layout; a mismatch across a boundary is a hard error.
    pub schema_hash: u64,
    /// Row storage layout (`Dense` vs `Sparse`).
    pub storage: Storage,
    /// Bitwise OR of [`table_flags`] flags.
    pub flags: u16,
    /// Declarative realization priority (`0` = non-realizing / modifier table; `1..=255` = realizing
    /// component priority where higher wins and ties break deterministically by `TableKey`).
    pub realization_priority: u8,
    /// Implicit accessibility role for semantic inspection, encoded as an AriaRole word.
    /// This process-local metadata does not change the row layout or wire contract.
    pub semantic_role: Option<Word>,
    /// Default row word values (`len == word_effects.len()`).
    pub defaults: &'static [Word],
    /// Effect class per word (`len == defaults.len()`).
    pub word_effects: &'static [u8],
    /// Bit `i` set: word `i` is the offset word of a two-word string reference.
    pub str_words: u32,
    /// Bit `i` set: word `i` holds a `ResourceId`.
    pub resource_words: u32,
    /// Word holding the `EventSet` subscription mask (`NO_VAL_WORD` if none).
    pub events_word: u8,
    /// Listener bits of that `EventSet<E>` (`EventEnum::EVENT_SET`: `<E>Set`, one
    /// `(variant, 1 << id)` flag per event), mirrored to hosts; `None` without `events`.
    pub events: Option<&'static ValueSetDesc>,
    /// True when word 0 is the hidden `__explicit: u32` bitmask for `#[nv_table(inherited)]`.
    pub inherited: bool,
    /// Ordered field metadata descriptors for codegen and reflection.
    pub fields: &'static [FieldDesc],
    /// `(word_index, FlatResource::KIND)` pairs for every `Res<R>` field in this table.
    pub resource_kinds: &'static [(u8, Key64)],
}

impl TableDesc {
    /// Returns the number of 32-bit words per row in this table.
    #[inline]
    pub const fn words(&self) -> usize {
        self.defaults.len()
    }

    /// Returns the expected `FlatResource::KIND` for resource `word`, if declared on this table.
    #[inline]
    pub const fn resource_kind(&self, word: usize) -> Option<Key64> {
        let mut i = 0;
        while i < self.resource_kinds.len() {
            if self.resource_kinds[i].0 as usize == word {
                return Some(self.resource_kinds[i].1);
            }
            i += 1;
        }
        None
    }

    /// Union of all word effects.
    pub const fn effects(&self) -> u8 {
        let mut acc = 0;
        let mut i = 0;
        while i < self.word_effects.len() {
            acc |= self.word_effects[i];
            i += 1;
        }
        acc
    }
}

/// Computes the canonical compile-time XXH64 `schema_hash` of a word table from its
/// canonical layout, storage, flags, default words, word effects, string/resource masks,
/// events/inheritance metadata, per-field `FieldKind`/offsets, and `resource_kinds` in
/// deterministic ascending word order (independent of Rust spelling).
#[allow(clippy::too_many_arguments)]
pub const fn compute_table_schema_hash(
    name: &str,
    storage: Storage,
    flags: u16,
    realization_priority: u8,
    defaults: &[Word],
    word_effects: &[u8],
    str_words: u32,
    resource_words: u32,
    events_word: u8,
    inherited: bool,
    fields: &[FieldDesc],
    resource_kinds: &[(u8, Key64)],
) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    h.update(b"NV_TABLE_V7;");
    h.update(name.as_bytes());
    let [flags_lo, flags_hi] = flags.to_le_bytes();
    h.update(&[
        0xFF,
        storage as u8,
        flags_lo,
        flags_hi,
        realization_priority,
        events_word,
        inherited as u8,
    ]);
    h.update_u64(defaults.len() as u64);
    let mut i = 0;
    while i < defaults.len() {
        h.update(&defaults[i].to_le_bytes());
        i += 1;
    }
    h.update(word_effects);
    h.update(&str_words.to_le_bytes());
    h.update(&resource_words.to_le_bytes());
    h.update_u64(fields.len() as u64);
    let mut j = 0;
    while j < fields.len() {
        let f = &fields[j];
        h.update(f.name.as_bytes());
        h.update(&[
            0xFF,
            f.kind as u8,
            f.opt_encoding as u8,
            f.word,
            f.shift,
            f.bits,
            f.effects,
            f.val_word,
            f.no_inherit as u8,
        ]);
        j += 1;
    }
    // Hash `(word, FlatResource::KIND)` pairs in deterministic ascending `word` order.
    h.update_u64(resource_kinds.len() as u64);
    if !resource_kinds.is_empty() {
        let mut w = 0u16;
        while w < 256 {
            let mut k = 0usize;
            while k < resource_kinds.len() {
                if resource_kinds[k].0 as u16 == w {
                    h.update(&[resource_kinds[k].0]);
                    h.update_u64(resource_kinds[k].1.0);
                }
                k += 1;
            }
            w += 1;
        }
    }
    h.digest()
}

/// Zero-copy view of one table published in `NvSceneView::tables`.
///
/// Dense tables: `owners` is null and row `i` belongs to node index `i` (`rows` spans the store's
/// node capacity). Sparse tables: `rows[r]` belongs to `owners[r]` (raw `NodeId`), and the store's
/// own paged node-index → row index is published alongside, so a host resolves a node's row in
/// O(1) without building an owner map: node index `n` lives in page
/// `p = row_index_dir[n >> NV_ROW_INDEX_PAGE_BITS]` (absent when `n`'s directory slot is out of
/// range or `NV_ROW_INDEX_NO_PAGE`), whose entry `row_index_pages[p * NV_ROW_INDEX_PAGE_LEN +
/// (n & (NV_ROW_INDEX_PAGE_LEN - 1))]` is `row + 1` (`0` = no row).
#[repr(C)]
#[derive(Debug, Clone, Copy, NvAbi)]
#[nativeview_abi(size_64 = 88)]
pub struct NvTableView {
    /// Low 32 bits of the `TableKey`.
    #[nativeview_abi(offset = 0)]
    pub key_lo: u32,
    /// High 32 bits of the `TableKey`.
    #[nativeview_abi(offset = 4)]
    pub key_hi: u32,
    /// Process-local slot (bit index in `NodeRow::tables`).
    #[nativeview_abi(offset = 8)]
    pub slot: u32,
    /// Words per row.
    #[nativeview_abi(offset = 12)]
    pub words: u32,
    /// Number of rows reachable through `rows`.
    #[nativeview_abi(offset = 16)]
    pub row_count: u32,
    /// Number of entries in `dirty_owners`.
    #[nativeview_abi(offset = 20)]
    pub dirty_count: u32,
    /// Number of entries in `detached_owners`.
    #[nativeview_abi(offset = 24)]
    pub detached_count: u32,
    /// Entries in `row_index_dir` (sparse tables; `0` for dense tables).
    #[nativeview_abi(offset = 28)]
    pub row_index_dir_len: u32,
    /// Pages of `NV_ROW_INDEX_PAGE_LEN` entries in `row_index_pages` (sparse tables).
    #[nativeview_abi(offset = 32)]
    pub row_index_page_count: u32,
    /// Explicit padding aligning pointer fields to 8 bytes on 64-bit targets (`0`).
    #[nativeview_abi(offset = 36)]
    pub _pad0: u32,
    /// `row_count * words` row words.
    pub rows: *const u32,
    /// Raw `NodeId` owner per row (sparse tables) or null (dense tables).
    pub owners: *const crate::NodeId,
    /// Generation-checked live `NodeId` owners whose row changed this frame (excludes swap-remove
    /// relocations).
    pub dirty_owners: *const crate::NodeId,
    /// Generation-checked live `NodeId` owners that detached this table this frame (and no longer
    /// carry it at frame end). Idempotent teardown signal: consumers must treat detaching an owner
    /// not currently mounted as a no-op (a same-frame attach+detach on an existing node may emit an
    /// entry on a direct `NodeStore` or merged `ChangeSet`, while an `NV02` replica that never saw
    /// the transient attach suppresses it).
    pub detached_owners: *const crate::NodeId,
    /// Sparse tables: page of each `NV_ROW_INDEX_PAGE_LEN` node indices, or
    /// `NV_ROW_INDEX_NO_PAGE`. Null for dense tables (row = node index).
    pub row_index_dir: *const u32,
    /// Sparse tables: `row_index_page_count * NV_ROW_INDEX_PAGE_LEN` entries of `row + 1`
    /// (`0` = no row), addressed through `row_index_dir`. Null for dense tables.
    pub row_index_pages: *const u32,
}
