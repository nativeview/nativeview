//! Generational router token table and host-side event observer state (`DirectEventHub` bridge +
//! zero-allocation fast-path dispatch) for [`super::RuntimeHostRouter`].

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, RwLock, Weak};

use nativeview_abi::{
    sink_bytes, HostServiceId, NvBufferSlice, NvHostStatus, NvModStatus, SurfaceId,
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

/// Host-side event observer holder with fast atomic presence flag, re-entrancy-safe cross-thread
/// drain, and optional `DirectEventHub` bridge registration.
pub(super) struct HostEventObserverState {
    has_observer: AtomicBool,
    slot: RwLock<Option<Arc<EventObserverSlot>>>,
    direct_hub_observer_id: Mutex<u64>,
}

impl HostEventObserverState {
    pub(super) fn new() -> Self {
        let slot = RwLock::new(None);
        drop(slot.read());
        let direct_hub_observer_id = Mutex::new(0);
        drop(direct_hub_observer_id.lock());
        Self {
            has_observer: AtomicBool::new(false),
            slot,
            direct_hub_observer_id,
        }
    }

    pub(super) fn set(
        &self,
        shared: &Arc<HostRouterShared>,
        surface_filter: Option<SurfaceId>,
        observer: Option<HostEventObserver>,
    ) {
        let next = observer.map(EventObserverSlot::new);
        let enable_hub = next.is_some();
        if !enable_hub {
            self.unregister_direct_hub();
        }
        let prev = {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            self.has_observer.store(enable_hub, Ordering::Release);
            std::mem::replace(&mut *guard, next)
        };
        if let Some(old_slot) = prev {
            old_slot.drain_other_threads();
        }
        if enable_hub {
            self.ensure_direct_hub_registered(shared, surface_filter);
        }
    }

    pub(super) fn clear(&self) {
        self.unregister_direct_hub();
        let prev = {
            let mut guard = self.slot.write().unwrap_or_else(|e| e.into_inner());
            self.has_observer.store(false, Ordering::Release);
            guard.take()
        };
        if let Some(old_slot) = prev {
            old_slot.drain_other_threads();
        }
    }

    fn acquire(&self) -> Option<DrainingSlotGuard<HostEventObserver>> {
        if !self.has_observer.load(Ordering::Acquire) {
            return None;
        }
        let guard = self.slot.read().unwrap_or_else(|e| e.into_inner());
        guard.as_ref().map(|s| s.enter())
    }

    /// Delivers an event to the installed host-side observer with zero heap allocations.
    #[inline]
    pub(super) fn emit(&self, service_id: HostServiceId, event_id: u32, flags: u32, payload: &[u8]) {
        let Some(guard) = self.acquire() else {
            return;
        };
        let obs = guard.value();
        let slice = NvBufferSlice::from_slice(payload);
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: `guard` drains cross-thread clear/replace until this call returns; `slice`
            // is borrowed strictly for the duration of this call.
            unsafe { (obs.cb)(obs.ctx, service_id, event_id, flags, slice) };
        }));
    }

    fn ensure_direct_hub_registered(
        &self,
        shared: &Arc<HostRouterShared>,
        surface_filter: Option<SurfaceId>,
    ) {
        let mut id_guard = self
            .direct_hub_observer_id
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *id_guard != 0 {
            return;
        }
        let weak = Arc::downgrade(shared);
        let obs_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
            move |target, service_id, event_id, flags, payload| {
                if let Some(filter) = surface_filter
                    && !target.is_null()
                    && target.surface_id != filter
                {
                    return;
                }
                if let Some(router) = weak.upgrade() {
                    router
                        .event_observer
                        .emit(service_id, event_id, flags, payload);
                }
            },
        ));
        *id_guard = obs_id;
    }

    fn unregister_direct_hub(&self) {
        let old_id = {
            let mut id_guard = self
                .direct_hub_observer_id
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::replace(&mut *id_guard, 0)
        };
        if old_id != 0 {
            let _ = DirectEventHub::global().remove_observer(old_id);
        }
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

/// Maps a Direct-FFI [`NvModStatus`] discriminant into the canonical [`NvHostStatus`].
#[inline]
pub(super) fn mod_status_to_host_status(raw: i32) -> NvHostStatus {
    match NvModStatus::from_i32(raw) {
        NvModStatus::Ok | NvModStatus::OkNone => NvHostStatus::Ok,
        NvModStatus::Unsupported => NvHostStatus::Unsupported,
        NvModStatus::PermissionDenied => NvHostStatus::PermissionDenied,
        NvModStatus::InvalidArg
        | NvModStatus::Codec
        | NvModStatus::SchemaMismatch
        | NvModStatus::NullHandle => NvHostStatus::InvalidArg,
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
