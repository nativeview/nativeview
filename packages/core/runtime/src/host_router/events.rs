//! Generational router token table and host-side event observer state (`DirectEventHub` bridge +
//! zero-allocation fast-path dispatch) for [`super::RuntimeHostRouter`].

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};

use nativeview_abi::{
    sink_bytes, HostServiceId, NvHostStatus, NvModStatus, NvOwnedBuf, SurfaceId,
};

use super::slots::{DrainingSlotGuard, EventObserverSlot, HostEventObserver};
use super::HostRouterShared;
use crate::direct::DirectEventHub;

#[cfg(target_pointer_width = "64")]
const ROUTER_SLOT_BITS: u32 = 16;
#[cfg(not(target_pointer_width = "64"))]
const ROUTER_SLOT_BITS: u32 = 12;

const ROUTER_SLOT_MASK: usize = (1usize << ROUTER_SLOT_BITS) - 1;
const ROUTER_GEN_MASK: usize = usize::MAX >> ROUTER_SLOT_BITS;

struct RouterWeakSlot {
    generation: usize,
    router: Option<Weak<HostRouterShared>>,
}

static ROUTER_REGISTRY: LazyLock<RwLock<Vec<RouterWeakSlot>>> = LazyLock::new(|| {
    let lock = RwLock::new(Vec::new());
    drop(lock.read());
    lock
});

/// Registers a weak handle to `shared` and returns a non-zero generational token safe to pass as
/// an opaque `done_ctx` into `DirectWireBridgeRegistry` async calls.
pub(super) fn register_router_token(shared: &Arc<HostRouterShared>) -> usize {
    let mut table = ROUTER_REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    let idx = if let Some(free) = table.iter().position(|s| s.router.is_none()) {
        free
    } else {
        let next = table.len();
        assert!(
            next <= ROUTER_SLOT_MASK,
            "RuntimeHostRouter: router token table exhausted"
        );
        table.push(RouterWeakSlot {
            generation: 0,
            router: None,
        });
        next
    };
    let slot = &mut table[idx];
    let mut next_gen = slot.generation.wrapping_add(1) & ROUTER_GEN_MASK;
    if next_gen == 0 {
        next_gen = 1;
    }
    slot.generation = next_gen;
    slot.router = Some(Arc::downgrade(shared));
    (next_gen << ROUTER_SLOT_BITS) | idx
}

pub(super) fn unregister_router_token(token: usize) {
    if token == 0 {
        return;
    }
    let idx = token & ROUTER_SLOT_MASK;
    let generation = token >> ROUTER_SLOT_BITS;
    let mut table = ROUTER_REGISTRY.write().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = table.get_mut(idx)
        && slot.generation == generation
    {
        slot.router = None;
    }
}

pub(super) fn lookup_router_token(raw: *mut c_void) -> Option<Arc<HostRouterShared>> {
    let token = raw as usize;
    if token == 0 {
        return None;
    }
    let idx = token & ROUTER_SLOT_MASK;
    let generation = token >> ROUTER_SLOT_BITS;
    if generation == 0 {
        return None;
    }
    let guard = ROUTER_REGISTRY.read().unwrap_or_else(|e| e.into_inner());
    let slot = guard.get(idx)?;
    if slot.generation != generation {
        return None;
    }
    slot.router.as_ref()?.upgrade()
}

struct RegisteredObserver {
    generation: u64,
    slot: Arc<EventObserverSlot>,
}

struct ObserverTransitionState {
    next_gen: u64,
    direct_hub_observer_id: u64,
}

/// Host-side event observer holder with fast atomic presence flag, re-entrancy-safe cross-thread
/// drain, and serialized `DirectEventHub` bridge registration.
pub(super) struct HostEventObserverState {
    has_observer: AtomicBool,
    slot: RwLock<Option<RegisteredObserver>>,
    /// Serializes `slot` + `DirectEventHub` observer transitions strictly outside callback
    /// dispatch and `drain_other_threads()` so concurrent `set`/`clear` never races and
    /// re-entrant unsubscribe inside retained replay never deadlocks.
    transition: Mutex<ObserverTransitionState>,
    hub: Arc<DirectEventHub>,
}

impl HostEventObserverState {
    pub(super) fn new(hub: Arc<DirectEventHub>) -> Self {
        let slot = RwLock::new(None);
        drop(slot.read());
        let transition = Mutex::new(ObserverTransitionState {
            next_gen: 0,
            direct_hub_observer_id: 0,
        });
        drop(transition.lock());
        Self {
            has_observer: AtomicBool::new(false),
            slot,
            transition,
            hub,
        }
    }

    #[inline]
    pub(super) fn hub(&self) -> &Arc<DirectEventHub> {
        &self.hub
    }

    pub(super) fn set(
        &self,
        shared: &Arc<HostRouterShared>,
        surface_filter: Option<SurfaceId>,
        observer: Option<HostEventObserver>,
    ) {
        let (prev, pending_replay) = {
            let mut tr = self.transition.lock().unwrap_or_else(|e| e.into_inner());
            let old_hub_id = std::mem::replace(&mut tr.direct_hub_observer_id, 0);
            if old_hub_id != 0 {
                let _ = self.hub.remove_observer(old_hub_id);
            }
            match observer {
                Some(obs) => {
                    let mut obs_gen = tr.next_gen.wrapping_add(1);
                    if obs_gen == 0 {
                        obs_gen = 1;
                    }
                    tr.next_gen = obs_gen;
                    let next = RegisteredObserver {
                        generation: obs_gen,
                        slot: EventObserverSlot::new(obs),
                    };
                    let prev = {
                        let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
                        self.has_observer.store(true, Ordering::Release);
                        std::mem::replace(&mut *guard, Some(next))
                    };
                    let weak = Arc::downgrade(shared);
                    let (obs_id, pending) =
                        self.hub.add_observer_with_retained_snapshot(Arc::new(
                            move |target, service_id, event_id, flags, payload| {
                                if let Some(filter) = surface_filter
                                    && !target.is_null()
                                    && target.surface_id != filter
                                {
                                    // SAFETY: Filtered out — release owned event payload.
                                    unsafe { payload.release_now() };
                                    return;
                                }
                                if let Some(router) = weak.upgrade() {
                                    router.event_observer.emit_for_gen(
                                        obs_gen,
                                        service_id,
                                        event_id,
                                        flags,
                                        payload,
                                    );
                                } else {
                                    // SAFETY: Router dropped; release owned event payload.
                                    unsafe { payload.release_now() };
                                }
                            },
                        ));
                    tr.direct_hub_observer_id = obs_id;
                    (prev, Some(pending))
                }
                None => {
                    let prev = {
                        let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
                        self.has_observer.store(false, Ordering::Release);
                        guard.take()
                    };
                    (prev, None)
                }
            }
        };
        if let Some(old) = prev {
            old.slot.drain_other_threads();
        }
        if let Some(pending) = pending_replay {
            pending.replay();
        }
    }

    pub(super) fn clear(&self) {
        let prev = {
            let mut tr = self.transition.lock().unwrap_or_else(|e| e.into_inner());
            let old_hub_id = std::mem::replace(&mut tr.direct_hub_observer_id, 0);
            if old_hub_id != 0 {
                let _ = self.hub.remove_observer(old_hub_id);
            }
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            self.has_observer.store(false, Ordering::Release);
            guard.take()
        };
        if let Some(old) = prev {
            old.slot.drain_other_threads();
        }
    }

    fn acquire(&self, expected_gen: Option<u64>) -> Option<DrainingSlotGuard<HostEventObserver>> {
        if !self.has_observer.load(Ordering::Acquire) {
            return None;
        }
        let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
        let reg = guard.as_ref()?;
        if let Some(obs_gen) = expected_gen
            && reg.generation != obs_gen
        {
            return None;
        }
        Some(reg.slot.enter())
    }

    /// Delivers a borrowed event payload to the installed host-side observer with 0 allocations.
    #[inline]
    pub(super) fn emit(&self, service_id: HostServiceId, event_id: u32, flags: u32, payload: &[u8]) {
        self.emit_inner(None, service_id, event_id, flags, NvOwnedBuf::borrowed(payload));
    }

    /// Delivers an owned-or-borrowed [`NvOwnedBuf`] event payload with 0 allocations and 0 copies.
    #[inline]
    pub(super) fn emit_owned(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: NvOwnedBuf,
    ) {
        self.emit_inner(None, service_id, event_id, flags, payload);
    }

    #[inline]
    fn emit_for_gen(
        &self,
        expected_gen: u64,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: NvOwnedBuf,
    ) {
        self.emit_inner(Some(expected_gen), service_id, event_id, flags, payload);
    }

    #[inline]
    fn emit_inner(
        &self,
        expected_gen: Option<u64>,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: NvOwnedBuf,
    ) {
        let Some(guard) = self.acquire(expected_gen) else {
            // SAFETY: No observer installed or generation mismatch; release owned payload.
            unsafe { payload.release_now() };
            return;
        };
        let obs = guard.value();
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `guard` drains cross-thread clear/replace until this call returns;
            // ownership transfers to `obs.cb` when `payload.release.is_some()`.
            unsafe { (obs.cb)(obs.ctx, service_id, event_id, flags, payload) };
        }));
    }
}

/// Writes a synchronous reply into the caller's `(out_buf, out_cap, out_len)` trio.
#[inline]
pub(super) fn write_reply_to_out_buf(
    status: NvHostStatus,
    payload: &[u8],
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if !out_len.is_null() && !out_len.is_aligned() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    if !status.is_ok() {
        if !out_len.is_null() {
            // SAFETY: Caller supplied a writable aligned `out_len` pointer.
            unsafe { *out_len = 0 };
        }
        return status.as_i32();
    }
    if !out_len.is_null() {
        // SAFETY: Caller supplied a writable aligned `out_len` pointer.
        unsafe { *out_len = payload.len() };
    }
    if payload.len() > out_cap {
        return NvHostStatus::BufferTooSmall.as_i32();
    }
    if !payload.is_empty() {
        if out_buf.is_null() {
            return NvHostStatus::InvalidArg.as_i32();
        }
        // SAFETY: `out_buf` is non-null with capacity `out_cap >= payload.len()`.
        unsafe {
            std::ptr::copy_nonoverlapping(payload.as_ptr(), out_buf, payload.len());
        }
    }
    NvHostStatus::Ok.as_i32()
}

/// Writes a UTF-8 diagnostic message into `(out_buf, out_cap, out_len)` (truncated cleanly on a
/// UTF-8 character boundary if `out_cap < msg.len()`), records it in the thread-local runtime
/// `last_error`, and returns `status.as_i32()`.
pub(super) unsafe fn write_error_to_out_buf(
    status: NvHostStatus,
    msg: &str,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    crate::c_api::set_last_error(msg);
    let bytes = msg.as_bytes();
    let copy_len = if out_buf.is_null() || out_cap == 0 {
        0
    } else if bytes.len() <= out_cap {
        bytes.len()
    } else {
        let mut end = out_cap;
        while end > 0 && !msg.is_char_boundary(end) {
            end -= 1;
        }
        end
    };
    if !out_len.is_null() {
        // SAFETY: Caller supplied a writable aligned `out_len` pointer.
        unsafe { *out_len = copy_len };
    }
    if copy_len > 0 {
        // SAFETY: `out_buf` is non-null with capacity `out_cap >= copy_len`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, copy_len);
        }
    }
    status.as_i32()
}

/// Maps a Direct-FFI [`NvModStatus`] discriminant into the canonical [`NvHostStatus`].
#[inline]
pub(super) fn mod_status_to_host_status(raw: i32) -> NvHostStatus {
    match NvModStatus::from_i32(raw) {
        NvModStatus::Ok | NvModStatus::OkNone => NvHostStatus::Ok,
        NvModStatus::Unsupported => NvHostStatus::Unsupported,
        NvModStatus::PermissionDenied => NvHostStatus::PermissionDenied,
        NvModStatus::InvalidArg | NvModStatus::Codec | NvModStatus::NullHandle => {
            NvHostStatus::InvalidArg
        }
        NvModStatus::SchemaMismatch => NvHostStatus::SchemaMismatch,
        NvModStatus::NotFound => NvHostStatus::NotFound,
        NvModStatus::Cancelled => NvHostStatus::Cancelled,
        NvModStatus::IoError => NvHostStatus::IoError,
        NvModStatus::ErrMessage | NvModStatus::InternalError => NvHostStatus::InternalError,
    }
}

pub(super) unsafe extern "C" fn direct_bridge_on_done(
    router_ctx: *mut c_void,
    request_id: u64,
    mod_status: i32,
    ptr: *const u8,
    len: usize,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(shared) = lookup_router_token(router_ctx) else {
            return;
        };
        // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
        let (status, bytes) = match unsafe { sink_bytes(ptr, len) } {
            Some(slice) => (mod_status_to_host_status(mod_status), slice),
            None => (NvHostStatus::InvalidArg, &[][..]),
        };
        let _ = shared.host_caller_slots.complete(request_id, status, bytes);
    }));
}
