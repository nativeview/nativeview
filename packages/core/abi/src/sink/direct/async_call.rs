//! Shared async direct-FFI completion primitives:
//! - [`DirectAsyncSender`] & [`DirectAsyncStartScope`]: provenance-clean, single-shot sender that
//!   enforces "`rc < 0` ⇒ `on_done` never fires" even if an async implementation panics mid-start.
//! - [`DirectStaticAsyncHub`] & [`direct_static_async_done`]: generation-tagged integer-ID async
//!   completion router (zero raw pointers across FFI) for standalone `Direct<Name>Client` calls.

use core::ffi::c_void;
use core::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::host::HostRequestId;

use super::super::async_guard::invoke_async_bytes_done;
use super::{NvAsyncBytesDone, NvModStatus};
use super::super::{sink_bytes, BytesSinkError};

/// Provenance-safe `Send` wrapper for an opaque C callback context pointer (`*mut c_void`).
#[derive(Clone, Copy)]
struct SendOpaquePtr(*mut c_void);

// SAFETY: `NvAsyncBytesDone` permits invocation from any OS thread with its paired `user_ctx`.
unsafe impl Send for SendOpaquePtr {}
// SAFETY: Shared references never dereference the opaque pointer directly.
unsafe impl Sync for SendOpaquePtr {}

/// Bit 0 of [`DirectAsyncSender`]'s shared atomic state: completion callback already fired.
const STATE_SENT: u8 = 1 << 0;
/// Bit 1 of [`DirectAsyncSender`]'s shared atomic state: synchronous start call still on stack.
const STATE_START_ACTIVE: u8 = 1 << 1;

/// Shared start-scope state coordinating [`DirectAsyncSender`] with the synchronous `catch_unwind`
/// wrapper of an exported async direct-FFI function.
pub struct DirectAsyncStartScope {
    state: Arc<AtomicU8>,
}

impl DirectAsyncStartScope {
    /// Finishes the synchronous start call: returns `NvModStatus::Ok` if the start succeeded OR
    /// if the callback already fired before a synchronous panic (preventing caller double-delivery);
    /// returns `NvModStatus::InternalError` iff the start panicked before sending any completion.
    #[must_use]
    #[inline]
    pub fn finish(self, caught: std::thread::Result<i32>) -> i32 {
        let prev = self.state.fetch_and(!STATE_START_ACTIVE, Ordering::AcqRel);
        match caught {
            Ok(rc) => rc,
            Err(payload) => {
                super::super::drop_panic_payload(payload);
                if (prev & STATE_SENT) != 0 {
                    NvModStatus::Ok.as_i32()
                } else {
                    NvModStatus::InternalError.as_i32()
                }
            }
        }
    }
}

/// Single-shot, provenance-clean sender for `NvAsyncBytesDone` callbacks used by generated
/// `export_<snake>_direct!` and `box_<snake>_host_ops` async methods.
///
/// Guarantees:
/// - `on_done` is invoked **at most once**.
/// - If the implementation panics synchronously during start *before* calling `on_done`, `Drop`
///   suppresses `Cancelled` delivery so [`DirectAsyncStartScope::finish`] can return
///   `InternalError < 0` with zero double-delivery.
/// - If the implementation drops the sender without panicking (or panics on a background thread
///   after start already returned `Ok`), `Drop` delivers `Cancelled` / `InternalError` once so
///   the caller never hangs.
pub struct DirectAsyncSender {
    done: NvAsyncBytesDone,
    ctx: SendOpaquePtr,
    request_id: HostRequestId,
    state: Arc<AtomicU8>,
}

impl DirectAsyncSender {
    /// Creates a paired `(DirectAsyncSender, DirectAsyncStartScope)` for one async C-ABI call
    /// using a single shared `Arc<AtomicU8>` state cell.
    #[must_use]
    #[inline]
    pub fn new(
        done: NvAsyncBytesDone,
        ctx: *mut c_void,
        request_id: u64,
    ) -> (Self, DirectAsyncStartScope) {
        let state = Arc::new(AtomicU8::new(STATE_START_ACTIVE));
        let sender = Self {
            done,
            ctx: SendOpaquePtr(ctx),
            request_id: HostRequestId(request_id),
            state: Arc::clone(&state),
        };
        let scope = DirectAsyncStartScope { state };
        (sender, scope)
    }

    /// Delivers `(status, bytes)` once (subsequent calls are no-ops).
    #[inline]
    pub fn send(&mut self, status: i32, bytes: &[u8]) {
        if (self.state.fetch_or(STATE_SENT, Ordering::AcqRel) & STATE_SENT) == 0 {
            // SAFETY: Caller contract of `NvAsyncBytesDone` passed into `DirectAsyncSender::new`.
            let _ = unsafe {
                invoke_async_bytes_done(
                    Some(self.done),
                    self.ctx.0,
                    self.request_id.raw(),
                    status,
                    bytes,
                )
            };
        }
    }
}

impl Drop for DirectAsyncSender {
    fn drop(&mut self) {
        let bits = self.state.load(Ordering::Acquire);
        if (bits & STATE_SENT) != 0 {
            return;
        }
        let panicking = std::thread::panicking();
        // Synchronous panic during start before any delivery: suppress `on_done` so the
        // `catch_unwind` boundary returns `InternalError < 0` and the caller handles it once.
        if panicking && (bits & STATE_START_ACTIVE) != 0 {
            return;
        }
        let code = if panicking {
            NvModStatus::InternalError.as_i32()
        } else {
            NvModStatus::Cancelled.as_i32()
        };
        self.send(code, &[]);
    }
}

// ============================================================================
// Generation-tagged integer-ID async hub for standalone `Direct<Name>Client`
// ============================================================================

const SLOT_BITS: u32 = 20;
const SLOT_MASK: u64 = (1u64 << SLOT_BITS) - 1;
const MAX_SLOTS: usize = SLOT_MASK as usize;
const MAX_GEN: u64 = (1u64 << (64 - SLOT_BITS)) - 1;

/// Packs a zero-based `slot_idx` and nonzero `generation` into a nonzero generation-tagged
/// request ID (`(generation << BITS) | (slot_idx + 1)`).
#[inline]
pub const fn encode_gen_slot_id<const BITS: u32>(slot_idx: usize, generation: u64) -> u64 {
    let slot_mask = (1u64 << BITS) - 1;
    let max_gen = (1u64 << (64 - BITS)) - 1;
    ((generation & max_gen) << BITS) | ((slot_idx as u64 + 1) & slot_mask)
}

/// Unpacks a generation-tagged request ID produced by [`encode_gen_slot_id`], rejecting
/// zero slot or zero generation.
#[inline]
pub const fn decode_gen_slot_id<const BITS: u32>(request_id: u64) -> Option<(usize, u64)> {
    let slot_mask = (1u64 << BITS) - 1;
    let raw_slot = request_id & slot_mask;
    let generation = request_id >> BITS;
    if raw_slot == 0 || generation == 0 {
        return None;
    }
    Some(((raw_slot - 1) as usize, generation))
}

/// Callback stored in [`DirectStaticAsyncHub`] for standalone non-reloaded `Direct<Name>Client`s.
pub type StaticAsyncCallback =
    Box<dyn FnOnce(u64, i32, Result<&[u8], BytesSinkError>) + Send + 'static>;

struct StaticSlot {
    generation: u64,
    callback: Option<StaticAsyncCallback>,
}

struct StaticHubInner {
    slots: Vec<StaticSlot>,
    free_list: Vec<usize>,
    next_gen: u64,
    max_slots: usize,
}

impl StaticHubInner {
    fn new(max_slots: usize) -> Self {
        Self {
            slots: Vec::with_capacity(32.min(max_slots)),
            free_list: Vec::with_capacity(32.min(max_slots)),
            next_gen: 1,
            max_slots,
        }
    }

    fn bump_gen(&mut self) -> u64 {
        let g = self.next_gen;
        self.next_gen = if g >= MAX_GEN { 1 } else { g + 1 };
        g
    }
}

/// Process-static, generation-tagged integer-ID async completion hub for standalone (non-`Env`)
/// `Direct<Name>Client` instances.
///
/// Unlike raw-pointer guards, [`direct_static_async_done`] never dereferences `user_ctx`: late or
/// duplicate foreign callbacks after `cancel` or client drop see a dead generation and return
/// safely in O(1) with zero UAF and zero leaked closures.
pub struct DirectStaticAsyncHub {
    inner: Mutex<StaticHubInner>,
}

impl DirectStaticAsyncHub {
    /// Returns the process-global static async completion hub.
    #[inline]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DirectStaticAsyncHub> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Creates an isolated static async completion hub with the default slot cap.
    #[must_use]
    pub fn new() -> Self {
        Self::with_max_slots(MAX_SLOTS)
    }

    #[must_use]
    fn with_max_slots(max_slots: usize) -> Self {
        let inner = Mutex::new(StaticHubInner::new(max_slots));
        drop(inner.lock());
        Self { inner }
    }

    /// Allocates a non-zero generation-tagged `request_id` for `callback`, returning
    /// `Err(callback)` if the slab is full so callers can always invoke the failure path.
    pub fn alloc(&self, callback: StaticAsyncCallback) -> Result<u64, StaticAsyncCallback> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let generation = guard.bump_gen();
        let idx = if let Some(idx) = guard.free_list.pop() {
            let slot = &mut guard.slots[idx];
            slot.generation = generation;
            slot.callback = Some(callback);
            idx
        } else {
            if guard.slots.len() >= guard.max_slots {
                return Err(callback);
            }
            let idx = guard.slots.len();
            guard.slots.push(StaticSlot {
                generation,
                callback: Some(callback),
            });
            idx
        };
        Ok(encode_gen_slot_id::<SLOT_BITS>(idx, generation))
    }

    /// Completes `request_id` at most once strictly outside the hub lock.
    pub fn complete(
        &self,
        request_id: u64,
        status: i32,
        payload: Result<&[u8], BytesSinkError>,
    ) -> bool {
        let Some((idx, generation)) = decode_gen_slot_id::<SLOT_BITS>(request_id) else {
            return false;
        };
        let cb = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(slot) = guard.slots.get_mut(idx) else {
                return false;
            };
            if slot.generation != generation {
                return false;
            }
            let cb = slot.callback.take();
            if cb.is_some() {
                slot.generation = 0;
                guard.free_list.push(idx);
            }
            cb
        };
        let Some(callback) = cb else {
            return false;
        };
        let _ = super::super::catch_unwind_contained(move || {
            callback(request_id, status, payload);
        });
        true
    }

    /// Cancels `request_id`, immediately dropping its pending closure strictly outside the lock.
    pub fn cancel(&self, request_id: u64) -> bool {
        let Some((idx, generation)) = decode_gen_slot_id::<SLOT_BITS>(request_id) else {
            return false;
        };
        let cb = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let Some(slot) = guard.slots.get_mut(idx) else {
                return false;
            };
            if slot.generation != generation {
                return false;
            }
            let cb = slot.callback.take();
            if cb.is_some() {
                slot.generation = 0;
                guard.free_list.push(idx);
            }
            cb
        };
        let had = cb.is_some();
        drop(cb);
        had
    }
}

impl Default for DirectStaticAsyncHub {
    fn default() -> Self {
        Self::new()
    }
}

/// Static [`NvAsyncBytesDone`] trampoline backed by [`DirectStaticAsyncHub::global`].
///
/// `_user_ctx` is never dereferenced — only `request_id` is used to look up the generation-tagged
/// slot, making late foreign callbacks after client drop or cancellation 100% UAF-free.
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes for this call.
pub unsafe extern "C" fn direct_static_async_done(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let _ = super::super::catch_unwind_contained(|| {
        // SAFETY: Foreign host guarantees `(ptr, len)` is readable when valid.
        let payload = unsafe { sink_bytes(ptr, len) }.ok_or(BytesSinkError::CorruptSlice { len });
        let _ = DirectStaticAsyncHub::global().complete(request_id, status, payload);
    });
}

#[cfg(test)]
mod tests {
    use core::ffi::c_void;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::Arc;

    use super::{direct_static_async_done, DirectAsyncSender, DirectStaticAsyncHub};
    use crate::sink::NvModStatus;

    unsafe extern "C" fn count_done(
        ctx: *mut c_void,
        _req: u64,
        _status: i32,
        _ptr: *const u8,
        _len: usize,
    ) {
        // SAFETY: Test passes live `&AtomicUsize` as `ctx`.
        let c = unsafe { &*ctx.cast::<AtomicUsize>() };
        c.fetch_add(1, Ordering::SeqCst);
    }

    #[test]
    fn async_sender_prevents_double_delivery_on_panic_before_and_after_send() {
        let calls = AtomicUsize::new(0);
        let ctx = (&calls as *const AtomicUsize).cast_mut().cast::<c_void>();

        // Case 1: panic BEFORE sending -> on_done does NOT fire, scope returns InternalError (< 0).
        let (sender, scope) = DirectAsyncSender::new(count_done, ctx, 1);
        let rc = scope.finish(catch_unwind(AssertUnwindSafe(move || {
            let _keep = sender;
            panic!("boom before send");
        })));
        assert_eq!(rc, NvModStatus::InternalError.as_i32());
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        // Case 2: panic AFTER sending -> on_done fired ONCE, scope returns Ok (0) so caller does not double-deliver.
        let (mut sender, scope) = DirectAsyncSender::new(count_done, ctx, 2);
        let rc = scope.finish(catch_unwind(AssertUnwindSafe(move || {
            sender.send(NvModStatus::Ok.as_i32(), b"ok");
            panic!("boom after send");
        })));
        assert_eq!(rc, NvModStatus::Ok.as_i32());
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Case 3: normal drop without panic -> delivers Cancelled once, returns Ok (0).
        let (sender, scope) = DirectAsyncSender::new(count_done, ctx, 3);
        let rc = scope.finish(catch_unwind(AssertUnwindSafe(move || {
            drop(sender);
            NvModStatus::Ok.as_i32()
        })));
        assert_eq!(rc, NvModStatus::Ok.as_i32());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn static_async_hub_cancels_and_rejects_late_or_duplicate_completions() {
        let hit = Arc::new(AtomicUsize::new(0));
        let hit_c = Arc::clone(&hit);
        let id = DirectStaticAsyncHub::global()
            .alloc(Box::new(move |_, st, pay| {
                assert_eq!(st, 0);
                assert_eq!(pay, Ok(&b"hi"[..]));
                hit_c.fetch_add(1, Ordering::SeqCst);
            }))
            .ok()
            .expect("alloc slot 1");
        assert_ne!(id, 0);
        // SAFETY: Valid slice `b"hi"` for synchronous trampoline test.
        unsafe { direct_static_async_done(core::ptr::null_mut(), id, 0, b"hi".as_ptr(), 2) };
        // Duplicate completion is ignored safely.
        // SAFETY: Valid slice for duplicate check.
        unsafe { direct_static_async_done(core::ptr::null_mut(), id, 0, b"dup".as_ptr(), 3) };
        assert_eq!(hit.load(Ordering::SeqCst), 1);

        let id2 = DirectStaticAsyncHub::global()
            .alloc(Box::new(|_, _, _| {
                panic!("cancelled callback must never run");
            }))
            .ok()
            .expect("alloc slot 2");
        assert!(DirectStaticAsyncHub::global().cancel(id2));
        // SAFETY: Late completion after cancel must be a safe no-op.
        unsafe { direct_static_async_done(core::ptr::null_mut(), id2, 0, b"late".as_ptr(), 4) };
    }

    #[test]
    fn static_async_hub_returns_callback_when_slab_exhausted() {
        let hub = DirectStaticAsyncHub::with_max_slots(1);
        let id = hub
            .alloc(Box::new(|_, _, _| {}))
            .ok()
            .expect("first slot fits");
        let fired = Arc::new(AtomicUsize::new(0));
        let fired_c = Arc::clone(&fired);
        let err_cb = match hub.alloc(Box::new(move |req_id, st, pay| {
            assert_eq!(req_id, 0);
            assert_eq!(st, NvModStatus::InternalError.as_i32());
            assert_eq!(pay, Ok(&[][..]));
            fired_c.fetch_add(1, Ordering::SeqCst);
        })) {
            Ok(_) => panic!("second alloc must fail when slab is full"),
            Err(cb) => cb,
        };
        err_cb(0, NvModStatus::InternalError.as_i32(), Ok(&[]));
        assert_eq!(fired.load(Ordering::SeqCst), 1);
        // After releasing slot 1, allocation succeeds again.
        assert!(hub.cancel(id));
        let id_reused = hub
            .alloc(Box::new(|_, _, _| {}))
            .ok()
            .expect("slot freed after cancel");
        assert_ne!(id_reused, 0);
    }
}
