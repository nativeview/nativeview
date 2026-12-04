//! Flat, pointer-free little-endian `StateSlab` backing [`crate::Signal<T>`].

mod collections;
pub mod flat_state;
pub mod flat_vec;
pub mod merge;
mod snapshot;

use std::any::TypeId;
use std::collections::VecDeque;
use std::mem::{ManuallyDrop, MaybeUninit};

use nativeview_abi::xxh64;
use nativeview_store::{Span, SpanPool};

use crate::ids::{next_gen, InlineSubSet, ScopeId, SlotId};

pub use flat_state::{combine_type_tag, FlatState, FlatStateOwned, FlatStr, FlatVec, SlabData};
pub use flat_vec::{FlatRes, FlatSlice, FlatSliceIter};
pub use merge::{merge_three_way, ConflictPolicy, MergeOutcome};
pub use snapshot::{
    HydrationReport, SnapshotError, SLOT_HEADER_BYTES, SNAPSHOT_HEADER_BYTES, SNAPSHOT_MAGIC,
    SNAPSHOT_VERSION,
};
use snapshot::{ParsedSnapshot, PendingHotReload};

/// Slot flag: slot is currently occupied by a live signal.
pub const SLOT_LIVE: u32 = 1 << 0;
/// Slot flag: explicitly tagged for cold disk persistence (`.persist("key")`).
pub const SLOT_PERSIST: u32 = 1 << 1;
/// Slot flag: transient state skipped by cold disk persistence (`.volatile()`).
pub const SLOT_VOLATILE: u32 = 1 << 2;
/// Slot flag: payload lives in `bytes: SpanPool<u8>` instead of `words: SpanPool<u32>`.
pub const SLOT_STORAGE_BYTES: u32 = 1 << 3;

/// Flat, pointer-free descriptor for a single slot in [`StateSlab`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotHeader {
    pub key: u64,
    pub type_tag: u64,
    pub offset: u32,
    pub len: u32,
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

    #[inline]
    pub(crate) fn decode_le(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < SLOT_HEADER_BYTES {
            return None;
        }
        Some(Self {
            key: u64::from_le_bytes(bytes[0..8].try_into().ok()?),
            type_tag: u64::from_le_bytes(bytes[8..16].try_into().ok()?),
            offset: u32::from_le_bytes(bytes[16..20].try_into().ok()?),
            len: u32::from_le_bytes(bytes[20..24].try_into().ok()?),
            flags: u32::from_le_bytes(bytes[24..28].try_into().ok()?),
        })
    }
}

pub(crate) type MaterializeFn = unsafe fn(&StateSlab, u32, *mut ());
pub(crate) type WriteFromPtrFn = unsafe fn(&mut StateSlab, u32, *mut ()) -> bool;

unsafe fn write_owned<T: FlatState>(slab: &mut StateSlab, slot_idx: u32, src: *mut ()) -> bool {
    // SAFETY: Caller verified `meta.rust_type_id == TypeId::of::<T>()` and passed a pointer to
    // `ManuallyDrop<T>` whose ownership is transferred here.
    let val = unsafe { src.cast::<T>().read() };
    slab.write_slot_value(slot_idx, &val)
}

pub(crate) struct SlotMeta {
    pub(crate) generation: u32,
    pub(crate) version: u64,
    pub(crate) subs: InlineSubSet,
    pub(crate) owner_scope: ScopeId,
    pub(crate) word_span: Span<u32>,
    pub(crate) byte_span: Span<u8>,
    pub(crate) rust_type_id: TypeId,
    pub(crate) materialize: Option<MaterializeFn>,
    pub(crate) write_from_ptr: Option<WriteFromPtrFn>,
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
            hydration_report: HydrationReport::default(),
            compactions: 0,
        }
    }

    #[inline]
    pub fn live_slot_count(&self) -> usize {
        self.headers
            .iter()
            .filter(|h| (h.flags & SLOT_LIVE) != 0)
            .count()
    }

    #[inline]
    pub fn compaction_count(&self) -> usize {
        self.compactions
    }

    #[inline]
    pub fn headers(&self) -> &[SlotHeader] {
        &self.headers
    }

    #[inline]
    pub fn words_data(&self) -> &[u32] {
        self.words.data()
    }

    #[inline]
    pub fn bytes_data(&self) -> &[u8] {
        self.bytes.data()
    }

    #[inline]
    pub fn hydration_report(&self) -> HydrationReport {
        self.hydration_report
    }

    #[inline]
    pub fn has_pending_hot_reload(&self) -> bool {
        self.pending_hot_reload.is_some()
    }

    /// Allocates a new flat slot for `T`, adopting from `pending_hot_reload` or `pending_snapshot`
    /// when `(key, T::TYPE_TAG)` matches and validates.
    pub(crate) fn alloc_slot<T: FlatState>(
        &mut self,
        owner_scope: ScopeId,
        key: u64,
        flags: u32,
        default_val: &T,
        materialize: Option<MaterializeFn>,
    ) -> SlotId {
        self.scratch_words.clear();
        self.scratch_bytes.clear();
        default_val.write_to_slab(&mut self.scratch_words, &mut self.scratch_bytes);

        let uses_bytes = T::USES_BYTE_SLAB;
        let storage_flag = if uses_bytes { SLOT_STORAGE_BYTES } else { 0 };
        let final_flags = (flags & !(SLOT_LIVE | SLOT_STORAGE_BYTES)) | SLOT_LIVE | storage_flag;

        let (adopted_words, adopted_bytes) = self.resolve_hydration::<T>(key);

        let (word_span, byte_span, offset, len) = if uses_bytes {
            let src = adopted_bytes
                .as_deref()
                .unwrap_or(self.scratch_bytes.as_slice());
            let span = self.bytes.replace(Span::EMPTY, src);
            (Span::EMPTY, span, span.off(), span.len())
        } else {
            let src = adopted_words
                .as_deref()
                .unwrap_or(self.scratch_words.as_slice());
            let span = self.words.replace(Span::EMPTY, src);
            (span, Span::EMPTY, span.off(), span.len())
        };

        let header = SlotHeader {
            key,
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
            m.version = m.version.wrapping_add(1).max(1);
            m.subs.clear();
            m.owner_scope = owner_scope;
            m.word_span = word_span;
            m.byte_span = byte_span;
            m.rust_type_id = TypeId::of::<T>();
            m.materialize = materialize;
            m.write_from_ptr = Some(write_owned::<T>);
            SlotId::new(idx, generation)
        } else {
            let idx = u32::try_from(self.headers.len()).expect("StateSlab slot limit exceeded");
            self.headers.push(header);
            self.meta.push(SlotMeta {
                generation: 1,
                version: 1,
                subs: InlineSubSet::new(),
                owner_scope,
                word_span,
                byte_span,
                rust_type_id: TypeId::of::<T>(),
                materialize,
                write_from_ptr: Some(write_owned::<T>),
            });
            SlotId::new(idx, 1)
        }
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
        self.meta[i].version = self.meta[i].version.wrapping_add(1);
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
        self.meta[i].version = self.meta[i].version.wrapping_add(1);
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

    /// Type-checked zero-alloc write from owned `T` for `WriteSignal<T>`.
    pub(crate) fn try_write_erased<T: 'static>(&mut self, id: SlotId, value: T) -> Result<bool, T> {
        if !self.is_alive(id) {
            return Err(value);
        }
        let m = &self.meta[id.index as usize];
        if m.rust_type_id != TypeId::of::<T>() {
            return Err(value);
        }
        let Some(f) = m.write_from_ptr else {
            return Err(value);
        };
        let mut boxed_val = ManuallyDrop::new(value);
        // SAFETY: `m.rust_type_id == TypeId::of::<T>()` guarantees `f` was instantiated for `T`
        // and consumes `ManuallyDrop<T>` exactly once.
        Ok(unsafe { f(self, id.index, (&mut *boxed_val as *mut T).cast::<()>()) })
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

    #[inline]
    pub(crate) fn set_slot_key(&mut self, id: SlotId, key: u64) -> bool {
        if !self.is_alive(id) {
            return false;
        }
        self.headers[id.index as usize].key = key;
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
        self.meta[i].subs.clear();
        self.meta[i].generation = next_gen(self.meta[i].generation);
        self.meta[i].materialize = None;
        self.meta[i].write_from_ptr = None;
        self.free_slots.push_back(id.index);
        true
    }

    /// Compacts `words` and/or `bytes` strictly when dead space exceeds 25% (`live * 4 < data.len() * 3`).
    pub fn compact_if_fragmented(&mut self) -> bool {
        let words_frag = !self.words.data().is_empty()
            && self.words.live().saturating_mul(4) < self.words.data().len().saturating_mul(3);
        let bytes_frag = !self.bytes.data().is_empty()
            && self.bytes.live().saturating_mul(4) < self.bytes.data().len().saturating_mul(3);
        if !words_frag && !bytes_frag {
            return false;
        }

        if words_frag {
            let mut fresh = SpanPool::<u32>::default();
            let _ = fresh.try_reserve_data(self.words.live());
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
            let _ = fresh.try_reserve_data(self.bytes.live());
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

/// Computes a deterministic 64-bit slot key from a call site + per-scope ordinal (`xxh64`).
#[inline]
pub fn callsite_slot_key(
    file: &str,
    line: u32,
    col: u32,
    scope_path_hash: u64,
    ordinal: u32,
) -> u64 {
    let file_hash = xxh64(file.as_bytes(), 0);
    let mut buf = [0u8; 28];
    buf[0..8].copy_from_slice(&file_hash.to_le_bytes());
    buf[8..12].copy_from_slice(&line.to_le_bytes());
    buf[12..16].copy_from_slice(&col.to_le_bytes());
    buf[16..24].copy_from_slice(&scope_path_hash.to_le_bytes());
    buf[24..28].copy_from_slice(&ordinal.to_le_bytes());
    xxh64(&buf, 0)
}
