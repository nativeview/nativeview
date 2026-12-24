//! `NvTable` trait (implemented by `#[derive(NvTable)]`), typed property handles, and the
//! process-global table slot registry.

mod field;
#[cfg(test)]
mod packing_tests;
#[cfg(test)]
mod value_tests;
#[cfg(test)]
mod wire_tests;

use std::sync::atomic::{AtomicPtr, AtomicU32, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use nativeview_abi::table::{table_flags, Storage, TableDesc, TableKey, Word, MAX_TABLE_SLOTS};

use crate::row::{RowRef, RowWriter};

pub use field::{Prop, Res, ResProp, ScalarField, Str, StrProp, TableField};

/// Maximum number of compiled static table slots (`0..MAX_STATIC_TABLE_SLOTS`).
/// Wire-declared dynamic tables occupy the disjoint upper range
/// `MAX_STATIC_TABLE_SLOTS..MAX_TABLE_SLOTS` so static and dynamic slots can never collide.
pub const MAX_STATIC_TABLE_SLOTS: usize = 96;

/// Process-local table slot (bit index into `NodeRow::tables`).
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TableSlot(pub u8);

impl TableSlot {
    /// Sentinel slot meaning plain container with no realizing table (`NV_PRIMARY_SLOT_NONE`).
    pub const NONE: Self = Self(nativeview_abi::NV_PRIMARY_SLOT_NONE);

    /// Returns `true` if this slot is [`Self::NONE`] (plain container).
    #[inline(always)]
    pub const fn is_none(self) -> bool {
        self.0 == nativeview_abi::NV_PRIMARY_SLOT_NONE
    }

    /// Returns the single-bit `u128` mask (`1 << self.0`) for [`crate::TableSet`], or `0` if out of range.
    #[inline(always)]
    pub const fn bit(self) -> u128 {
        if self.0 >= MAX_TABLE_SLOTS as u8 {
            0
        } else {
            1u128 << self.0
        }
    }
}

/// A word table. Implemented by `#[derive(NvTable)]`; the struct itself is the schema.
///
/// # Safety
///
/// Implementors must guarantee that:
/// - [`Self::DESC`] satisfies table descriptor invariants (`str_words`, `resource_words`,
///   `defaults`, and `word_effects` are mutually consistent and string/resource defaults are zero).
/// - [`Self::from_row_ref`] and [`Self::from_row_writer`] only read/write word indices matching
///   the declared field kinds in [`Self::DESC`].
/// - [`Self::slot`] returns the static slot (`< MAX_STATIC_TABLE_SLOTS`) registered for
///   [`Self::DESC`].
pub unsafe trait NvTable: 'static {
    /// Compile-time table schema descriptor (key, word layout, defaults, field metadata).
    const DESC: TableDesc;
    /// Zero-copy typed row reader tied to the borrowing `NodeStore`'s lifetime.
    type Ref<'a>: Copy;
    /// Fluent typed row writer.
    type Mut<'a>;

    /// Sealed row-reader constructor used by `NodeStore`/`NodeRef`.
    #[doc(hidden)]
    fn from_row_ref<'a>(row: RowRef<'a>) -> Self::Ref<'a>;

    /// Sealed row-writer constructor used by `Transaction`/`NodeMut`.
    #[doc(hidden)]
    fn from_row_writer<'a>(writer: RowWriter<'a>) -> Self::Mut<'a>;

    /// Process-local slot, registered on first use.
    fn slot() -> TableSlot;

    /// Per-table 1-byte link-time write witness (overridden by `#[derive(NvTable)]`).
    #[doc(hidden)]
    const WRITE_WITNESS: &'static crate::UsageWitness = &crate::ALWAYS_USED_WITNESS;

    /// Marks this table as written by a typed writer in the current binary.
    #[doc(hidden)]
    #[inline(always)]
    fn mark_written() {
        Self::WRITE_WITNESS.mark();
    }

    /// Returns `true` if any typed writer for this table (or wire decoding) has executed.
    ///
    /// Under LTO, folds to constant `false` when no writer for `Self` is reachable.
    #[doc(hidden)]
    #[inline(always)]
    fn was_written() -> bool {
        Self::WRITE_WITNESS.is_used() || crate::WIRE_DECODER_WITNESS.is_used()
    }
}

/// Owned value snapshot of one table row: the `<Table>Value` type `#[derive(NvTable)]` emits for
/// every table (`Str` → `String`, `Res<R>` → `Option<R>`, inherited fields → `Option<_>`).
///
/// Lets value-keyed writers (`nativeview_view::table_value`) stay generic over tables.
pub trait TableValue: Default {
    /// The table this value writes.
    type Table: NvTable;

    /// Writes every field onto `node`'s [`Self::Table`] row inside `tx`.
    fn write(&self, tx: &mut crate::Transaction<'_>, node: crate::NodeId);
}

/// Marker and typed listener-mask handle for tables declared with `#[nv_table(events = E)]`.
///
/// # Safety
///
/// Implementors must guarantee that:
/// - `(Self::DESC.flags & table_flags::HAS_EVENTS) != 0`,
/// - `Self::DESC.events_word == 0` and `(Self::DESC.str_words | Self::DESC.resource_words) & 1 == 0`,
/// - `Self::DESC.defaults[0] == 0`, and
/// - [`Self::LISTENERS`] addresses word `0` with full 32-bit mask `u32::MAX`.
pub unsafe trait HasEvents: NvTable + Sized {
    /// Table-scoped event enum identifying listeners in [`Self::LISTENERS`].
    type Event: nativeview_abi::EventEnum;
    /// Typed property handle to word `0`, storing the node's [`nativeview_abi::EventSet`] bitmask.
    const LISTENERS: Prop<Self, nativeview_abi::EventSet<Self::Event>>;

    /// Records fine-grained link-time event-category witnesses for `set` (default no-op).
    #[doc(hidden)]
    #[inline(always)]
    fn mark_events(_set: nativeview_abi::EventSet<Self::Event>) {}
}

/// Owned descriptor for a runtime/wire-declared dynamic table scoped to a single
/// [`crate::wire::WireDecoder`] / [`crate::NodeStore`] (never leaked into global `REGISTRY`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OwnedTableDesc {
    pub(crate) key: TableKey,
    pub(crate) name: Box<str>,
    pub(crate) schema_hash: u64,
    pub(crate) storage: Storage,
    pub(crate) flags: u16,
    pub(crate) realization_priority: u8,
    pub(crate) defaults: Box<[Word]>,
    pub(crate) word_effects: Box<[u8]>,
    pub(crate) str_words: u32,
    pub(crate) resource_words: u32,
}

/// Borrowed descriptor schema fields compared for full wire/registry equality.
pub(crate) struct TableDescSpec<'a> {
    pub(crate) schema_hash: u64,
    pub(crate) storage: Storage,
    pub(crate) flags: u16,
    pub(crate) realization_priority: u8,
    pub(crate) defaults: &'a [Word],
    pub(crate) word_effects: &'a [u8],
    pub(crate) str_words: u32,
    pub(crate) resource_words: u32,
    /// Resource kind bindings for static descriptors (`None` on wire `DeclareTables`, which
    /// validates `resource_kinds` via `schema_hash`).
    pub(crate) resource_kinds: Option<&'a [(u8, nativeview_abi::Key64)]>,
}

impl OwnedTableDesc {
    #[inline(always)]
    pub(crate) fn effects(&self) -> u8 {
        self.word_effects.iter().fold(0, |a, &e| a | e)
    }

    pub(crate) fn matches_spec(&self, spec: &TableDescSpec<'_>) -> bool {
        self.schema_hash == spec.schema_hash
            && self.storage == spec.storage
            && (self.flags & !table_flags::HOST_SLOT) == (spec.flags & !table_flags::HOST_SLOT)
            && self.realization_priority == spec.realization_priority
            && self.defaults.as_ref() == spec.defaults
            && self.word_effects.as_ref() == spec.word_effects
            && self.str_words == spec.str_words
            && self.resource_words == spec.resource_words
    }
}

/// Descriptor backing one [`crate::column::Column`]: compiled static `&'static TableDesc` or
/// session-scoped `Arc<OwnedTableDesc>` from wire `DeclareTables` (freed on store/decoder drop).
#[derive(Debug, Clone)]
pub(crate) enum TableMeta {
    Static(&'static TableDesc),
    Dynamic(Arc<OwnedTableDesc>),
}

impl TableMeta {
    #[inline(always)]
    pub(crate) fn key(&self) -> TableKey {
        match self {
            Self::Static(d) => d.key,
            Self::Dynamic(d) => d.key,
        }
    }

    #[inline(always)]
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Static(d) => d.name,
            Self::Dynamic(d) => &d.name,
        }
    }

    #[inline(always)]
    pub(crate) fn schema_hash(&self) -> u64 {
        match self {
            Self::Static(d) => d.schema_hash,
            Self::Dynamic(d) => d.schema_hash,
        }
    }

    #[inline(always)]
    pub(crate) fn storage(&self) -> Storage {
        match self {
            Self::Static(d) => d.storage,
            Self::Dynamic(d) => d.storage,
        }
    }

    #[inline(always)]
    pub(crate) fn flags(&self) -> u16 {
        match self {
            Self::Static(d) => d.flags,
            Self::Dynamic(d) => d.flags,
        }
    }

    #[inline(always)]
    pub(crate) fn realization_priority(&self) -> u8 {
        match self {
            Self::Static(d) => d.realization_priority,
            Self::Dynamic(d) => d.realization_priority,
        }
    }

    #[inline(always)]
    pub(crate) fn words(&self) -> usize {
        self.defaults().len()
    }

    #[inline(always)]
    pub(crate) fn defaults(&self) -> &[Word] {
        match self {
            Self::Static(d) => d.defaults,
            Self::Dynamic(d) => &d.defaults,
        }
    }

    #[inline(always)]
    pub(crate) fn word_effects(&self) -> &[u8] {
        match self {
            Self::Static(d) => d.word_effects,
            Self::Dynamic(d) => &d.word_effects,
        }
    }

    #[inline(always)]
    pub(crate) fn str_words(&self) -> u32 {
        match self {
            Self::Static(d) => d.str_words,
            Self::Dynamic(d) => d.str_words,
        }
    }

    #[inline(always)]
    pub(crate) fn resource_words(&self) -> u32 {
        match self {
            Self::Static(d) => d.resource_words,
            Self::Dynamic(d) => d.resource_words,
        }
    }

    #[inline(always)]
    pub(crate) fn resource_kind(&self, word: usize) -> Option<nativeview_abi::Key64> {
        match self {
            Self::Static(d) => d.resource_kind(word),
            Self::Dynamic(_) => None,
        }
    }

    #[inline(always)]
    pub(crate) fn effects(&self) -> u8 {
        match self {
            Self::Static(d) => d.effects(),
            Self::Dynamic(d) => d.effects(),
        }
    }

    #[inline(always)]
    pub(crate) fn inherited(&self) -> bool {
        match self {
            Self::Static(d) => d.inherited,
            Self::Dynamic(d) => (d.flags & table_flags::INHERITED) != 0,
        }
    }

    #[inline(always)]
    pub(crate) fn events_word(&self) -> u8 {
        match self {
            Self::Static(d) => d.events_word,
            Self::Dynamic(d) => {
                if (d.flags & table_flags::HAS_EVENTS) != 0 {
                    0
                } else {
                    nativeview_abi::table::NO_VAL_WORD
                }
            }
        }
    }

    #[inline(always)]
    pub(crate) fn as_static(&self) -> Option<&'static TableDesc> {
        match self {
            Self::Static(d) => Some(*d),
            Self::Dynamic(_) => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Process-global slot registry
// ---------------------------------------------------------------------------------------------

static REGISTRY: RwLock<Vec<&'static TableDesc>> = RwLock::new(Vec::new());

/// Error registering a table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryError {
    /// All `MAX_STATIC_TABLE_SLOTS` slots are taken.
    Full,
    /// A table with this key is registered with a different schema.
    SchemaMismatch {
        /// Human-readable table name of the conflicting registration.
        name: &'static str,
        /// Canonical 64-bit table key whose schema differed.
        key: TableKey,
    },
}

fn resource_kinds_match(a: &[(u8, nativeview_abi::Key64)], b: &[(u8, nativeview_abi::Key64)]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    if a == b {
        return true;
    }
    a.iter().all(|entry| {
        a.iter().filter(|x| *x == entry).count() == b.iter().filter(|x| *x == entry).count()
    })
}

pub(crate) fn static_desc_matches(existing: &TableDesc, spec: &TableDescSpec<'_>) -> bool {
    let resource_kinds_ok = spec
        .resource_kinds
        .is_none_or(|rk| resource_kinds_match(existing.resource_kinds, rk));
    existing.schema_hash == spec.schema_hash
        && existing.storage == spec.storage
        && (existing.flags & !table_flags::HOST_SLOT) == (spec.flags & !table_flags::HOST_SLOT)
        && existing.realization_priority == spec.realization_priority
        && existing.defaults == spec.defaults
        && existing.word_effects == spec.word_effects
        && existing.str_words == spec.str_words
        && existing.resource_words == spec.resource_words
        && resource_kinds_ok
}

fn register_locked(desc: &'static TableDesc) -> Result<TableSlot, RegistryError> {
    let has_events = (desc.flags & table_flags::HAS_EVENTS) != 0;
    let events_word_ok = if has_events {
        desc.events_word == 0
    } else {
        desc.events_word == nativeview_abi::table::NO_VAL_WORD
    };
    if desc.inherited != ((desc.flags & table_flags::INHERITED) != 0)
        || !events_word_ok
        || !validate_desc_invariants(
            desc.words(),
            desc.flags,
            desc.str_words,
            desc.resource_words,
            desc.defaults,
            desc.word_effects,
        )
    {
        return Err(RegistryError::SchemaMismatch {
            name: desc.name,
            key: desc.key,
        });
    }
    let mut reg = REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = reg.iter().position(|d| d.key == desc.key) {
        let spec = TableDescSpec {
            schema_hash: desc.schema_hash,
            storage: desc.storage,
            flags: desc.flags,
            realization_priority: desc.realization_priority,
            defaults: desc.defaults,
            word_effects: desc.word_effects,
            str_words: desc.str_words,
            resource_words: desc.resource_words,
            resource_kinds: Some(desc.resource_kinds),
        };
        if !static_desc_matches(reg[i], &spec) {
            return Err(RegistryError::SchemaMismatch {
                name: desc.name,
                key: desc.key,
            });
        }
        return Ok(TableSlot(i as u8));
    }
    if reg.len() >= MAX_STATIC_TABLE_SLOTS {
        return Err(RegistryError::Full);
    }
    let idx = reg.len();
    reg.push(desc);
    publish_fast_slot(idx, desc);
    Ok(TableSlot(idx as u8))
}

const FAST_HASH_LEN: usize = 256;
const FAST_HASH_MASK: usize = FAST_HASH_LEN - 1;
const EMPTY_SLOT: u8 = u8::MAX;

static FAST_KEYS: [AtomicU64; MAX_STATIC_TABLE_SLOTS] =
    [const { AtomicU64::new(0) }; MAX_STATIC_TABLE_SLOTS];
static FAST_DESCS: [AtomicPtr<TableDesc>; MAX_STATIC_TABLE_SLOTS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; MAX_STATIC_TABLE_SLOTS];
static FAST_COLOR_MASKS: [AtomicU32; MAX_STATIC_TABLE_SLOTS] =
    [const { AtomicU32::new(0) }; MAX_STATIC_TABLE_SLOTS];
static FAST_COUNT: AtomicUsize = AtomicUsize::new(0);
static FAST_KEY_INDEX: [AtomicU8; FAST_HASH_LEN] =
    [const { AtomicU8::new(EMPTY_SLOT) }; FAST_HASH_LEN];

#[inline]
const fn fast_key_bucket(key: TableKey) -> usize {
    let raw = key.0;
    ((raw ^ (raw >> 32)) as usize) & FAST_HASH_MASK
}

fn publish_fast_slot(idx: usize, desc: &'static TableDesc) {
    FAST_DESCS[idx].store(desc as *const TableDesc as *mut TableDesc, Ordering::Relaxed);
    FAST_COLOR_MASKS[idx].store(
        crate::row::patch::table_color_words_mask(desc),
        Ordering::Relaxed,
    );
    FAST_KEYS[idx].store(desc.key.0, Ordering::Relaxed);
    FAST_COUNT.store(idx + 1, Ordering::Release);
    let bucket = fast_key_bucket(desc.key);
    let _ = FAST_KEY_INDEX[bucket].compare_exchange(
        EMPTY_SLOT,
        idx as u8,
        Ordering::Release,
        Ordering::Relaxed,
    );
}

/// Slot of a compiled table; caches it in the table's `static` slot cell. Used by the derive.
#[doc(hidden)]
#[cold]
pub fn register_static(desc: &'static TableDesc, cell: &AtomicU8) -> TableSlot {
    let slot = register_locked(desc)
        .expect("NvTable static registration must succeed (unique key and <= 96 tables)");
    cell.store(slot.0, Ordering::Release);
    slot
}

/// Validates a descriptor's word/string/resource/default invariants before registration.
pub(crate) fn validate_desc_invariants(
    words: usize,
    flags: u16,
    str_words: u32,
    resource_words: u32,
    defaults: &[Word],
    word_effects: &[u8],
) -> bool {
    if words == 0 || words > nativeview_abi::table::MAX_TABLE_WORDS {
        return false;
    }
    if defaults.len() != words || word_effects.len() != words {
        return false;
    }
    if (flags & table_flags::INHERITED) != 0 && (flags & table_flags::HAS_EVENTS) != 0 {
        return false;
    }
    if (flags & table_flags::INHERITED) != 0
        && (words < 2
            || defaults[0] != 0
            || word_effects[0] != 0
            || ((str_words | resource_words) & 1) != 0)
    {
        return false;
    }
    if (flags & table_flags::HAS_EVENTS) != 0
        && (defaults[0] != 0 || ((str_words | resource_words) & 1) != 0)
    {
        return false;
    }
    let valid_mask = if words == 32 { u32::MAX } else { (1u32 << words) - 1 };
    if (str_words & !valid_mask) != 0 || (resource_words & !valid_mask) != 0 {
        return false;
    }
    // No string bit at the last word (strings occupy two consecutive words `w` and `w + 1`).
    if (str_words & (1u32 << (words - 1))) != 0 {
        return false;
    }
    // No overlapping consecutive string words.
    if (str_words & (str_words << 1)) != 0 {
        return false;
    }
    // No overlap between string word pairs and resource words.
    if ((str_words | (str_words << 1)) & resource_words) != 0 {
        return false;
    }
    // String and resource defaults must be zero so uninitialized rows never point into slabs/resources.
    let mut sm = str_words;
    while sm != 0 {
        let w = sm.trailing_zeros() as usize;
        sm &= sm - 1;
        if defaults[w] != 0 || defaults[w + 1] != 0 {
            return false;
        }
    }
    let mut rm = resource_words;
    while rm != 0 {
        let w = rm.trailing_zeros() as usize;
        rm &= rm - 1;
        if defaults[w] != 0 {
            return false;
        }
    }
    true
}

/// Looks up a compiled/static table by key without acquiring any lock.
#[inline]
pub(crate) fn lookup_static(key: TableKey) -> Option<(TableSlot, &'static TableDesc)> {
    let raw = key.0;
    let hint = FAST_KEY_INDEX[fast_key_bucket(key)].load(Ordering::Acquire);
    if hint != EMPTY_SLOT {
        let idx = hint as usize;
        if FAST_KEYS[idx].load(Ordering::Relaxed) == raw {
            let ptr = FAST_DESCS[idx].load(Ordering::Relaxed);
            if !ptr.is_null() {
                // SAFETY: `publish_fast_slot` only stores `&'static TableDesc` pointers before
                // publishing `hint` with `Release`.
                return Some((TableSlot(hint), unsafe { &*ptr }));
            }
        }
    }
    let count = FAST_COUNT.load(Ordering::Acquire);
    for idx in 0..count {
        if FAST_KEYS[idx].load(Ordering::Relaxed) == raw {
            let ptr = FAST_DESCS[idx].load(Ordering::Relaxed);
            if !ptr.is_null() {
                // SAFETY: `publish_fast_slot` stores `&'static TableDesc` before `FAST_COUNT` Release.
                return Some((TableSlot(idx as u8), unsafe { &*ptr }));
            }
        }
    }
    None
}

/// Descriptor of a static slot, if registered (lock-free O(1)).
#[inline]
pub fn try_desc(slot: TableSlot) -> Option<&'static TableDesc> {
    let idx = slot.0 as usize;
    if idx >= FAST_COUNT.load(Ordering::Acquire) {
        return None;
    }
    let ptr = FAST_DESCS[idx].load(Ordering::Relaxed);
    if ptr.is_null() {
        None
    } else {
        // SAFETY: `publish_fast_slot` stores `&'static TableDesc` before `FAST_COUNT` Release.
        Some(unsafe { &*ptr })
    }
}

/// Slot registered for `key`, if any (lock-free O(1) common case).
#[inline]
pub fn slot_of(key: TableKey) -> Option<TableSlot> {
    lookup_static(key).map(|(slot, _)| slot)
}

/// 32-bit bitmask of full 32-bit `FieldKind::Color` word indices for a static slot (lock-free O(1)).
#[inline]
pub(crate) fn color_words_mask(slot: TableSlot) -> u32 {
    let idx = slot.0 as usize;
    if idx < MAX_STATIC_TABLE_SLOTS {
        FAST_COLOR_MASKS[idx].load(Ordering::Relaxed)
    } else {
        0
    }
}

/// Descriptor of a registered slot (lock-free O(1)).
#[inline]
pub fn desc(slot: TableSlot) -> &'static TableDesc {
    try_desc(slot).expect("NodeStore: unregistered TableSlot")
}

/// Deterministic 64-bit XXH64 digest over an arbitrary iterator of `(TableKey, schema_hash)` pairs
/// (sorted and deduplicated so iteration order, duplicates, and lazy registration state never
/// affect the hash).
pub(crate) fn hash_table_schema_pairs(pairs: impl IntoIterator<Item = (u64, u64)>) -> u64 {
    let mut pairs: Vec<(u64, u64)> = pairs.into_iter().collect();
    pairs.sort_unstable();
    pairs.dedup();
    let mut hasher = nativeview_abi::Xxh64Hasher::new(0x4E56_4554_424C_5331); // "NV_TBLS1"
    for (key, hash) in pairs {
        hasher.update(&key.to_le_bytes());
        hasher.update(&hash.to_le_bytes());
    }
    hasher.digest()
}

/// Deterministic 64-bit XXH64 digest over an explicit slice of static table descriptors
/// (sorted and deduplicated by `TableKey` so slice order, duplicate descriptors, and process-global
/// lazy registration state never affect the hash).
pub fn tables_schema_hash(descs: &[&'static TableDesc]) -> u64 {
    hash_table_schema_pairs(descs.iter().map(|d| (d.key.0, d.schema_hash)))
}
