//! Non-reloaded, generation-tagged Direct-First async completion slab ([`DirectAsyncSlab`]).
//!
//! - Stores **zero pointers into reloaded app `.dylib`s** when routing to a `SurfaceRuntime` —
//!   only POD metadata (`SurfaceToken`, `local_req_id`, host `cancel_fn`/`cancel_ctx`), an
//!   `Arc<DirectSurfaceQueue>`, and an optional [`HostOpsKeepAlive`] lease pinning the host ops
//!   table across async cancellation.
//! - Encodes `request_id: u64 = (generation << 20) | (slot_idx + 1)` (never `0`), guaranteeing
//!   O(1) exactly-once completion, atomic stale/duplicate rejection, TOCTOU-free surface-token
//!   allocation gating, and host cancellation strictly outside the slab mutex.
//! - Enforces Delta 2.2: a corrupt `(NULL, len > 0)` or `len > isize::MAX` slice from a foreign
//!   host is rewritten to `(NvModStatus::Codec, &[])` instead of silently becoming an empty `Ok`.

use core::ffi::c_void;
use std::sync::{Arc, Mutex, OnceLock};

use nativeview_abi::{BytesSinkError, HostOpsKeepAlive, NvDirectCancelFn, NvModStatus, SurfaceToken};

use crate::direct::event_hub::{DirectCompletion, DirectSurfaceQueue};
use crate::direct::small_bytes::SmallBytes;

const SLOT_BITS: u32 = 20;
const SLOT_MASK: u64 = (1u64 << SLOT_BITS) - 1;
const MAX_SLOTS: usize = SLOT_MASK as usize;
const MAX_GEN: u64 = (1u64 << (64 - SLOT_BITS)) - 1;

#[inline]
const fn encode_request_id(slot_idx: usize, generation: u64) -> u64 {
    ((generation & MAX_GEN) << SLOT_BITS) | ((slot_idx as u64 + 1) & SLOT_MASK)
}

#[inline]
const fn decode_request_id(request_id: u64) -> Option<(usize, u64)> {
    let raw_slot = request_id & SLOT_MASK;
    let generation = request_id >> SLOT_BITS;
    if raw_slot == 0 || generation == 0 {
        return None;
    }
    Some(((raw_slot - 1) as usize, generation))
}

#[derive(Clone, Copy)]
struct SendCancelCtx(*mut c_void);

// SAFETY: Host `cancel_ctx` pointers belong to non-reloaded host backends and are synchronized by
// the host across threads per `NvDirectCancelFn` (and pinned by `HostOpsKeepAlive` when registered).
unsafe impl Send for SendCancelCtx {}
// SAFETY: Shared references never dereference the opaque pointer.
unsafe impl Sync for SendCancelCtx {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotState {
    Free,
    Live,
}

type InlineCallback = Box<dyn FnOnce(u64, i32, Result<&[u8], BytesSinkError>) + Send>;

enum DirectTarget {
    Surface {
        token: SurfaceToken,
        queue: Arc<DirectSurfaceQueue>,
        local_req_id: u64,
    },
    Inline(InlineCallback),
}

struct AsyncSlot {
    generation: u64,
    state: SlotState,
    target: Option<DirectTarget>,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: SendCancelCtx,
    keep_alive: Option<HostOpsKeepAlive>,
}

struct SlabInner {
    slots: Vec<AsyncSlot>,
    free_list: Vec<usize>,
    active_surfaces: Vec<SurfaceToken>,
    next_gen: u64,
    live_count: usize,
}

impl SlabInner {
    fn new() -> Self {
        Self {
            slots: Vec::with_capacity(64),
            free_list: Vec::with_capacity(64),
            active_surfaces: Vec::with_capacity(8),
            next_gen: 1,
            live_count: 0,
        }
    }

    fn bump_gen(&mut self) -> u64 {
        let g = self.next_gen;
        self.next_gen = if g >= MAX_GEN { 1 } else { g + 1 };
        g
    }

    fn alloc_slot(
        &mut self,
        target: DirectTarget,
        cancel_fn: Option<NvDirectCancelFn>,
        cancel_ctx: *mut c_void,
        keep_alive: Option<HostOpsKeepAlive>,
    ) -> u64 {
        let generation = self.bump_gen();
        let slot_idx = if let Some(idx) = self.free_list.pop() {
            let slot = &mut self.slots[idx];
            slot.generation = generation;
            slot.state = SlotState::Live;
            slot.target = Some(target);
            slot.cancel_fn = cancel_fn;
            slot.cancel_ctx = SendCancelCtx(cancel_ctx);
            slot.keep_alive = keep_alive;
            idx
        } else {
            if self.slots.len() >= MAX_SLOTS {
                return 0;
            }
            let idx = self.slots.len();
            self.slots.push(AsyncSlot {
                generation,
                state: SlotState::Live,
                target: Some(target),
                cancel_fn,
                cancel_ctx: SendCancelCtx(cancel_ctx),
                keep_alive,
            });
            idx
        };
        self.live_count += 1;
        encode_request_id(slot_idx, generation)
    }

    fn free_slot(&mut self, slot_idx: usize) -> Option<HostOpsKeepAlive> {
        let slot = &mut self.slots[slot_idx];
        slot.state = SlotState::Free;
        slot.target = None;
        slot.cancel_fn = None;
        slot.cancel_ctx = SendCancelCtx(core::ptr::null_mut());
        let ka = slot.keep_alive.take();
        self.free_list.push(slot_idx);
        self.live_count = self.live_count.saturating_sub(1);
        ka
    }
}

struct PendingCancel {
    cancel_fn: NvDirectCancelFn,
    cancel_ctx: SendCancelCtx,
    token: SurfaceToken,
    request_id: u64,
    _keep_alive: Option<HostOpsKeepAlive>,
}

impl PendingCancel {
    #[inline]
    fn invoke(self) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: Non-reloaded host registered `cancel_fn` + `cancel_ctx`, and `_keep_alive`
            // keeps registered Rust-owned / leased host ops alive across this invocation.
            unsafe { (self.cancel_fn)(self.cancel_ctx.0, self.token, self.request_id) };
        }));
        drop(self._keep_alive);
    }
}

/// Non-reloaded process-wide async request slab routing host completions to live surface queues
/// and cancelling in-flight host work cleanly on hot reload or teardown.
pub struct DirectAsyncSlab {
    inner: Mutex<SlabInner>,
}

impl DirectAsyncSlab {
    /// Process-global slab used by `SurfaceRuntime` and `nv_runtime_direct_async_done`.
    #[inline]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DirectAsyncSlab> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    #[must_use]
    pub fn new() -> Self {
        let inner = Mutex::new(SlabInner::new());
        drop(inner.lock());
        Self { inner }
    }

    /// Marks `token` as an active surface generation eligible to allocate async slots.
    pub fn register_surface(&self, token: SurfaceToken) -> bool {
        let token = token.canonicalize();
        if token.is_null() {
            return false;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.active_surfaces.contains(&token) {
            guard.active_surfaces.push(token);
        }
        true
    }

    /// Atomically verifies `token` is still registered and allocates a generation-tagged
    /// `request_id` (`0` on null/invalidated token or slab exhaustion), closing any TOCTOU window
    /// with concurrent [`Self::invalidate_surface`].
    pub fn alloc_surface_slot(
        &self,
        token: SurfaceToken,
        queue: Arc<DirectSurfaceQueue>,
        local_req_id: u64,
        cancel_fn: Option<NvDirectCancelFn>,
        cancel_ctx: *mut c_void,
        keep_alive: Option<HostOpsKeepAlive>,
    ) -> u64 {
        let token = token.canonicalize();
        if token.is_null() {
            return 0;
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if !guard.active_surfaces.contains(&token) {
            return 0;
        }
        guard.alloc_slot(
            DirectTarget::Surface {
                token,
                queue,
                local_req_id,
            },
            cancel_fn,
            cancel_ctx,
            keep_alive,
        )
    }

    /// Allocates a generation-tagged `request_id` for a standalone non-reloaded caller.
    pub fn alloc_inline_slot(
        &self,
        on_done: impl FnOnce(u64, i32, Result<&[u8], BytesSinkError>) + Send + 'static,
        cancel_fn: Option<NvDirectCancelFn>,
        cancel_ctx: *mut c_void,
    ) -> u64 {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.alloc_slot(
            DirectTarget::Inline(Box::new(on_done)),
            cancel_fn,
            cancel_ctx,
            None,
        )
    }

    /// Completes `request_id` at most once from ANY thread.
    ///
    /// Returns `true` iff `request_id` matched a live slot and was delivered; stale, cancelled,
    /// unknown, or duplicate IDs return `false` immediately.
    pub fn complete(
        &self,
        request_id: u64,
        status: i32,
        payload: Result<&[u8], BytesSinkError>,
    ) -> bool {
        let Some((slot_idx, generation)) = decode_request_id(request_id) else {
            return false;
        };
        let (target, keep_alive) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(slot) = guard.slots.get_mut(slot_idx) else {
                return false;
            };
            if slot.state != SlotState::Live || slot.generation != generation {
                return false;
            }
            let target = slot.target.take();
            let ka = guard.free_slot(slot_idx);
            (target, ka)
        };

        let Some(target) = target else {
            drop(keep_alive);
            return false;
        };
        match target {
            DirectTarget::Surface {
                queue,
                local_req_id,
                ..
            } => {
                // Delta 2.2: corrupt `(NULL, >0)` or `> isize::MAX` slices MUST surface as `Codec`.
                let (effective_status, bytes) = match payload {
                    Ok(b) => (status, SmallBytes::<64>::from_slice(b)),
                    Err(_) => (NvModStatus::Codec.as_i32(), SmallBytes::<64>::EMPTY),
                };
                queue.push_completion(DirectCompletion {
                    local_req_id,
                    status: effective_status,
                    payload: bytes,
                });
            }
            DirectTarget::Inline(callback) => {
                let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    callback(request_id, status, payload);
                }));
            }
        }
        drop(keep_alive);
        true
    }

    /// Cancels `request_id` if still live, invoking its host `cancel_fn` strictly OUTSIDE the slab
    /// mutex. Returns `true` iff the slot was live.
    pub fn cancel(&self, request_id: u64) -> bool {
        self.cancel_inner(None, request_id)
    }

    /// Cancels `request_id` iff `expected_token` is currently active and owns `request_id`
    /// (preventing cross-surface or post-deactivation cancellation).
    pub fn cancel_for_surface(&self, expected_token: SurfaceToken, request_id: u64) -> bool {
        let token = expected_token.canonicalize();
        if token.is_null() {
            return false;
        }
        self.cancel_inner(Some(token), request_id)
    }

    fn cancel_inner(&self, required_owner: Option<SurfaceToken>, request_id: u64) -> bool {
        let Some((slot_idx, generation)) = decode_request_id(request_id) else {
            return false;
        };
        let (pending, dropped_target, dropped_ka) = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(owner) = required_owner
                && !guard.active_surfaces.contains(&owner)
            {
                return false;
            }
            let Some(slot) = guard.slots.get_mut(slot_idx) else {
                return false;
            };
            if slot.state != SlotState::Live || slot.generation != generation {
                return false;
            }
            if let Some(owner) = required_owner {
                let matches_owner =
                    matches!(slot.target, Some(DirectTarget::Surface { token: t, .. }) if t == owner);
                if !matches_owner {
                    return false;
                }
            }
            let target = slot.target.take();
            let token = match &target {
                Some(DirectTarget::Surface { token, .. }) => *token,
                _ => SurfaceToken::NULL,
            };
            let cancel_fn = slot.cancel_fn;
            let cancel_ctx = slot.cancel_ctx;
            let ka = guard.free_slot(slot_idx);
            let (pending, leftover_ka) = match cancel_fn {
                Some(f) => (
                    Some(PendingCancel {
                        cancel_fn: f,
                        cancel_ctx,
                        token,
                        request_id,
                        _keep_alive: ka,
                    }),
                    None,
                ),
                None => (None, ka),
            };
            (pending, target, leftover_ka)
        };
        drop(dropped_target);
        if let Some(cancel) = pending {
            cancel.invoke();
        }
        drop(dropped_ka);
        true
    }

    /// Removes `token` from active surfaces and invalidates every live slot belonging to `token`,
    /// releasing the slab mutex BEFORE invoking every collected host `cancel_fn` while holding any
    /// associated [`HostOpsKeepAlive`] lease.
    ///
    /// Returns the number of live slots invalidated.
    pub fn invalidate_surface(&self, token: SurfaceToken) -> usize {
        let token = token.canonicalize();
        if token.is_null() {
            return 0;
        }
        let mut cancels = Vec::new();
        let mut dropped_targets = Vec::new();
        let mut dropped_kas = Vec::new();
        let invalidated = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.active_surfaces.retain(|&t| t != token);
            let mut matched = Vec::new();
            for (idx, slot) in guard.slots.iter().enumerate() {
                if slot.state == SlotState::Live
                    && matches!(slot.target, Some(DirectTarget::Surface { token: t, .. }) if t == token)
                {
                    matched.push(idx);
                }
            }
            for idx in &matched {
                let (req_id, cancel_fn, cancel_ctx, target) = {
                    let slot = &mut guard.slots[*idx];
                    (
                        encode_request_id(*idx, slot.generation),
                        slot.cancel_fn,
                        slot.cancel_ctx,
                        slot.target.take(),
                    )
                };
                let ka = guard.free_slot(*idx);
                if let Some(cancel_fn) = cancel_fn {
                    cancels.push(PendingCancel {
                        cancel_fn,
                        cancel_ctx,
                        token,
                        request_id: req_id,
                        _keep_alive: ka,
                    });
                } else if let Some(ka) = ka {
                    dropped_kas.push(ka);
                }
                if let Some(t) = target {
                    dropped_targets.push(t);
                }
            }
            matched.len()
        };
        drop(dropped_targets);
        for cancel in cancels {
            cancel.invoke();
        }
        drop(dropped_kas);
        invalidated
    }

    /// Number of currently live in-flight async slots.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .live_count
    }
}

impl Default for DirectAsyncSlab {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nativeview_abi::{BytesSinkError, NvModStatus, SurfaceId, SurfaceToken};

    use super::DirectAsyncSlab;
    use crate::direct::event_hub::DirectSurfaceQueue;
    use crate::wake::WakeBridge;

    #[test]
    fn request_id_roundtrip_and_duplicate_rejection() {
        let slab = DirectAsyncSlab::new();
        let called = Arc::new(AtomicUsize::new(0));
        let called_c = Arc::clone(&called);
        let req_id = slab.alloc_inline_slot(
            move |_id, status, payload| {
                assert_eq!(status, 0);
                assert_eq!(payload, Ok(&b"hello"[..]));
                called_c.fetch_add(1, Ordering::Relaxed);
            },
            None,
            core::ptr::null_mut(),
        );
        assert_ne!(req_id, 0);
        assert_eq!(slab.live_count(), 1);
        assert!(slab.complete(req_id, 0, Ok(b"hello")));
        assert_eq!(slab.live_count(), 0);
        assert!(!slab.complete(req_id, 0, Ok(b"duplicate")));
        assert!(!slab.cancel(req_id));
        assert_eq!(called.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn invalidate_surface_blocks_post_invalidation_alloc_and_cross_surface_cancel() {
        static CANCEL_COUNT: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn on_cancel(
            ctx: *mut core::ffi::c_void,
            _token: SurfaceToken,
            req_id: u64,
        ) {
            CANCEL_COUNT.fetch_add(1, Ordering::Relaxed);
            // Re-entrantly touch the slab to prove lock was released before `cancel_fn`.
            // SAFETY: Test passed a live pinned `Box<DirectAsyncSlab>` pointer as `cancel_ctx`.
            let slab = unsafe { &*(ctx.cast::<DirectAsyncSlab>()) };
            assert!(!slab.complete(req_id, 0, Ok(b"late")));
        }

        CANCEL_COUNT.store(0, Ordering::Relaxed);
        let slab = Box::new(DirectAsyncSlab::new());
        let slab_ptr = (&*slab as *const DirectAsyncSlab).cast_mut().cast();
        let wake = Arc::new(WakeBridge::new());
        let q = Arc::new(DirectSurfaceQueue::new(wake));
        let tok_a = SurfaceToken::new(SurfaceId::ROOT, 1);
        let tok_b = SurfaceToken::new(SurfaceId::ROOT, 2);
        assert!(slab.register_surface(tok_a));
        assert!(slab.register_surface(tok_b));

        let r1 = slab.alloc_surface_slot(tok_a, Arc::clone(&q), 10, Some(on_cancel), slab_ptr, None);
        let r2 = slab.alloc_surface_slot(tok_a, Arc::clone(&q), 11, Some(on_cancel), slab_ptr, None);
        assert_ne!(r1, 0);
        assert_ne!(r2, 0);
        // Cross-surface cancel MUST be rejected.
        assert!(!slab.cancel_for_surface(tok_b, r1));
        assert_eq!(slab.live_count(), 2);

        assert_eq!(slab.invalidate_surface(tok_a), 2);
        assert_eq!(CANCEL_COUNT.load(Ordering::Relaxed), 2);
        // Post-invalidation alloc for `tok_a` MUST be rejected atomically (TOCTOU closed).
        assert_eq!(
            slab.alloc_surface_slot(tok_a, Arc::clone(&q), 12, Some(on_cancel), slab_ptr, None),
            0
        );
        assert!(!slab.complete(r1, 0, Ok(b"too-late")));
        assert!(!slab.complete(r2, 0, Err(BytesSinkError::CorruptSlice { len: 4 })));
        assert_eq!(slab.live_count(), 0);
    }

    #[test]
    fn corrupt_slice_on_surface_completion_rewrites_to_codec_status() {
        let slab = DirectAsyncSlab::new();
        let wake = Arc::new(WakeBridge::new());
        let q = Arc::new(DirectSurfaceQueue::new(wake));
        let token = SurfaceToken::new(SurfaceId::ROOT, 3);
        assert!(slab.register_surface(token));
        let req_id = slab.alloc_surface_slot(token, Arc::clone(&q), 77, None, core::ptr::null_mut(), None);
        assert!(slab.complete(req_id, 0, Err(BytesSinkError::CorruptSlice { len: 16 })));
        assert!(q.has_queued());
        struct Probe(Option<(u64, i32, Vec<u8>)>);
        impl crate::app::RuntimeApp for Probe {
            fn render_frame(&mut self, _: nativeview_abi::FrameId) -> crate::app::AppFrame<'_> {
                crate::app::AppFrame::Clean
            }
            fn dispatch_events(&mut self, _: nativeview_abi::ValidatedEvents<'_>) -> bool {
                false
            }
            fn dispatch_direct_completion(&mut self, local_req_id: u64, status: i32, payload: &[u8]) -> bool {
                self.0 = Some((local_req_id, status, payload.to_vec()));
                true
            }
        }
        let mut probe = Probe(None);
        let mut scratch = crate::direct::event_hub::DirectDrainScratch::default();
        let (dirtied, more) = q.drain_into_app(&mut scratch, &mut probe);
        assert!(dirtied && !more);
        assert_eq!(probe.0, Some((77, NvModStatus::Codec.as_i32(), Vec::new())));
    }
}
