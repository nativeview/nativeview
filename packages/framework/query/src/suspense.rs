//! Framework-agnostic streaming suspense slot allocation, per-boundary [`BoundaryQuerySet`]
//! handle attribution, nested-SSR [`InDeferredSuspense`] guard, and generic
//! [`SsrBoundaryRegistry<C>`] used by `nativeview-query-view`.

use core::cell::RefCell;
use std::rc::Rc;

use crate::erased::ErasedQueryClient;
use crate::QueryHandle;

/// Sanitizes an explicit boundary `id` to safe ASCII `[A-Za-z0-9_-]` characters matching
/// `nativeview-backend-web`'s Declarative Shadow DOM `<slot>` naming contract, stripping leading `_`
/// (reserved for auto IDs, see [`SuspenseIdAllocator`]).
pub fn sanitize_slot_id(raw: Option<&str>) -> Option<String> {
    let clean: String = raw?
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .skip_while(|&c| c == '_')
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// Shared `<QuerySuspense>` ID allocator used by both server ([`SsrBoundaryRegistry`]) and client
/// bridges so both assign identical `data-nv-suspense` IDs in render order. Auto IDs (`_s0`,
/// `_s1`, ...) start with `_`, which sanitized explicit IDs never do, keeping the namespaces
/// disjoint by construction.
#[derive(Debug, Default)]
pub struct SuspenseIdAllocator {
    next_auto: u32,
}

impl SuspenseIdAllocator {
    /// Returns the sanitized `explicit_id` when valid, or allocates the next `_sN` auto ID.
    pub fn allocate(&mut self, explicit_id: Option<&str>) -> String {
        if let Some(clean) = sanitize_slot_id(explicit_id) {
            return clean;
        }
        let id = format!("_s{}", self.next_auto);
        self.next_auto = self.next_auto.wrapping_add(1);
        id
    }
}

#[derive(Default)]
struct BoundaryQuerySetInner {
    live: Vec<(QueryHandle, u32)>,
    errored: Vec<QueryHandle>,
    suspended: Vec<QueryHandle>,
}

/// Context provided inside a query suspense boundary so query hooks record every [`QueryHandle`]
/// belonging strictly to THAT boundary (zero sibling leakage during per-boundary SSR delta
/// dehydration).
#[derive(Clone, Default)]
pub struct BoundaryQuerySet(Rc<RefCell<BoundaryQuerySetInner>>);

impl BoundaryQuerySet {
    /// Creates an empty per-boundary query handle set.
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one live hook's reference to `handle`.
    pub fn record(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        match inner.live.iter_mut().find(|(h, _)| *h == handle) {
            Some((_, refs)) => *refs = refs.saturating_add(1),
            None => inner.live.push((handle, 1)),
        }
    }

    /// Drops one live hook's reference to `handle` (key switch or unmount), removing it once no
    /// live hook in this boundary reads it.
    pub fn forget(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if let Some(pos) = inner.live.iter().position(|(h, _)| *h == handle) {
            inner.live[pos].1 -= 1;
            if inner.live[pos].1 == 0 {
                inner.live.swap_remove(pos);
            }
        }
    }

    /// Retains `handle` in the boundary's caught-error set when a suspended query throws into an
    /// error boundary.
    pub fn retain_errored(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if !inner.errored.contains(&handle) {
            inner.errored.push(handle);
        }
    }

    /// Snapshots every currently live handle in this boundary into the caught-error set before
    /// an error boundary disposes its children.
    pub fn retain_live_as_errored(&self) {
        let mut inner = self.0.borrow_mut();
        let live_len = inner.live.len();
        for i in 0..live_len {
            let handle = inner.live[i].0;
            if !inner.errored.contains(&handle) {
                inner.errored.push(handle);
            }
        }
    }

    /// Removes `handle` from the caught-error set once a hook in this boundary resolves `Ok(_)`.
    pub fn clear_errored_handle(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if let Some(pos) = inner.errored.iter().position(|&h| h == handle) {
            inner.errored.swap_remove(pos);
        }
    }

    /// Clears all boundary-caught errored handles after error-boundary reset invalidates them.
    pub fn clear_errored(&self) {
        self.0.borrow_mut().errored.clear();
    }

    /// Records that `handle` actually suspended this boundary (acquired a `SuspendGuard`),
    /// distinguishing genuinely suspended handles from already-settled handles merely read inside
    /// the same boundary.
    pub fn mark_suspended(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if !inner.suspended.contains(&handle) {
            inner.suspended.push(handle);
        }
    }

    /// Removes `handle` from the suspended set once it settles on a subsequent render pass while
    /// a sibling query keeps this boundary suspended.
    pub fn unmark_suspended(&self, handle: QueryHandle) {
        let mut inner = self.0.borrow_mut();
        if let Some(pos) = inner.suspended.iter().position(|&h| h == handle) {
            inner.suspended.swap_remove(pos);
        }
    }

    /// Returns a snapshot of the [`QueryHandle`]s that actually suspended this boundary.
    pub fn suspended_handles(&self) -> Vec<QueryHandle> {
        self.0.borrow().suspended.clone()
    }

    /// Returns a deduplicated snapshot of all live and boundary-caught errored [`QueryHandle`]s.
    pub fn handles(&self) -> Vec<QueryHandle> {
        let inner = self.0.borrow();
        let mut out = Vec::with_capacity(inner.live.len() + inner.errored.len());
        for &(h, _) in &inner.live {
            out.push(h);
        }
        for &h in &inner.errored {
            if !out.contains(&h) {
                out.push(h);
            }
        }
        out
    }

    /// Invalidates every attributed handle on `client` (if present) and clears the errored set.
    pub fn invalidate_on_client(&self, client: Option<&ErasedQueryClient>) {
        let list = self.handles();
        if let Some(c) = client
            && !list.is_empty()
        {
            c.invalidate_handles(&list);
        }
        self.clear_errored();
    }

    /// Whether `self` and `other` are the same boundary.
    #[inline]
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

/// Single-hook attribution slot pairing at most one `(BoundaryQuerySet, QueryHandle)` reference.
#[derive(Default)]
pub struct BoundaryHookRecord(Option<(BoundaryQuerySet, QueryHandle)>);

impl BoundaryHookRecord {
    /// Creates an empty hook attribution record.
    #[inline]
    pub const fn new() -> Self {
        Self(None)
    }

    /// Moves this hook's single boundary reference to `handle` in `set`.
    pub fn record(&mut self, set: BoundaryQuerySet, handle: QueryHandle) {
        if self
            .0
            .as_ref()
            .is_some_and(|(s, h)| *h == handle && s.ptr_eq(&set))
        {
            return;
        }
        self.release();
        set.record(handle);
        self.0 = Some((set, handle));
    }

    /// Releases the currently recorded handle from its boundary, if any.
    #[inline]
    pub fn release(&mut self) {
        if let Some((set, handle)) = self.0.take() {
            set.forget(handle);
        }
    }

    /// Removes the recorded handle from its boundary's errored set, if any.
    #[inline]
    pub fn clear_errored(&self) {
        if let Some((ref set, handle)) = self.0 {
            set.clear_errored_handle(handle);
        }
    }

    /// Records the attributed handle as errored on its boundary, if any.
    #[inline]
    pub fn retain_errored(&self) {
        if let Some((ref set, handle)) = self.0 {
            set.retain_errored(handle);
        }
    }
}

/// Typed key of one registered boundary in [`SsrBoundaryRegistry`] (distinct per boundary, even
/// when two boundaries share an explicit `id`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(transparent)]
pub struct BoundaryKey(u32);

/// Context set to `true` inside an enclosing SSR query suspense boundary so nested boundaries
/// never emit unprojectable nested `StreamSlot` markers inside Declarative Shadow DOM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InDeferredSuspense(pub bool);

/// Metadata tracked per top-level streaming query suspense boundary inside [`SsrBoundaryRegistry`].
#[derive(Clone)]
pub struct SsrBoundaryEntry<C> {
    /// Sanitized Declarative Shadow DOM slot identifier for this boundary.
    pub slot_id: String,
    /// Set of [`QueryHandle`]s attributed strictly to this boundary.
    pub handles: BoundaryQuerySet,
    /// Runtime suspense context attached once the boundary suspends.
    pub suspense_ctx: Option<C>,
    /// `true` once this boundary's resolved delta chunk has been flushed to the stream.
    pub flushed: bool,
    is_pending_fn: fn(&C) -> bool,
}

impl<C> SsrBoundaryEntry<C> {
    /// Returns `true` when this boundary suspended and still has unresolved tasks.
    #[inline]
    pub fn is_pending(&self) -> bool {
        self.suspense_ctx
            .as_ref()
            .is_some_and(self.is_pending_fn)
    }

    /// Returns `true` when this boundary suspended, all its tasks have resolved, and it has not
    /// yet been flushed to the streaming response.
    #[inline]
    pub fn is_ready_to_flush(&self) -> bool {
        !self.flushed
            && self
                .suspense_ctx
                .as_ref()
                .is_some_and(|ctx| !(self.is_pending_fn)(ctx))
    }

    /// Returns a snapshot of the [`QueryHandle`]s attributed to this boundary.
    #[inline]
    pub fn query_handles(&self) -> Vec<QueryHandle> {
        self.handles.handles()
    }

    /// Returns a snapshot of the [`QueryHandle`]s that actually suspended this boundary.
    #[inline]
    pub fn suspended_query_handles(&self) -> Vec<QueryHandle> {
        self.handles.suspended_handles()
    }
}

struct SsrBoundaryRegistryInner<C> {
    ids: SuspenseIdAllocator,
    boundaries: Vec<SsrBoundaryEntry<C>>,
    is_pending_fn: fn(&C) -> bool,
}

impl<C> SsrBoundaryRegistryInner<C> {
    /// Index of the boundary streaming `slot_id`: prefer an unflushed suspended boundary (so a
    /// duplicate explicit ID that settled pre-headers never masks a sibling still streaming), else
    /// the first registered with `slot_id`.
    fn streaming_entry_pos(&self, slot_id: &str) -> Option<usize> {
        self.boundaries
            .iter()
            .position(|e| e.slot_id == slot_id && !e.flushed && e.suspense_ctx.is_some())
            .or_else(|| self.boundaries.iter().position(|e| e.slot_id == slot_id))
    }

    fn collect_pending_handles(&self) -> Vec<QueryHandle> {
        let mut out = Vec::new();
        for entry in &self.boundaries {
            if !entry.flushed && entry.suspense_ctx.is_some() {
                for h in entry.handles.suspended_handles() {
                    if !out.contains(&h) {
                        out.push(h);
                    }
                }
            }
        }
        out
    }
}

/// Server-only streaming boundary registry parameterized by UI runtime suspense context `C`.
pub struct SsrBoundaryRegistry<C> {
    inner: Rc<RefCell<SsrBoundaryRegistryInner<C>>>,
}

impl<C> Clone for SsrBoundaryRegistry<C> {
    #[inline]
    fn clone(&self) -> Self {
        Self {
            inner: Rc::clone(&self.inner),
        }
    }
}

impl<C: Clone> SsrBoundaryRegistry<C> {
    /// Creates an empty registry using `is_pending_fn` to probe `C` for unresolved tasks.
    #[inline]
    pub fn new(is_pending_fn: fn(&C) -> bool) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SsrBoundaryRegistryInner {
                ids: SuspenseIdAllocator::default(),
                boundaries: Vec::new(),
                is_pending_fn,
            })),
        }
    }

    /// Allocates a slot ID: `explicit_id` (sanitized) when valid, else the next auto `_sN`.
    pub fn allocate_slot_id(&self, explicit_id: Option<&str>) -> String {
        self.inner.borrow_mut().ids.allocate(explicit_id)
    }

    /// Registers a top-level streaming boundary with its own handle collector.
    pub fn register(&self, slot_id: String) -> (BoundaryKey, BoundaryQuerySet) {
        let mut inner = self.inner.borrow_mut();
        let key = BoundaryKey(inner.boundaries.len() as u32);
        let handles = BoundaryQuerySet::new();
        let is_pending_fn = inner.is_pending_fn;
        inner.boundaries.push(SsrBoundaryEntry {
            slot_id,
            handles: handles.clone(),
            suspense_ctx: None,
            flushed: false,
            is_pending_fn,
        });
        (key, handles)
    }

    /// Attaches the runtime suspense context observed when boundary `key` suspends.
    pub fn attach_suspense_context(&self, key: BoundaryKey, ctx: C) {
        if let Some(entry) = self.inner.borrow_mut().boundaries.get_mut(key.0 as usize) {
            entry.suspense_ctx = Some(ctx);
        }
    }

    /// Transitions from the pre-headers shell phase to the streaming phase and returns all unique
    /// [`QueryHandle`]s still streaming for the `seq=0` `StreamPending` dehydration pass.
    pub fn begin_streaming(&self) -> Vec<QueryHandle> {
        self.begin_streaming_for_slots(&[])
    }

    /// Transitions to the streaming phase while keeping every boundary listed in
    /// `pending_slot_ids` unflushed (preventing a query that settled after shell HTML emission
    /// from being prematurely marked `flushed = true` before its replacement slot streams).
    pub fn begin_streaming_for_slots(&self, pending_slot_ids: &[&str]) -> Vec<QueryHandle> {
        let mut inner = self.inner.borrow_mut();
        for entry in &mut inner.boundaries {
            if !entry.flushed
                && entry.suspense_ctx.is_some()
                && !entry.is_pending()
                && !pending_slot_ids.contains(&entry.slot_id.as_str())
            {
                entry.flushed = true;
            }
        }
        inner.collect_pending_handles()
    }

    /// Marks streaming slot `slot_id` flushed, returning `true` iff it transitioned from
    /// unflushed to flushed.
    pub fn mark_flushed(&self, slot_id: &str) -> bool {
        let mut inner = self.inner.borrow_mut();
        let Some(pos) = inner.streaming_entry_pos(slot_id) else {
            return false;
        };
        let entry = &mut inner.boundaries[pos];
        if !entry.flushed {
            entry.flushed = true;
            true
        } else {
            false
        }
    }

    /// Returns a snapshot of all registered top-level boundaries in mount order.
    pub fn boundaries(&self) -> Vec<SsrBoundaryEntry<C>> {
        self.inner.borrow().boundaries.clone()
    }

    /// Looks up the boundary streaming `slot_id` (preferring an unflushed suspended boundary).
    pub fn entry(&self, slot_id: &str) -> Option<SsrBoundaryEntry<C>> {
        let inner = self.inner.borrow();
        let pos = inner.streaming_entry_pos(slot_id)?;
        inner.boundaries.get(pos).cloned()
    }

    /// Collects all unique [`QueryHandle`]s across unflushed suspended boundaries (read-only view).
    pub fn pending_handles(&self) -> Vec<QueryHandle> {
        self.inner.borrow().collect_pending_handles()
    }
}
