//! Lightweight `nativeview-abi`-only Direct-First Hybrid FFI host environment (`NV_IFACE_DIRECT_HOST = 6`)
//! for web hosts (zero `nativeview-runtime` / `nativeview-layout` dependency so WASM bundles stay lean).
//!
//! Owns injected capability ops tables scoped to one surface and routes async completions and
//! retained push events through generation/handle-safe tables (`WEB_DIRECT_TARGETS` +
//! `WEB_ASYNC_SLOTS`) so neither `env_ctx` nor `sink_ctx` is ever dereferenced as a raw pointer.

use core::ffi::c_void;
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use nativeview_abi::{
    get_direct_host_ops, sink_bytes, DirectOpsHeader, HostServiceId, InterfaceId,
    NvDirectCancelFn, NvDirectEventSink, NvDirectHostEnv, NvModStatus, OwnedHostOps,
    SurfaceId, SurfaceToken, NV_DIRECT_ABI_VERSION, NV_DIRECT_EVENT_FLAG_RETAINED,
};

const MAX_QUEUED_EVENTS: usize = 1024;
const MAX_QUEUED_COMPLETIONS: usize = 4096;

static NEXT_TARGET_ID: AtomicUsize = AtomicUsize::new(1);
static NEXT_ASYNC_REQ_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_SURFACE_GEN: AtomicU32 = AtomicU32::new(1);

/// Acquires `mu`, recovering the inner guard if a previous holder panicked.
#[inline]
pub fn lock_unpoisoned<T>(mu: &Mutex<T>) -> MutexGuard<'_, T> {
    mu.lock().unwrap_or_else(|e| e.into_inner())
}

/// Allocates the next non-zero monotonic web surface generation counter.
pub fn next_web_surface_gen() -> u32 {
    loop {
        let g = NEXT_SURFACE_GEN.fetch_add(1, Ordering::Relaxed);
        if g != 0 {
            return g;
        }
    }
}

fn next_target_id() -> usize {
    loop {
        let id = NEXT_TARGET_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

fn next_async_req_id() -> u64 {
    loop {
        let id = NEXT_ASYNC_REQ_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

use super::scratch::{QueuedCompletion, QueuedEvent, WebDirectQueues};
pub use super::scratch::{
    WebDirectCompletion, WebDirectCompletionRef, WebDirectDispatcher, WebDirectDrainScratch,
    WebDirectEvent, WebDirectEventRef,
};

struct WebAsyncSlot {
    target_id: usize,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: *mut c_void,
}

// SAFETY: `cancel_ctx` is a host-synchronized `OwnedHostOps` context kept alive by `WebDirectState`
// until after `cancel_pending()` drains all slots for `target_id`.
unsafe impl Send for WebAsyncSlot {}

fn targets_map() -> &'static Mutex<HashMap<usize, Weak<WebDirectState>>> {
    static MAP: OnceLock<Mutex<HashMap<usize, Weak<WebDirectState>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn async_slots_map() -> &'static Mutex<HashMap<u64, WebAsyncSlot>> {
    static MAP: OnceLock<Mutex<HashMap<u64, WebAsyncSlot>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lookup_target(target_id: usize) -> Option<Arc<WebDirectState>> {
    if target_id == 0 {
        return None;
    }
    lock_unpoisoned(targets_map())
        .get(&target_id)
        .and_then(Weak::upgrade)
}

/// Type-erased owned Direct-FFI ops table held by [`WebDirectState`].
pub trait DirectOpsEntry: Send + Sync {
    /// Returns the raw ops-table pointer when `id` and `hash` match this entry.
    fn match_ptr(&self, id: InterfaceId, hash: u64) -> Option<*const c_void>;
    /// Notifies a `surface_scoped` ops table that `surface` is tearing down.
    fn notify_teardown(&self, surface: SurfaceToken);
}

impl<T: Send + Sync> DirectOpsEntry for OwnedHostOps<T> {
    fn match_ptr(&self, id: InterfaceId, hash: u64) -> Option<*const c_void> {
        (self.interface_id() == id && self.schema_hash() == hash)
            .then(|| self.as_ptr().cast::<c_void>())
    }

    fn notify_teardown(&self, surface: SurfaceToken) {
        self.notify_surface_teardown(surface);
    }
}



/// Pinned Direct-FFI state for one mounted web host service instance.
pub struct WebDirectState {
    target_id: usize,
    surface: SurfaceToken,
    active: AtomicBool,
    teardown_notified: AtomicBool,
    ops: Mutex<Vec<Arc<Box<dyn DirectOpsEntry>>>>,
    guards: Mutex<Vec<Box<dyn core::any::Any + Send + Sync>>>,
    queues: Mutex<WebDirectQueues>,
}

impl WebDirectState {
    /// Creates a new pinned [`WebDirectState`] for `surface` owning the given `ops` tables.
    pub fn new(surface: SurfaceToken, ops: Vec<Box<dyn DirectOpsEntry>>) -> Arc<Self> {
        #[cfg(target_arch = "wasm32")]
        crate::wasm::view_host::install();
        let target_id = next_target_id();
        let canon = surface.canonicalize();
        let surface = if canon.is_null() {
            SurfaceToken::new(SurfaceId::ROOT, next_web_surface_gen())
        } else {
            canon
        };
        let state = Arc::new(Self {
            target_id,
            surface,
            active: AtomicBool::new(true),
            teardown_notified: AtomicBool::new(false),
            ops: Mutex::new(ops.into_iter().map(Arc::new).collect()),
            guards: Mutex::new(Vec::new()),
            queues: Mutex::new(WebDirectQueues {
                completions: VecDeque::with_capacity(16),
                events: VecDeque::with_capacity(16),
                payloads: Vec::with_capacity(1024),
                on_ready: None,
                dispatcher: None,
            }),
        });
        lock_unpoisoned(targets_map()).insert(target_id, Arc::downgrade(&state));
        state
    }

    /// Resolves the live [`WebDirectState`] backing a bound [`NvDirectHostEnv`], if active.
    pub fn from_env(env: NvDirectHostEnv) -> Option<Arc<Self>> {
        let get_ops = env.get_host_ops?;
        let expected: unsafe extern "C" fn(
            *mut c_void,
            InterfaceId,
            u64,
            usize,
        ) -> *const c_void = web_direct_get_host_ops;
        if !core::ptr::fn_addr_eq(get_ops, expected) {
            return None;
        }
        let state = lookup_target(env.env_ctx as usize)?;
        (state.active.load(Ordering::Acquire) && state.surface == env.surface).then_some(state)
    }

    /// Returns the canonical [`SurfaceToken`] bound to this state.
    #[inline]
    pub fn surface(&self) -> SurfaceToken {
        self.surface
    }

    /// Drains all queued Direct-FFI async completions and host events into `app`.
    pub fn pump_into(&self, app: &mut nativeview_app::ReactiveRuntimeApp) {
        use nativeview_engine::RuntimeApp as _;

        let mut completions = Vec::new();
        let mut events = Vec::new();
        if self.drain_into(&mut completions, &mut events) > 0 {
            for c in completions {
                let _ = app.dispatch_direct_completion(c.local_req_id, c.status, &c.payload);
            }
            for ev in events {
                let _ = app.dispatch_direct_event(ev.service_id, ev.event_id, ev.flags, &ev.payload);
            }
        }
    }

    /// Lazily appends one or more Direct-FFI ops tables (for example, when a split chunk mounts).
    pub fn register_ops(&self, extra: impl IntoIterator<Item = Box<dyn DirectOpsEntry>>) {
        let items: Vec<Arc<Box<dyn DirectOpsEntry>>> = extra.into_iter().map(Arc::new).collect();
        if items.is_empty() {
            return;
        }
        if self.teardown_notified.load(Ordering::Acquire) {
            for entry in items {
                entry.notify_teardown(self.surface);
            }
            return;
        }
        lock_unpoisoned(&self.ops).extend(items);
    }

    /// Lazily appends a single Direct-FFI ops table.
    #[inline]
    pub fn register_op(&self, entry: Box<dyn DirectOpsEntry>) {
        self.register_ops(core::iter::once(entry));
    }

    /// Retains an opaque subscription/resource guard dropped at the start of [`Self::teardown`]
    /// (strictly before pending requests are cancelled or ops teardown callbacks run).
    pub fn retain_guard(&self, guard: Box<dyn core::any::Any + Send + Sync>) {
        if self.teardown_notified.load(Ordering::Acquire) {
            drop(guard);
            return;
        }
        lock_unpoisoned(&self.guards).push(guard);
    }

    fn resolve_ops(&self, id: InterfaceId, hash: u64, expected_size: usize) -> *const c_void {
        let candidate = {
            let ops = lock_unpoisoned(&self.ops);
            ops.iter().find_map(|entry| entry.match_ptr(id, hash))
        };
        let Some(candidate) = candidate else {
            return get_direct_host_ops(core::ptr::null_mut(), id, hash, expected_size);
        };
        // SAFETY: `candidate` points to an `OwnedHostOps` table owned by `self.ops` (append-only
        // for the lifetime of `self`).
        if unsafe { DirectOpsHeader::validate_prefix(candidate, id, hash, expected_size) } {
            candidate
        } else {
            core::ptr::null()
        }
    }

    /// Builds the `NvDirectHostEnv` C-ABI table bound into the app for `NV_IFACE_DIRECT_HOST = 6`.
    pub fn direct_env(&self) -> NvDirectHostEnv {
        NvDirectHostEnv {
            abi_version: NV_DIRECT_ABI_VERSION,
            struct_size: core::mem::size_of::<NvDirectHostEnv>() as u32,
            surface: self.surface,
            env_ctx: self.target_id as *mut c_void,
            get_host_ops: Some(web_direct_get_host_ops),
            alloc_async_slot: Some(web_direct_alloc_async_slot),
            cancel_async_slot: Some(web_direct_cancel_async_slot),
            async_done: Some(web_direct_async_done),
            wake: Some(web_direct_wake),
        }
    }

    /// Builds the [`NvDirectEventSink`] used by host modules to push events to this surface.
    pub fn event_sink(&self) -> NvDirectEventSink {
        NvDirectEventSink {
            sink_ctx: self.target_id as *mut c_void,
            emit_fn: Some(web_direct_event_emit),
        }
    }

    /// Installs or clears the callback triggered whenever a completion, event, or wake arrives.
    pub fn set_on_ready(&self, cb: Option<Arc<dyn Fn() + Send + Sync>>) {
        lock_unpoisoned(&self.queues).on_ready = cb;
    }

    /// Installs or clears the optional synchronous zero-copy [`WebDirectDispatcher`].
    pub fn set_dispatcher(&self, dispatcher: Option<Arc<dyn WebDirectDispatcher>>) {
        lock_unpoisoned(&self.queues).dispatcher = dispatcher;
    }

    /// Returns `true` when at least one completion or push event is queued for dispatch.
    pub fn has_queued(&self) -> bool {
        let guard = lock_unpoisoned(&self.queues);
        !guard.completions.is_empty() || !guard.events.is_empty()
    }

    /// Returns the number of currently in-flight async host requests owned by this state.
    pub fn in_flight_count(&self) -> usize {
        lock_unpoisoned(async_slots_map())
            .values()
            .filter(|slot| slot.target_id == self.target_id)
            .count()
    }

    /// Drains all queued completions and events into `scratch` by swapping the flat payload arena
    /// (zero per-item `Vec<u8>` allocations in steady state), returning total items drained.
    pub fn drain_into_scratch(&self, scratch: &mut WebDirectDrainScratch) -> usize {
        scratch.clear();
        let mut guard = lock_unpoisoned(&self.queues);
        if guard.completions.is_empty() && guard.events.is_empty() {
            return 0;
        }
        core::mem::swap(&mut guard.payloads, &mut scratch.payloads);
        scratch.completions.extend(guard.completions.drain(..));
        scratch.events.extend(guard.events.drain(..));
        scratch.len()
    }

    /// Drains all queued completions and events into owned output vectors, returning total items drained.
    pub fn drain_into(
        &self,
        completions_out: &mut Vec<WebDirectCompletion>,
        events_out: &mut Vec<WebDirectEvent>,
    ) -> usize {
        let mut guard = lock_unpoisoned(&self.queues);
        if guard.completions.is_empty() && guard.events.is_empty() {
            return 0;
        }
        let before = completions_out.len() + events_out.len();
        let payloads = core::mem::take(&mut guard.payloads);
        completions_out.extend(guard.completions.drain(..).map(|c| WebDirectCompletion {
            local_req_id: c.local_req_id,
            status: c.status,
            payload: payloads[c.off..c.off + c.len].to_vec(),
        }));
        events_out.extend(guard.events.drain(..).map(|e| WebDirectEvent {
            service_id: e.service_id,
            event_id: e.event_id,
            flags: e.flags,
            payload: payloads[e.off..e.off + e.len].to_vec(),
        }));
        guard.payloads = payloads;
        guard.payloads.clear();
        (completions_out.len() + events_out.len()) - before
    }

    /// Cancels every in-flight async call owned by this [`WebDirectState`], invoking host
    /// cancellation callbacks strictly outside all locks.
    pub fn cancel_pending(&self) -> usize {
        let cancelled_slots: Vec<(u64, WebAsyncSlot)> = {
            let mut map = lock_unpoisoned(async_slots_map());
            let ids: Vec<u64> = map
                .iter()
                .filter_map(|(&id, slot)| (slot.target_id == self.target_id).then_some(id))
                .collect();
            let mut drained = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(slot) = map.remove(&id) {
                    drained.push((id, slot));
                }
            }
            drained
        };
        let count = cancelled_slots.len();
        for (req_id, slot) in cancelled_slots {
            if let Some(cancel) = slot.cancel_fn {
                // SAFETY: `cancel` and `cancel_ctx` belong to an `OwnedHostOps` owned by `self.ops`,
                // which stays alive for the entire duration of `&self`.
                unsafe { cancel(slot.cancel_ctx, slot.surface, req_id) };
            }
        }
        count
    }

    /// Invokes every registered `surface_scoped = true` ops teardown callback at most once.
    pub fn notify_surface_teardown(&self) {
        if !self.teardown_notified.swap(true, Ordering::AcqRel) {
            let entries: Vec<Arc<Box<dyn DirectOpsEntry>>> = lock_unpoisoned(&self.ops).clone();
            for entry in &entries {
                entry.notify_teardown(self.surface);
            }
        }
    }

    /// Clears retained guards, ready wakes, and sync dispatcher, cancels pending async calls, and
    /// notifies surface teardown.
    pub fn teardown(&self) {
        let guards = core::mem::take(&mut *lock_unpoisoned(&self.guards));
        drop(guards);
        {
            let mut guard = lock_unpoisoned(&self.queues);
            guard.on_ready = None;
            guard.dispatcher = None;
        }
        let _ = self.cancel_pending();
        self.notify_surface_teardown();
    }

    fn dispatch_or_queue_completion(&self, local_req_id: u64, status: i32, bytes: &[u8]) {
        let mut guard = lock_unpoisoned(&self.queues);
        if guard.completions.is_empty()
            && guard.events.is_empty()
            && let Some(disp) = guard.dispatcher.clone()
        {
            drop(guard);
            if disp.try_dispatch_completion(local_req_id, status, bytes) {
                return;
            }
            guard = lock_unpoisoned(&self.queues);
        }
        if guard.completions.len() >= MAX_QUEUED_COMPLETIONS {
            let _ = guard.completions.pop_front();
            guard.compact_payloads_if_needed();
        }
        let (off, len) = guard.append_payload(bytes);
        guard.completions.push_back(QueuedCompletion {
            local_req_id,
            status,
            off,
            len,
        });
        let wake = guard.on_ready.clone();
        drop(guard);
        if let Some(cb) = wake {
            cb();
        }
    }

    fn dispatch_or_queue_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        bytes: &[u8],
    ) {
        let mut guard = lock_unpoisoned(&self.queues);
        if guard.completions.is_empty()
            && guard.events.is_empty()
            && let Some(disp) = guard.dispatcher.clone()
        {
            drop(guard);
            if disp.try_dispatch_event(service_id, event_id, flags, bytes) {
                return;
            }
            guard = lock_unpoisoned(&self.queues);
        }
        let retained = (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0;
        let existing_idx = if retained {
            guard.events.iter().rposition(|ev| {
                (ev.flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0
                    && ev.service_id == service_id
                    && ev.event_id == event_id
            })
        } else {
            None
        };
        if let Some(idx) = existing_idx {
            let (cur_off, cur_len) = (guard.events[idx].off, guard.events[idx].len);
            if bytes.len() <= cur_len {
                guard.payloads[cur_off..cur_off + bytes.len()].copy_from_slice(bytes);
                guard.events[idx].flags = flags;
                guard.events[idx].len = bytes.len();
            } else {
                let (off, len) = guard.append_payload(bytes);
                guard.events[idx].flags = flags;
                guard.events[idx].off = off;
                guard.events[idx].len = len;
            }
        } else {
            if guard.events.len() >= MAX_QUEUED_EVENTS {
                if let Some(idx) = guard
                    .events
                    .iter()
                    .position(|ev| (ev.flags & NV_DIRECT_EVENT_FLAG_RETAINED) == 0)
                {
                    let _ = guard.events.remove(idx);
                } else {
                    let _ = guard.events.pop_front();
                }
                guard.compact_payloads_if_needed();
            }
            let (off, len) = guard.append_payload(bytes);
            guard.events.push_back(QueuedEvent {
                service_id,
                event_id,
                flags,
                off,
                len,
            });
        }
        let wake = guard.on_ready.clone();
        drop(guard);
        if let Some(cb) = wake {
            cb();
        }
    }

    fn trigger_wake(&self) {
        let wake = lock_unpoisoned(&self.queues).on_ready.clone();
        if let Some(cb) = wake {
            cb();
        }
    }
}

impl Drop for WebDirectState {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
        let guards = core::mem::take(&mut *lock_unpoisoned(&self.guards));
        drop(guards);
        {
            let mut guard = lock_unpoisoned(&self.queues);
            guard.on_ready = None;
            guard.dispatcher = None;
        }
        lock_unpoisoned(targets_map()).remove(&self.target_id);
        let _ = self.cancel_pending();
        self.notify_surface_teardown();
    }
}

unsafe extern "C" fn web_direct_get_host_ops(
    env_ctx: *mut c_void,
    interface_id: InterfaceId,
    schema_hash: u64,
    expected_size: usize,
) -> *const c_void {
    let Some(state) = lookup_target(env_ctx as usize) else {
        return core::ptr::null();
    };
    if !state.active.load(Ordering::Acquire) {
        return core::ptr::null();
    }
    state.resolve_ops(interface_id, schema_hash, expected_size)
}

unsafe extern "C" fn web_direct_alloc_async_slot(
    env_ctx: *mut c_void,
    surface: SurfaceToken,
    local_req_id: u64,
    cancel_fn: Option<NvDirectCancelFn>,
    cancel_ctx: *mut c_void,
) -> u64 {
    let target_id = env_ctx as usize;
    let Some(state) = lookup_target(target_id) else {
        return 0;
    };
    if !state.active.load(Ordering::Acquire) {
        return 0;
    }
    let req_id = next_async_req_id();
    let slot = WebAsyncSlot {
        target_id,
        surface: surface.canonicalize(),
        local_req_id,
        cancel_fn,
        cancel_ctx,
    };
    lock_unpoisoned(async_slots_map()).insert(req_id, slot);
    req_id
}

unsafe extern "C" fn web_direct_cancel_async_slot(env_ctx: *mut c_void, request_id: u64) -> i32 {
    let target_id = env_ctx as usize;
    let Some(_keep_alive) = lookup_target(target_id) else {
        return NvModStatus::NotFound.as_i32();
    };
    let removed = {
        let mut map = lock_unpoisoned(async_slots_map());
        if map
            .get(&request_id)
            .is_some_and(|slot| slot.target_id == target_id)
        {
            map.remove(&request_id)
        } else {
            None
        }
    };
    let Some(slot) = removed else {
        return NvModStatus::NotFound.as_i32();
    };
    if let Some(cancel) = slot.cancel_fn {
        // SAFETY: `cancel` / `cancel_ctx` remain valid while `_keep_alive` holds `self.ops`.
        unsafe { cancel(slot.cancel_ctx, slot.surface, request_id) };
    }
    NvModStatus::Ok.as_i32()
}

unsafe extern "C" fn web_direct_async_done(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let Some(slot) = lock_unpoisoned(async_slots_map()).remove(&request_id) else {
        return;
    };
    let Some(state) = lookup_target(slot.target_id) else {
        return;
    };
    if !state.active.load(Ordering::Acquire) {
        return;
    }
    // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
    match unsafe { sink_bytes(ptr, len) } {
        Some(bytes) => state.dispatch_or_queue_completion(slot.local_req_id, status, bytes),
        None => state.dispatch_or_queue_completion(
            slot.local_req_id,
            NvModStatus::Codec.as_i32(),
            &[],
        ),
    }
}

unsafe extern "C" fn web_direct_wake(env_ctx: *mut c_void) {
    if let Some(state) = lookup_target(env_ctx as usize)
        && state.active.load(Ordering::Acquire)
    {
        state.trigger_wake();
    }
}

unsafe extern "C" fn web_direct_event_emit(
    sink_ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    let Some(state) = lookup_target(sink_ctx as usize) else {
        return NvModStatus::NotFound.as_i32();
    };
    if !state.active.load(Ordering::Acquire) {
        return NvModStatus::Cancelled.as_i32();
    }
    let target = target.canonicalize();
    if !target.is_null() && target != state.surface {
        return NvModStatus::NotFound.as_i32();
    }
    // SAFETY: Direct-FFI caller guarantees `(ptr, len)` is readable for the call duration.
    let Some(bytes) = (unsafe { sink_bytes(ptr, len) }) else {
        return NvModStatus::Codec.as_i32();
    };
    state.dispatch_or_queue_event(service_id, event_id, flags, bytes);
    NvModStatus::Ok.as_i32()
}
