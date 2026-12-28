//! Flat, pointer-free little-endian `StateSlab` backing [`crate::Signal<T>`].

mod collections;
mod diff;
pub mod flat;
pub mod flat_vec;
pub mod merge;
pub(crate) mod scoped;
mod snapshot;
mod types;

use std::any::TypeId;
use std::collections::VecDeque;
use std::mem::MaybeUninit;

use nativeview_abi::codec::{ByteReader, CodecError};
use nativeview_abi::{
    xxh64, STATE_SLOT_LIVE, STATE_SLOT_PERSIST, STATE_SLOT_STORAGE_BYTES, STATE_SLOT_VOLATILE,
};
use nativeview_store::{Span, SpanPool};

use crate::ids::{next_gen, ReactiveError, ScopeId, SlotId};

pub use diff::{
    diff_state_snapshots, inspect_state_snapshot, ParsedStateSnapshot, SlotChange, SlotChangeKind,
    SnapshotDiff, SnapshotSummary, WordCount,
};
pub use flat::{combine_type_tag, FlatState, FlatStateOwned, FlatStr, FlatVec, SlabData};
pub use flat_vec::{FlatRes, FlatSlice, FlatSliceIter, MAX_ZST_VEC_LEN};
pub use merge::{merge_three_way, MergeOutcome, SlabConflictPolicy};
pub use snapshot::{
    HydrationReport, SnapshotError, SLOT_HEADER_BYTES, SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC,
    SNAPSHOT_VERSION,
};
pub(crate) use scoped::ScopedSnapshotEntry;
pub(crate) use snapshot::{ParsedSnapshot, PendingHotReload};

/// Slot flag: slot is currently occupied by a live signal.
pub const SLOT_LIVE: u32 = STATE_SLOT_LIVE;
/// Slot flag: explicitly tagged for cold disk persistence (`.persist("key")`).
pub const SLOT_PERSIST: u32 = STATE_SLOT_PERSIST;
/// Slot flag: transient state skipped by cold disk persistence (`.volatile()`).
pub const SLOT_VOLATILE: u32 = STATE_SLOT_VOLATILE;
/// Slot flag: payload lives in `bytes: SpanPool<u8>` instead of `words: SpanPool<u32>`.
pub const SLOT_STORAGE_BYTES: u32 = STATE_SLOT_STORAGE_BYTES;

/// Callsite identity passed during Frame-0 hydration so `PlaceRemap` can remap shifted signals.
#[derive(Clone, Copy)]
pub(crate) struct Callsite<'a> {
    pub(crate) file: &'a str,
    pub(crate) line: u32,
    pub(crate) col: u32,
    pub(crate) cs_hash: u64,
    pub(crate) path_hash: u64,
    pub(crate) old_path_hash: Option<u64>,
    pub(crate) ord: u32,
}

/// Slot allocation options bundled for [`StateSlab::alloc_slot`].
pub(crate) struct SlotAllocSpec<'a> {
    pub(crate) owner_scope: ScopeId,
    pub(crate) key: u64,
    pub(crate) callsite: Option<Callsite<'a>>,
    pub(crate) flags: u32,
    pub(crate) materialize: Option<MaterializeFn>,
    pub(crate) with_erased: Option<WithFlatSlotFn>,
    pub(crate) scoped_snap_idx: Option<usize>,
}

/// Flat, pointer-free descriptor for a single slot in [`StateSlab`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotHeader {
    /// Deterministic 64-bit slot key (call-site hash or explicit `slot_key(name)`).
    pub key: u64,
    /// Compile-time `XXH64` [`FlatState::TYPE_TAG`] identifying the slot's schema.
    pub type_tag: u64,
    /// Starting offset in the word or byte span pool.
    pub offset: u32,
    /// Payload length in `u32` words or `u8` bytes (depending on [`SLOT_STORAGE_BYTES`]).
    pub len: u32,
    /// Bitmask of `SLOT_*` flags (`SLOT_LIVE`, `SLOT_PERSIST`, `SLOT_VOLATILE`, `SLOT_STORAGE_BYTES`).
    pub flags: u32,
}

impl SlotHeader {
    pub(crate) const EMPTY: Self = Self {
        key: 0,
        type_tag: 0,
        offset: 0,
        len: 0,
        flags: 0,
    };

    #[inline]
    pub(crate) fn encode_le(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.key.to_le_bytes());
        out.extend_from_slice(&self.type_tag.to_le_bytes());
        out.extend_from_slice(&self.offset.to_le_bytes());
        out.extend_from_slice(&self.len.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
    }

    /// Reads one [`SLOT_HEADER_BYTES`] record written by [`Self::encode_le`].
    #[inline]
    pub(crate) fn decode_le(r: &mut ByteReader<'_>) -> Result<Self, CodecError> {
        Ok(Self {
            key: r.read_u64()?,
            type_tag: r.read_u64()?,
            offset: r.read_u32()?,
            len: r.read_u32()?,
            flags: r.read_u32()?,
        })
    }
}

pub(crate) type MaterializeFn = unsafe fn(&StateSlab, u32, *mut ());
pub(crate) type WithFlatSlotFn =
    fn(&std::cell::RefCell<StateSlab>, SlotId, &mut dyn FnMut(*const ())) -> Result<(), ReactiveError>;
pub(crate) type WriteFromPtrFn = unsafe fn(&mut StateSlab, u32, *const ()) -> bool;
pub(crate) type ValidateFn = fn(SlabData<'_>) -> bool;

fn reject_slot_data(_: SlabData<'_>) -> bool {
    false
}

unsafe fn write_ref<T: FlatState>(slab: &mut StateSlab, slot_idx: u32, src: *const ()) -> bool {
    // SAFETY: Caller verified `meta.rust_type_id == TypeId::of::<T>()` and passed a valid `&T`.
    let val = unsafe { &*src.cast::<T>() };
    slab.write_slot_value(slot_idx, val)
}

pub(crate) struct SlotMeta {
    pub(crate) generation: u32,
    pub(crate) owner_scope: ScopeId,
    pub(crate) word_span: Span<u32>,
    pub(crate) byte_span: Span<u8>,
    pub(crate) rust_type_id: TypeId,
    pub(crate) materialize: Option<MaterializeFn>,
    pub(crate) with_erased: Option<WithFlatSlotFn>,
    pub(crate) write_from_ptr: Option<WriteFromPtrFn>,
    pub(crate) validate: ValidateFn,
    pub(crate) hydrated_from_default: bool,
}

/// Deterministic flat reactive state slab owned by [`crate::ReactiveRuntime`].
pub struct StateSlab {
    pub(crate) headers: Vec<SlotHeader>,
    pub(crate) meta: Vec<SlotMeta>,
    free_slots: VecDeque<u32>,
    pub(crate) words: SpanPool<u32>,
    pub(crate) bytes: SpanPool<u8>,
    pub(crate) scratch_words: Vec<u32>,
    pub(crate) scratch_bytes: Vec<u8>,
    pub(crate) pending_snapshot: Option<ParsedSnapshot>,
    pub(crate) pending_hot_reload: Option<PendingHotReload>,
    pub(crate) scoped_snapshots: Vec<ScopedSnapshotEntry>,
    pub(crate) next_scoped_token: u64,
    pub(crate) hydration_report: HydrationReport,
    compactions: usize,
}

impl Default for StateSlab {
    fn default() -> Self {
        Self::new()
    }
}

impl StateSlab {
    /// Creates an empty [`StateSlab`] with pre-warmed scratch buffers for 0-alloc writes.
    pub fn new() -> Self {
        Self {
            headers: Vec::new(),
            meta: Vec::new(),
            free_slots: VecDeque::new(),
            words: SpanPool::default(),
            bytes: SpanPool::default(),
            scratch_words: Vec::with_capacity(64),
            scratch_bytes: Vec::with_capacity(256),
            pending_snapshot: None,
            pending_hot_reload: None,
            scoped_snapshots: Vec::new(),
            next_scoped_token: 1,
            hydration_report: HydrationReport::default(),
            compactions: 0,
        }
    }

    /// Returns the number of currently live slots in the slab.
    #[inline]
    pub fn live_slot_count(&self) -> usize {
        self.headers
            .iter()
            .filter(|h| (h.flags & SLOT_LIVE) != 0)
            .count()
    }

    /// Number of live non-volatile slots included in [`Self::dump_persisted`].
    #[inline]
    pub fn persisted_slot_count(&self) -> usize {
        self.headers
            .iter()
            .filter(|h| (h.flags & SLOT_LIVE) != 0 && (h.flags & SLOT_VOLATILE) == 0)
            .count()
    }

    /// Returns how many times the slab's span pools have been compacted.
    #[inline]
    pub fn compaction_count(&self) -> usize {
        self.compactions
    }

    /// Borrows the flat slice of [`SlotHeader`] descriptors.
    #[inline]
    pub fn headers(&self) -> &[SlotHeader] {
        &self.headers
    }

    /// Borrows the contiguous backing `u32` word pool.
    #[inline]
    pub fn words_data(&self) -> &[u32] {
        self.words.data()
    }

    /// Borrows the contiguous backing `u8` byte pool (used by `FlatStr` slots).
    #[inline]
    pub fn bytes_data(&self) -> &[u8] {
        self.bytes.data()
    }

    /// Returns the [`HydrationReport`] recorded by the most recent snapshot/hot-reload hydration.
    #[inline]
    pub fn hydration_report(&self) -> HydrationReport {
        self.hydration_report
    }

    /// Returns `true` if a staged hot-reload archive is awaiting Frame-0 hydration.
    #[inline]
    pub fn has_pending_hot_reload(&self) -> bool {
        self.pending_hot_reload.is_some()
    }

    #[inline]
    pub(crate) fn has_pending_hydration(&self) -> bool {
        self.pending_hot_reload.is_some()
            || self.pending_snapshot.is_some()
            || !self.scoped_snapshots.is_empty()
    }

    #[inline]
    pub(crate) fn active_place_remap(&self) -> Option<&nativeview_abi::PlaceRemap> {
        if let Some(hr) = self.pending_hot_reload.as_ref() {
            hr.archived.place_remap.as_ref()
        } else if let Some(snap) = self.pending_snapshot.as_ref() {
            snap.place_remap.as_ref()
        } else {
            None
        }
    }

    /// Allocates a new flat slot for `T`, adopting from an active scoped snapshot,
    /// `pending_hot_reload`, or `pending_snapshot` when `(key, T::TYPE_TAG)` matches and validates.
    pub(crate) fn alloc_slot<T: FlatState>(
        &mut self,
        spec: SlotAllocSpec<'_>,
        default_val: &T,
    ) -> SlotId {
        self.scratch_words.clear();
        self.scratch_bytes.clear();
        default_val.write_to_slab(&mut self.scratch_words, &mut self.scratch_bytes);

        let uses_bytes = T::USES_BYTE_SLAB;
        let storage_flag = if uses_bytes { SLOT_STORAGE_BYTES } else { 0 };
        let final_flags = (spec.flags & !(SLOT_LIVE | SLOT_STORAGE_BYTES)) | SLOT_LIVE | storage_flag;

        let (word_span, byte_span, offset, len, missed_default) = self
            .hydrate_or_write_spans::<T>(
                spec.key,
                spec.callsite,
                Span::EMPTY,
                Span::EMPTY,
                spec.scoped_snap_idx,
            );

        let header = SlotHeader {
            key: spec.key,
            type_tag: T::TYPE_TAG,
            offset,
            len,
            flags: final_flags,
        };

        if let Some(idx) = self.free_slots.pop_front() {
            let i = idx as usize;
            let generation = self.meta[i].generation;
            self.headers[i] = header;
            let m = &mut self.meta[i];
            m.owner_scope = spec.owner_scope;
            m.word_span = word_span;
            m.byte_span = byte_span;
            m.rust_type_id = TypeId::of::<T>();
            m.materialize = spec.materialize;
            m.with_erased = spec.with_erased;
            m.write_from_ptr = Some(write_ref::<T>);
            m.validate = T::validate_slab_bytes;
            m.hydrated_from_default = missed_default;
            SlotId::new(idx, generation)
        } else {
            let idx = u32::try_from(self.headers.len()).expect("StateSlab slot limit exceeded");
            self.headers.push(header);
            self.meta.push(SlotMeta {
                generation: 1,
                owner_scope: spec.owner_scope,
                word_span,
                byte_span,
                rust_type_id: TypeId::of::<T>(),
                materialize: spec.materialize,
                with_erased: spec.with_erased,
                write_from_ptr: Some(write_ref::<T>),
                validate: T::validate_slab_bytes,
                hydrated_from_default: missed_default,
            });
            SlotId::new(idx, 1)
        }
    }

    /// Updates a live slot's stable persistence key (`SLOT_PERSIST`), rolling back any spurious
    /// `defaults_used` increment from the initial callsite key miss and re-running hydration
    /// against `pending_hot_reload` / `pending_snapshot` with zero intermediate `Vec` copies.
    /// Returns `true` iff the slot's stored payload changed.
    pub(crate) fn persist_and_rehydrate<T: FlatState>(
        &mut self,
        id: SlotId,
        key: u64,
        scoped_snap_idx: Option<usize>,
    ) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        let i = id.index as usize;
        self.headers[i].key = key;
        self.headers[i].flags = (self.headers[i].flags | SLOT_PERSIST) & !SLOT_VOLATILE;
        if scoped_snap_idx.is_none()
            && self.pending_hot_reload.is_none()
            && self.pending_snapshot.is_none()
        {
            return false;
        }
        if self.meta[i].hydrated_from_default {
            self.hydration_report.defaults_used =
                self.hydration_report.defaults_used.saturating_sub(1);
            self.meta[i].hydrated_from_default = false;
        }
        let old_word_span = self.meta[i].word_span;
        let old_byte_span = self.meta[i].byte_span;
        if T::USES_BYTE_SLAB {
            self.scratch_bytes.clear();
            self.scratch_bytes
                .extend_from_slice(self.bytes.get(old_byte_span));
        } else {
            self.scratch_words.clear();
            self.scratch_words
                .extend_from_slice(self.words.get(old_word_span));
        }
        let (word_span, byte_span, offset, len, missed_default, changed) =
            self.rehydrate_existing_spans::<T>(key, old_word_span, old_byte_span, scoped_snap_idx);
        self.meta[i].word_span = word_span;
        self.meta[i].byte_span = byte_span;
        self.meta[i].hydrated_from_default = missed_default;
        self.headers[i].offset = offset;
        self.headers[i].len = len;
        changed
    }

    #[inline]
    pub(crate) fn is_alive(&self, id: SlotId) -> bool {
        let Some(hdr) = self.headers.get(id.index as usize) else {
            return false;
        };
        (hdr.flags & SLOT_LIVE) != 0 && self.meta[id.index as usize].generation == id.generation
    }

    #[inline]
    pub(crate) fn slot_data(&self, slot_idx: u32) -> SlabData<'_> {
        let i = slot_idx as usize;
        if (self.headers[i].flags & SLOT_STORAGE_BYTES) != 0 {
            SlabData::Bytes(self.bytes.get(self.meta[i].byte_span))
        } else {
            SlabData::Words(self.words.get(self.meta[i].word_span))
        }
    }

    /// Writes `value` into an existing live slot. Returns `true` iff the serialized payload changed.
    #[inline]
    pub(crate) fn write_slot_value<T: FlatState>(&mut self, slot_idx: u32, value: &T) -> bool {
        self.scratch_words.clear();
        self.scratch_bytes.clear();
        value.write_to_slab(&mut self.scratch_words, &mut self.scratch_bytes);
        if T::USES_BYTE_SLAB {
            self.write_slot_raw_bytes(slot_idx)
        } else {
            self.write_slot_raw_words(slot_idx)
        }
    }

    pub(crate) fn write_slot_raw_bytes(&mut self, slot_idx: u32) -> bool {
        let i = slot_idx as usize;
        let old_span = self.meta[i].byte_span;
        if self.bytes.get(old_span) == self.scratch_bytes.as_slice() {
            return false;
        }
        let new_span = self.bytes.replace(old_span, &self.scratch_bytes);
        self.meta[i].byte_span = new_span;
        self.headers[i].offset = new_span.off();
        self.headers[i].len = new_span.len();
        true
    }

    pub(crate) fn write_slot_raw_words(&mut self, slot_idx: u32) -> bool {
        let i = slot_idx as usize;
        let old_span = self.meta[i].word_span;
        if self.words.get(old_span) == self.scratch_words.as_slice() {
            return false;
        }
        let new_span = self.words.replace(old_span, &self.scratch_words);
        self.meta[i].word_span = new_span;
        self.headers[i].offset = new_span.off();
        self.headers[i].len = new_span.len();
        true
    }

    /// Type-checked zero-alloc materialization into stack `MaybeUninit<T>` for `ReadSignal<T>`.
    pub(crate) fn try_materialize<T: 'static>(&self, id: SlotId) -> Option<T> {
        if !self.is_alive(id) {
            return None;
        }
        let m = &self.meta[id.index as usize];
        if m.rust_type_id != TypeId::of::<T>() {
            return None;
        }
        let f = m.materialize?;
        let mut out = MaybeUninit::<T>::uninit();
        // SAFETY: `m.rust_type_id == TypeId::of::<T>()` guarantees `f` was instantiated for `T`,
        // and `out` is properly aligned and writable.
        unsafe {
            f(self, id.index, out.as_mut_ptr().cast::<()>());
            Some(out.assume_init())
        }
    }

    /// Non-generic type-checked lookup of the slot's erased materializing reader.
    pub(crate) fn get_with_erased(
        &self,
        id: SlotId,
        expected_type: TypeId,
    ) -> Result<WithFlatSlotFn, ReactiveError> {
        if !self.is_alive(id) {
            return Err(ReactiveError::Disposed);
        }
        let m = &self.meta[id.index as usize];
        if m.rust_type_id != expected_type {
            return Err(ReactiveError::TypeMismatch);
        }
        m.with_erased.ok_or(ReactiveError::TypeMismatch)
    }

    #[inline]
    pub(crate) fn has_materialize(&self, id: SlotId) -> bool {
        self.is_alive(id)
            && self.meta[id.index as usize].materialize.is_some()
            && self.meta[id.index as usize].with_erased.is_some()
    }

    /// Ensures a live flat slot created via `Signal::new_flat` has its `FlatStateOwned`
    /// materializer installed before exposing `ReadSignal<T>` or `WriteSignal<T>`.
    #[inline]
    pub(crate) fn ensure_materialize<T: FlatStateOwned>(
        &mut self,
        id: SlotId,
        mat: MaterializeFn,
        with_erased: WithFlatSlotFn,
    ) {
        if self.is_alive(id) {
            let m = &mut self.meta[id.index as usize];
            if m.rust_type_id == TypeId::of::<T>() {
                if m.materialize.is_none() {
                    m.materialize = Some(mat);
                }
                if m.with_erased.is_none() {
                    m.with_erased = Some(with_erased);
                }
            }
        }
    }

    /// Type-checked zero-alloc write from `&T` for `WriteSignal<T>` so `Drop` of `T` always runs
    /// strictly outside `StateSlab::borrow_mut()`.
    pub(crate) fn try_write_erased<T: 'static>(
        &mut self,
        id: SlotId,
        value: &T,
    ) -> Result<bool, ReactiveError> {
        if !self.is_alive(id) {
            return Err(ReactiveError::Disposed);
        }
        let m = &self.meta[id.index as usize];
        if m.rust_type_id != TypeId::of::<T>() {
            return Err(ReactiveError::TypeMismatch);
        }
        let Some(f) = m.write_from_ptr else {
            return Err(ReactiveError::TypeMismatch);
        };
        // SAFETY: `m.rust_type_id == TypeId::of::<T>()` guarantees `f` was instantiated for `T`.
        Ok(unsafe { f(self, id.index, core::ptr::from_ref(value).cast::<()>()) })
    }

    #[inline]
    pub(crate) fn update_flags(&mut self, id: SlotId, set_bits: u32, clear_bits: u32) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        let hdr = &mut self.headers[id.index as usize];
        hdr.flags = (hdr.flags | set_bits) & !clear_bits;
        true
    }

    /// Releases a flat slot, frees its backing span, bumps generation, and recycles its index.
    pub(crate) fn free_slot(&mut self, id: SlotId) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        let i = id.index as usize;
        if (self.headers[i].flags & SLOT_STORAGE_BYTES) != 0 {
            let sp = core::mem::replace(&mut self.meta[i].byte_span, Span::EMPTY);
            self.bytes.free(sp);
        } else {
            let sp = core::mem::replace(&mut self.meta[i].word_span, Span::EMPTY);
            self.words.free(sp);
        }
        self.headers[i] = SlotHeader::EMPTY;
        self.meta[i].generation = next_gen(self.meta[i].generation);
        self.meta[i].materialize = None;
        self.meta[i].with_erased = None;
        self.meta[i].write_from_ptr = None;
        self.meta[i].validate = reject_slot_data;
        self.meta[i].hydrated_from_default = false;
        self.free_slots.push_back(id.index);
        true
    }

    /// Compacts `words` and/or `bytes` strictly when freed dead span capacity exceeds 25%
    /// (`live_capacity * 4 < data.len() * 3`), ignoring power-of-two size-class rounding.
    pub fn compact_if_fragmented(&mut self) -> bool {
        let words_frag = !self.words.data().is_empty()
            && self.words.live_capacity().saturating_mul(4)
                < self.words.data().len().saturating_mul(3);
        let bytes_frag = !self.bytes.data().is_empty()
            && self.bytes.live_capacity().saturating_mul(4)
                < self.bytes.data().len().saturating_mul(3);
        if !words_frag && !bytes_frag {
            return false;
        }

        if words_frag {
            let mut fresh = SpanPool::<u32>::default();
            let _ = fresh.try_reserve_data(self.words.live_capacity());
            for i in 0..self.headers.len() {
                let hdr = &mut self.headers[i];
                if (hdr.flags & SLOT_LIVE) != 0 && (hdr.flags & SLOT_STORAGE_BYTES) == 0 {
                    let slice = self.words.get(self.meta[i].word_span);
                    let new_span = fresh.replace(Span::EMPTY, slice);
                    self.meta[i].word_span = new_span;
                    hdr.offset = new_span.off();
                    hdr.len = new_span.len();
                }
            }
            self.words = fresh;
        }

        if bytes_frag {
            let mut fresh = SpanPool::<u8>::default();
            let _ = fresh.try_reserve_data(self.bytes.live_capacity());
            for i in 0..self.headers.len() {
                let hdr = &mut self.headers[i];
                if (hdr.flags & SLOT_LIVE) != 0 && (hdr.flags & SLOT_STORAGE_BYTES) != 0 {
                    let slice = self.bytes.get(self.meta[i].byte_span);
                    let new_span = fresh.replace(Span::EMPTY, slice);
                    self.meta[i].byte_span = new_span;
                    hdr.offset = new_span.off();
                    hdr.len = new_span.len();
                }
            }
            self.bytes = fresh;
        }

        self.compactions += 1;
        true
    }
}

/// Computes a deterministic 64-bit slot key from an explicit string name (`xxh64`).
#[inline]
pub const fn slot_key(name: &str) -> u64 {
    xxh64(name.as_bytes(), 0)
}

/// Computes a deterministic 64-bit fingerprint for a source `(file, line, col)` call site.
#[inline]
pub(crate) fn callsite_fingerprint(file: &str, line: u32, col: u32) -> u64 {
    let file_hash = xxh64(file.as_bytes(), 0);
    let mut buf = [0u8; 16];
    buf[0..8].copy_from_slice(&file_hash.to_le_bytes());
    buf[8..12].copy_from_slice(&line.to_le_bytes());
    buf[12..16].copy_from_slice(&col.to_le_bytes());
    xxh64(&buf, 0)
}

/// Derives a deterministic 64-bit slot key from an already-computed [`callsite_fingerprint`],
/// `scope_path_hash`, and per-callsite `ordinal` (`xxh64`) without re-hashing the file path.
#[inline]
pub(crate) fn slot_key_from_fingerprint(
    cs_hash: u64,
    scope_path_hash: u64,
    ordinal: u32,
) -> u64 {
    let mut buf = [0u8; 20];
    buf[0..8].copy_from_slice(&cs_hash.to_le_bytes());
    buf[8..16].copy_from_slice(&scope_path_hash.to_le_bytes());
    buf[16..20].copy_from_slice(&ordinal.to_le_bytes());
    xxh64(&buf, 0)
}

/// Computes a deterministic 64-bit slot key from a call site + per-callsite ordinal (`xxh64`).
#[inline]
pub fn callsite_slot_key(
    file: &str,
    line: u32,
    col: u32,
    scope_path_hash: u64,
    ordinal: u32,
) -> u64 {
    slot_key_from_fingerprint(callsite_fingerprint(file, line, col), scope_path_hash, ordinal)
}
