//! Flat-buffer [`ResourceStore`]: refcounted, `xxh64`-deduplicated 4-byte-aligned word blobs
//! backed directly by two contiguous [`SpanPool`] slabs (`SpanPool<u32>` for payload words and
//! `SpanPool<ResourceId>` for transitive child resource references).
//!
//! Zero `Arc<dyn Any>`, zero `downcast_ref`, zero global `CODECS` registry, zero `Box<[u8]>`.
//! In-process readers borrow typed zero-copy `View<'a>` handles directly over the `u32` slab;
//! `NV02` wire framing copies the exact slab words verbatim.

use std::any::TypeId;
use std::collections::VecDeque;
use std::sync::{Arc, OnceLock};

use nativeview_abi::Key64;
use rustc_hash::FxHashMap;

use crate::id::ResourceId;
pub(crate) mod flat_list;
pub(crate) mod ingress;
mod intern;
pub(crate) mod option_list;
pub(crate) mod text;
mod wire;

pub use flat_list::{FlatRuleList, FlatStrideList};
pub use ingress::{words_as_le_bytes, FlatResource};
pub use text::{TextRes, TextResView, MAX_TEXT_RES_BYTES};
use ingress::ValidatedWords;
use crate::span_pool::{Span, SpanPool, MAX_SPAN_LEN};

const _: () = assert!(
    cfg!(target_endian = "little"),
    "nativeview-store flat u32 ResourceStore requires a little-endian target"
);

/// Maximum `u32` words permitted in a single flat resource payload (`64 MiB`, well below
/// `u32::MAX / 4` so `NV02` `u32` byte-length framing can never overflow).
pub const MAX_RESOURCE_WORDS: usize = 16 * 1024 * 1024;

const _: () = assert!(MAX_RESOURCE_WORDS <= (MAX_SPAN_LEN as usize) / 4);

const RES_PENDING_FREE: u16 = 1 << 0;
const RES_IN_FREE: u16 = 1 << 1;
const RES_DEFINED_THIS_FRAME: u16 = 1 << 2;
const RES_CREATED_THIS_FRAME: u16 = 1 << 3;
const RES_RELEASED_THIS_FRAME: u16 = 1 << 4;
const RES_OCCUPIED: u16 = 1 << 5;
const RES_EPHEMERAL: u16 = 1 << 6;
const RES_CHILDREN_HELD: u16 = 1 << 7;

pub(crate) struct Entry {
    kind: Key64,
    validated_type: OnceLock<TypeId>,
    span: Span<u32>,
    children: Span<ResourceId>,
    refs: u32,
    hash: u64,
    generation: u8,
    flags: u16,
}

impl Default for Entry {
    #[inline]
    fn default() -> Self {
        Self {
            kind: Key64(0),
            validated_type: OnceLock::new(),
            span: Span::EMPTY,
            children: Span::EMPTY,
            refs: 0,
            hash: 0,
            generation: 0,
            flags: 0,
        }
    }
}

/// Flat-buffer refcounted resource store. Index `0` is reserved for [`ResourceId::NONE`].
pub struct ResourceStore {
    entries: Vec<Entry>,
    words: SpanPool<u32>,
    children: SpanPool<ResourceId>,
    dedup: FxHashMap<(u64, u64), ResourceId>,
    shared_bytes: FxHashMap<ResourceId, Arc<[u8]>>,
    /// FIFO so a freed slot is reused as late as possible, maximizing the window in which a stale
    /// `ResourceId` still meets its own (bumped) generation instead of a recycled one.
    free: VecDeque<u32>,
    pending_free: Vec<u32>,
    pub(crate) defined: Vec<ResourceId>,
    pub(crate) released: Vec<ResourceId>,
    /// Set whenever a currently live (`refs > 0`) resource has its payload rewritten in place
    /// during the open frame (either wire `define_at_with_budget` or ephemeral in-place reuse).
    pub(crate) redefined_live: bool,
    scratch: Vec<u32>,
    child_scratch: Vec<ResourceId>,
    old_children_scratch: Vec<ResourceId>,
    work_stack: Vec<ResourceId>,
    visit_marks: Vec<u32>,
    visit_epoch: u32,
}

impl Default for ResourceStore {
    fn default() -> Self {
        Self {
            entries: vec![Entry::default()],
            words: SpanPool::default(),
            children: SpanPool::default(),
            dedup: FxHashMap::default(),
            shared_bytes: FxHashMap::default(),
            free: VecDeque::new(),
            pending_free: Vec::new(),
            defined: Vec::new(),
            released: Vec::new(),
            redefined_live: false,
            scratch: Vec::new(),
            child_scratch: Vec::new(),
            old_children_scratch: Vec::new(),
            work_stack: Vec::new(),
            visit_marks: Vec::new(),
            visit_epoch: 0,
        }
    }
}

impl ResourceStore {
    /// Whole contiguous payload word slab (publishable zero-copy).
    #[inline(always)]
    pub fn word_slab(&self) -> &[u32] {
        self.words.data()
    }

    /// Returns the zero-copy `(byte_off, byte_len)` of a validated [`TextRes`] inside
    /// `words_as_le_bytes(self.word_slab())`, or `(0, 0)` when `id` is `NONE`, missing, invalid,
    /// or empty.
    #[inline]
    pub fn text_res_byte_range(&self, id: ResourceId) -> (u32, u32) {
        let Some(view) = self.get::<TextRes>(id) else {
            return (0, 0);
        };
        let byte_len = view.len();
        if byte_len == 0 {
            return (0, 0);
        }
        let Some(e) = self.entry(id) else {
            return (0, 0);
        };
        let Some(byte_off) = e.span.off().checked_add(1).and_then(|w| w.checked_mul(4)) else {
            return (0, 0);
        };
        (byte_off, byte_len as u32)
    }

    /// Number of live `u32` words currently occupied in the payload slab.
    #[inline(always)]
    pub fn words_live(&self) -> usize {
        self.words.live()
    }

    /// Number of live child `ResourceId` edges currently occupied in the child slab.
    #[inline(always)]
    pub fn child_edges_live(&self) -> usize {
        self.children.live()
    }

    #[inline(always)]
    pub(crate) fn entry(&self, id: ResourceId) -> Option<&Entry> {
        let i = id.index();
        if i == 0 {
            return None;
        }
        let e = self.entries.get(i)?;
        ((e.flags & RES_OCCUPIED) != 0 && e.generation == id.generation()).then_some(e)
    }

    #[inline(always)]
    pub(crate) fn entry_mut(&mut self, id: ResourceId) -> Option<&mut Entry> {
        let i = id.index();
        if i == 0 {
            return None;
        }
        let e = self.entries.get_mut(i)?;
        ((e.flags & RES_OCCUPIED) != 0 && e.generation == id.generation()).then_some(e)
    }

    fn slot(&mut self) -> Option<ResourceId> {
        while let Some(i) = self.free.pop_front() {
            if let Some(e) = self.entries.get_mut(i as usize) {
                let was_in_free = e.flags & RES_IN_FREE != 0;
                e.flags &= !RES_IN_FREE;
                if was_in_free
                    && e.refs == 0
                    && (e.flags & (RES_OCCUPIED | RES_PENDING_FREE)) == 0
                {
                    return Some(ResourceId::new(i, e.generation));
                }
            }
        }
        if self.entries.len() > ResourceId::MAX_INDEX as usize {
            return None;
        }
        let next = self.entries.len() as u32;
        self.entries.push(Entry::default());
        Some(ResourceId::new(next, 0))
    }

    /// Adds a reference to `id`. When `refs` transitions `0 -> 1` on a wire-defined resource with
    /// children, iteratively retains all transitive child resources.
    pub fn retain(&mut self, id: ResourceId) {
        let Some(e) = self.entry_mut(id) else {
            return;
        };
        if e.refs > 0 {
            debug_assert!(e.refs < u32::MAX, "ResourceStore: refcount saturated");
            e.refs = e.refs.saturating_add(1);
            return;
        }
        // Slow path: `0 -> 1` transition may need to retain transitive children iteratively.
        self.work_stack.clear();
        self.work_stack.push(id);
        while let Some(cur) = self.work_stack.pop() {
            let Some(entry) = self.entry_mut(cur) else {
                continue;
            };
            let was_zero = entry.refs == 0;
            debug_assert!(entry.refs < u32::MAX, "ResourceStore: refcount saturated");
            entry.refs = entry.refs.saturating_add(1);
            if was_zero && (entry.flags & RES_CHILDREN_HELD) == 0 {
                entry.flags |= RES_CHILDREN_HELD;
                let kids = entry.children;
                if !kids.is_empty() {
                    self.work_stack.extend_from_slice(self.children.get(kids));
                }
            }
        }
    }

    /// Drops a reference iteratively; when `refs` reaches `0`, cascades releases to transitive
    /// children and schedules slot/span recycling at the next frame boundary.
    pub fn release(&mut self, id: ResourceId) {
        if id.is_none() {
            return;
        }
        if let Some(e) = self.entry_mut(id)
            && e.refs > 1
            && e.refs < u32::MAX
        {
            e.refs -= 1;
            return;
        }
        self.work_stack.clear();
        self.work_stack.push(id);
        while let Some(cur) = self.work_stack.pop() {
            let idx = cur.index();
            if idx == 0 {
                continue;
            }
            let Some(e) = self.entries.get_mut(idx) else {
                continue;
            };
            if (e.flags & RES_OCCUPIED) == 0 || e.generation != cur.generation() {
                continue;
            }
            debug_assert!(e.refs > 0, "resource {cur:?} over-released");
            if e.refs == 0 || e.refs == u32::MAX {
                continue;
            }
            e.refs -= 1;
            if e.refs == 0 {
                self.shared_bytes.remove(&cur);
                if (e.flags & RES_EPHEMERAL) == 0
                    && self.dedup.get(&(e.kind.0, e.hash)).copied() == Some(cur)
                {
                    self.dedup.remove(&(e.kind.0, e.hash));
                }
                if (e.flags & RES_PENDING_FREE) == 0 {
                    e.flags |= RES_PENDING_FREE;
                    self.pending_free.push(cur.index() as u32);
                }
                if (e.flags & RES_CREATED_THIS_FRAME) == 0
                    && (e.flags & RES_RELEASED_THIS_FRAME) == 0
                {
                    e.flags |= RES_RELEASED_THIS_FRAME;
                    self.released.push(cur);
                }
                if (e.flags & RES_CHILDREN_HELD) != 0 {
                    e.flags &= !RES_CHILDREN_HELD;
                    let kids = e.children;
                    if !kids.is_empty() {
                        self.work_stack.extend_from_slice(self.children.get(kids));
                    }
                }
            }
        }
    }

    /// Zero-copy typed view over `id`'s flat `u32` words (wire entries validate once & cache).
    #[inline]
    pub fn get<R: FlatResource>(&self, id: ResourceId) -> Option<R::View<'_>> {
        let e = self.entry(id)?;
        if e.kind != R::KIND { return None; }
        let words = self.words.get(e.span);
        let tid = TypeId::of::<R>();
        if let Some(&cached) = e.validated_type.get() {
            if cached != tid { return None; }
        } else if !self.validate_wire_entry::<R>(e, words) || *e.validated_type.get_or_init(|| tid) != tid {
            return None;
        }
        Some(R::view(ValidatedWords::new_unchecked(words)))
    }

    #[cold]
    fn validate_wire_entry<R: FlatResource>(&self, e: &Entry, words: &[u32]) -> bool {
        if !R::validate(words) { return false; }
        let tracked = self.children.get(e.children);
        let mut ok = true;
        R::child_resources(words, &mut |cid| {
            if !cid.is_none() && (tracked.binary_search(&cid).is_err() || !self.is_defined(cid)) {
                ok = false;
            }
        });
        ok
    }

    /// Retained zero-copy `Arc<[u8]>` attached to live resource `id`, if any.
    #[inline]
    pub fn shared_bytes(&self, id: ResourceId) -> Option<Arc<[u8]>> {
        self.is_live(id)
            .then(|| self.shared_bytes.get(&id).cloned())
            .flatten()
    }

    /// Raw flat `u32` words of `id` (if occupied with matching generation).
    #[inline]
    pub fn raw_words(&self, id: ResourceId) -> Option<&[u32]> {
        Some(self.words.get(self.entry(id)?.span))
    }

    /// Little-endian byte view of `id`'s flat words (`None` for released/recycled/stale ids).
    #[inline]
    pub fn payload_bytes(&self, id: ResourceId) -> Option<&[u8]> {
        let e = self.entry(id)?;
        (e.refs > 0).then(|| words_as_le_bytes(self.words.get(e.span)))
    }

    /// Sorted, deduplicated child [`ResourceId`] dependencies owned by `id`.
    #[inline]
    pub fn children_of(&self, id: ResourceId) -> &[ResourceId] {
        self.entry(id).map_or(&[], |e| self.children.get(e.children))
    }

    /// Returns the `FlatResource::KIND` key of `id`, or `None` if `id` is free or stale.
    pub fn kind(&self, id: ResourceId) -> Option<Key64> { self.entry(id).map(|e| e.kind) }

    /// Returns `true` if `id` is live (`refs > 0` with matching generation).
    #[inline]
    pub fn is_live(&self, id: ResourceId) -> bool { self.entry(id).is_some_and(|e| e.refs > 0) }

    /// Returns `true` iff `id` is live (`refs > 0`, matching generation) and compatible with `R`.
    #[inline]
    pub fn is_live_of<R: FlatResource>(&self, id: ResourceId) -> bool {
        self.entry(id).is_some_and(|e| {
            e.refs > 0 && e.kind == R::KIND && e.validated_type.get().is_none_or(|&t| t == TypeId::of::<R>())
        })
    }

    /// Returns `true` iff `id` is live (`refs > 0`, matching generation) with `kind`.
    #[inline]
    pub fn is_live_with_kind(&self, id: ResourceId, kind: Key64) -> bool {
        self.entry(id).is_some_and(|e| e.refs > 0 && e.kind == kind)
    }

    /// Number of live resources.
    pub fn live(&self) -> usize {
        self.entries.iter().filter(|e| (e.flags & RES_OCCUPIED) != 0 && e.refs > 0).count()
    }

    /// Allocated capacity of `entries` (slots), used for capacity-exact `SessionBudget` checks.
    #[inline]
    pub(crate) fn entries_cap(&self) -> usize {
        self.entries.capacity()
    }

    /// Resets all resources while retaining bounded backing slab allocations (`entries`, `words`,
    /// `children`) and shrinking post-spike non-slab bookkeeping/scratch containers back within
    /// steady-state bounds.
    pub(crate) fn clear_keep_capacity(
        &mut self,
        max_keep_entries: usize,
        max_keep_words: usize,
        max_keep_children: usize,
    ) {
        const MAX_KEEP_SCRATCH: usize = 4_096;
        if self.entries.capacity() > max_keep_entries {
            self.entries = vec![Entry::default()];
        } else {
            self.entries.truncate(1);
            if let Some(slot0) = self.entries.get_mut(0) {
                *slot0 = Entry::default();
            } else {
                self.entries.push(Entry::default());
            }
        }
        self.words.clear_keep_capacity(max_keep_words);
        self.children.clear_keep_capacity(max_keep_children);
        if self.dedup.capacity() > MAX_KEEP_SCRATCH {
            self.dedup = FxHashMap::default();
        } else {
            self.dedup.clear();
        }
        if self.shared_bytes.capacity() > MAX_KEEP_SCRATCH {
            self.shared_bytes = FxHashMap::default();
        } else {
            self.shared_bytes.clear();
        }
        if self.free.capacity() > MAX_KEEP_SCRATCH {
            self.free = VecDeque::new();
        } else {
            self.free.clear();
        }
        fn clear_vec_bounded<T>(v: &mut Vec<T>, max_keep: usize) {
            v.clear();
            if v.capacity() > max_keep {
                v.shrink_to_fit();
            }
        }
        clear_vec_bounded(&mut self.pending_free, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.defined, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.released, MAX_KEEP_SCRATCH);
        self.redefined_live = false;
        clear_vec_bounded(&mut self.scratch, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.child_scratch, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.old_children_scratch, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.work_stack, MAX_KEEP_SCRATCH);
        clear_vec_bounded(&mut self.visit_marks, MAX_KEEP_SCRATCH);
        self.visit_epoch = 0;
    }
}
