//! Shared Direct-FFI wire-call dispatcher ([`DirectWireDispatcher`]) for out-of-process callers
//! (`nv://pair` device bridge, sandboxed guests) that reach host services by
//! `(interface_id, method_id, request bytes)` instead of linking module crates.
//!
//! One dispatcher serves one caller connection bound to one [`SurfaceToken`]:
//! - [`DirectWireDispatcher::call`] runs the optional [`DirectCallPolicy`], acquires
//!   `(ops, schema_hash, HostOpsKeepAlive)` from [`DirectHostRegistry::global`], and invokes the
//!   `wire_to_direct_<snake>` bridge from [`DirectWireBridgeRegistry::global`] with a
//!   process-unique internal call id. Async calls stay in a bounded in-flight table that keeps
//!   the ops lease alive until completion or cancellation; every call ends in exactly one
//!   [`DirectWireSink::on_reply`] unless it is cancelled.
//! - [`DirectWireDispatcher::cancel_call`] / [`DirectWireDispatcher::cancel_group`] /
//!   [`DirectWireDispatcher::shutdown`] invoke the bridge cancel sentinel (`method_id == 0`,
//!   `internal_id.to_le_bytes()`) while still holding the lease.
//! - [`DirectWireDispatcher::observe_events`] forwards [`DirectEventHub::global`] events for the
//!   dispatcher's surface (and broadcasts), replaying retained snapshots first.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use nativeview_abi::{
    DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive, HostServiceId, InterfaceId,
    NvModStatus, SurfaceToken, sink_bytes,
};

use crate::direct::DirectEventHub;

/// Default cap on concurrent in-flight calls per dispatcher.
pub const DEFAULT_MAX_IN_FLIGHT: usize = 256;

/// Caller-side identity of one call: `group` scopes batch cancellation (connection epoch,
/// reload generation), `call_id` is the caller's own request id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DirectCallTag {
    /// Cancellation scope, see [`DirectWireDispatcher::cancel_group`].
    pub group: u64,
    /// Caller request id, see [`DirectWireDispatcher::cancel_call`].
    pub call_id: u64,
}

/// Receives a dispatcher's call replies and observed events. Called from arbitrary threads,
/// including synchronously from inside [`DirectWireDispatcher::call`].
pub trait DirectWireSink: Send + Sync {
    /// Final status and reply bytes of the call tagged `tag`.
    fn on_reply(&self, tag: DirectCallTag, status: i32, payload: &[u8]);
    /// A host event observed while [`DirectWireDispatcher::observe_events`] is active for `group`.
    fn on_event(
        &self,
        group: u64,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    );
}

/// Admission hook consulted before a call reaches the host registry.
pub trait DirectCallPolicy: Send + Sync {
    /// `Err(status)` rejects the call with `status` as its reply.
    fn admit(
        &self,
        interface_id: InterfaceId,
        method_id: u32,
        req: &[u8],
    ) -> Result<(), NvModStatus>;
}

/// [`DirectWireDispatcher`] limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirectWireDispatchConfig {
    /// Concurrent in-flight calls; further calls reply [`NvModStatus::IoError`].
    pub max_in_flight: usize,
    /// Largest reply forwarded; larger replies become [`NvModStatus::InvalidArg`].
    pub max_reply_bytes: usize,
}

impl DirectWireDispatchConfig {
    /// [`DEFAULT_MAX_IN_FLIGHT`] calls, replies up to `max_reply_bytes`.
    #[must_use]
    pub const fn new(max_reply_bytes: usize) -> Self {
        Self {
            max_in_flight: DEFAULT_MAX_IN_FLIGHT,
            max_reply_bytes,
        }
    }
}

struct DispatchState {
    stopped: bool,
    observer_id: u64,
}

struct Shared {
    surface: SurfaceToken,
    sink: Arc<dyn DirectWireSink>,
    policy: Option<Arc<dyn DirectCallPolicy>>,
    config: DirectWireDispatchConfig,
    /// Canonical lock order: `state` -> `in_flight_map()`.
    state: Mutex<DispatchState>,
    in_flight: AtomicUsize,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, DispatchState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct InFlightCall {
    owner: Arc<Shared>,
    tag: DirectCallTag,
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    _keep_alive: HostOpsKeepAlive,
}

// SAFETY: `ops` is an immutable C function-pointer table kept alive by `_keep_alive` until the
// entry drops after completion or cancellation.
unsafe impl Send for InFlightCall {}

impl Drop for InFlightCall {
    fn drop(&mut self) {
        self.owner.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Keyed by process-unique internal call id, so a late completion after cancellation or
/// dispatcher teardown finds nothing and is dropped.
fn in_flight_map() -> MutexGuard<'static, HashMap<u64, InFlightCall>> {
    static MAP: OnceLock<Mutex<HashMap<u64, InFlightCall>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn take_in_flight(internal_id: u64) -> Option<InFlightCall> {
    in_flight_map().remove(&internal_id)
}

fn next_internal_call_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    loop {
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

unsafe extern "C" fn on_call_done(
    _user_ctx: *mut c_void,
    internal_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let Some(entry) = take_in_flight(internal_id) else {
        return;
    };
    let sink = &entry.owner.sink;
    // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
    match unsafe { sink_bytes(ptr, len) } {
        Some(bytes) if bytes.len() <= entry.owner.config.max_reply_bytes => {
            sink.on_reply(entry.tag, status, bytes);
        }
        Some(_) => sink.on_reply(entry.tag, NvModStatus::InvalidArg.as_i32(), &[]),
        None => sink.on_reply(entry.tag, NvModStatus::Codec.as_i32(), &[]),
    }
    // `entry` (and its ops lease) drops after the reply was handed to the sink.
}

unsafe extern "C" fn ignore_done(_: *mut c_void, _: u64, _: i32, _: *const u8, _: usize) {}

fn invoke_cancel(
    internal_id: u64,
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    surface: SurfaceToken,
) {
    let cancel_bytes = internal_id.to_le_bytes();
    // SAFETY: Caller pins `ops` and its `host_ctx` via `HostOpsKeepAlive`.
    let _ = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            internal_id,
            interface_id,
            schema_hash,
            ops,
            surface,
            0,
            &cancel_bytes,
            ignore_done,
            core::ptr::null_mut(),
        )
    };
}

/// Bounded, cancellable Direct-FFI wire-call dispatcher for one caller connection.
///
/// Dropping it [shuts it down](Self::shutdown).
pub struct DirectWireDispatcher {
    shared: Arc<Shared>,
}

impl DirectWireDispatcher {
    /// Creates a dispatcher calling host services on behalf of `surface`.
    #[must_use]
    pub fn new(
        surface: SurfaceToken,
        sink: Arc<dyn DirectWireSink>,
        policy: Option<Arc<dyn DirectCallPolicy>>,
        config: DirectWireDispatchConfig,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                surface: surface.canonicalize(),
                sink,
                policy,
                config,
                state: Mutex::new(DispatchState {
                    stopped: false,
                    observer_id: 0,
                }),
                in_flight: AtomicUsize::new(0),
            }),
        }
    }

    /// Whether [`Self::shutdown`] ran.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.shared.state().stopped
    }

    /// Calls currently in flight (started, not yet completed or cancelled).
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.shared.in_flight.load(Ordering::Acquire)
    }

    /// Dispatches `method_id` of `interface_id`. Replies through [`DirectWireSink::on_reply`]
    /// (possibly before returning); a stopped dispatcher drops the call without a reply.
    pub fn call(&self, tag: DirectCallTag, interface_id: InterfaceId, method_id: u32, req: &[u8]) {
        let shared = &self.shared;
        let reject = |status: NvModStatus| shared.sink.on_reply(tag, status.as_i32(), &[]);
        if method_id == 0 {
            return reject(NvModStatus::InvalidArg);
        }
        if let Some(policy) = &shared.policy
            && let Err(status) = policy.admit(interface_id, method_id, req)
        {
            return reject(status);
        }
        let Some((ops, schema_hash, keep_alive)) =
            DirectHostRegistry::global().acquire_by_interface_id(interface_id)
        else {
            return reject(NvModStatus::Unsupported);
        };

        let internal_id = next_internal_call_id();
        {
            // Insert under `state` so `shutdown()` can never miss an in-flight call.
            let state = shared.state();
            if state.stopped {
                return;
            }
            if shared.in_flight.load(Ordering::Acquire) >= shared.config.max_in_flight {
                drop(state);
                return reject(NvModStatus::IoError);
            }
            shared.in_flight.fetch_add(1, Ordering::AcqRel);
            let entry = InFlightCall {
                owner: Arc::clone(shared),
                tag,
                interface_id,
                schema_hash,
                ops,
                _keep_alive: keep_alive.clone(),
            };
            in_flight_map().insert(internal_id, entry);
        }

        // SAFETY: `keep_alive` pins `ops` and its `host_ctx` for the synchronous dispatch; an
        // asynchronous continuation is pinned by the in-flight entry's own lease.
        let rc = unsafe {
            DirectWireBridgeRegistry::global().invoke_with_call_id(
                internal_id,
                interface_id,
                schema_hash,
                ops,
                shared.surface,
                method_id,
                req,
                on_call_done,
                core::ptr::null_mut(),
            )
        };

        if rc != 0 {
            if let Some(entry) = take_in_flight(internal_id) {
                shared.sink.on_reply(entry.tag, rc, &[]);
            }
        } else if self.is_stopped() {
            // `shutdown()` ran while the bridge was starting an async op: cancel idempotently
            // while `keep_alive` is still held.
            let entry = take_in_flight(internal_id);
            invoke_cancel(internal_id, interface_id, schema_hash, ops, shared.surface);
            drop(entry);
        }
        drop(keep_alive);
    }

    fn cancel_where(&self, predicate: impl Fn(DirectCallTag) -> bool) -> usize {
        let drained: Vec<(u64, InFlightCall)> = {
            let mut map = in_flight_map();
            let ids: Vec<u64> = map
                .iter()
                .filter(|(_, e)| Arc::ptr_eq(&e.owner, &self.shared) && predicate(e.tag))
                .map(|(&id, _)| id)
                .collect();
            ids.into_iter()
                .filter_map(|id| map.remove(&id).map(|e| (id, e)))
                .collect()
        };
        let count = drained.len();
        for (id, entry) in drained {
            invoke_cancel(
                id,
                entry.interface_id,
                entry.schema_hash,
                entry.ops,
                self.shared.surface,
            );
        }
        count
    }

    /// Cancels the in-flight calls with `call_id`; returns how many were cancelled. Cancelled
    /// calls get no reply.
    pub fn cancel_call(&self, call_id: u64) -> usize {
        self.cancel_where(|tag| tag.call_id == call_id)
    }

    /// Cancels every in-flight call in `group`; returns how many were cancelled.
    pub fn cancel_group(&self, group: u64) -> usize {
        self.cancel_where(|tag| tag.group == group)
    }

    /// Forwards [`DirectEventHub::global`] events for this dispatcher's surface (and broadcasts)
    /// to [`DirectWireSink::on_event`] tagged `group`, replaying retained snapshots first.
    /// Replaces any previous observation; no-op once stopped.
    pub fn observe_events(&self, group: u64) {
        self.stop_observing_events();
        if self.is_stopped() {
            return;
        }
        let surface = self.shared.surface;
        let sink = Arc::clone(&self.shared.sink);
        let new_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
            move |target: SurfaceToken, service_id, event_id, flags, payload: &[u8]| {
                if target.is_null() || target.surface_id == surface.surface_id {
                    sink.on_event(group, service_id, event_id, flags, payload);
                }
            },
        ));
        let mut state = self.shared.state();
        if state.stopped {
            drop(state);
            let _ = DirectEventHub::global().remove_observer(new_id);
        } else {
            let old = core::mem::replace(&mut state.observer_id, new_id);
            debug_assert_eq!(old, 0);
        }
    }

    /// Stops forwarding events.
    pub fn stop_observing_events(&self) {
        let prev = core::mem::replace(&mut self.shared.state().observer_id, 0);
        if prev != 0 {
            let _ = DirectEventHub::global().remove_observer(prev);
        }
    }

    /// Stops the dispatcher: later calls are dropped, event observation ends, and every
    /// in-flight call is cancelled. Idempotent.
    pub fn shutdown(&self) {
        self.shared.state().stopped = true;
        self.stop_observing_events();
        self.cancel_where(|_| true);
    }
}

impl Drop for DirectWireDispatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}
