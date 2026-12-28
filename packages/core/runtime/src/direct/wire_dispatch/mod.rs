//! Shared Direct-FFI wire-call dispatcher ([`DirectWireDispatcher`]) for out-of-process callers
//! (`nv://pair` device bridge, sandboxed guests) that reach host services by
//! `(interface_id, method_id, request bytes)` instead of linking module crates.
//!
//! One dispatcher serves one caller connection bound to one [`SurfaceToken`]:
//! - [`DirectWireDispatcher::call`] runs the optional [`DirectCallPolicy`], acquires
//!   `(ops, schema_hash, HostOpsKeepAlive)` from [`DirectHostRegistry::global`], optionally
//!   verifies `expected_schema_hash`, and invokes the `wire_to_direct_<snake>` bridge from
//!   [`DirectWireBridgeRegistry::global`] with a process-unique internal call id. Async calls stay
//!   in a bounded in-flight table that keeps the ops lease alive until completion or cancellation;
//!   every call ends in exactly one [`DirectWireSink::on_reply`] unless it is cancelled.
//! - [`DirectWireDispatcher::call_sync`] invokes a synchronous bridge method inline into a
//!   caller-supplied `FnOnce(i32, &[u8])` with zero shared-sink contention and zero extra reply
//!   copy, rejecting and cancelling any bridge that tries to go asynchronous.
//! - [`DirectWireDispatcher::cancel_call`] / [`DirectWireDispatcher::cancel_group`] /
//!   [`DirectWireDispatcher::shutdown`] invoke the bridge cancel sentinel (`method_id == 0`,
//!   `internal_id.to_le_bytes()`) while still holding the lease.
//! - [`DirectWireDispatcher::observe_events`] forwards [`DirectEventHub::global`] events for the
//!   dispatcher's surface & `reload_gen` (and broadcasts), replaying retained snapshots first.

mod sync;
#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod tests;

use core::ffi::c_void;
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use nativeview_abi::{
    DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive, HostServiceId, InterfaceId,
    NvModStatus, SurfaceToken, sink_bytes,
};

use crate::direct::DirectEventHub;

/// Default cap on concurrent in-flight calls per dispatcher.
pub const DEFAULT_MAX_IN_FLIGHT: usize = 256;

/// Caller-assigned 64-bit request identifier inside [`DirectCallTag`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DirectCallId(pub u64);

impl DirectCallId {
    /// Returns the raw `u64` caller request id.
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

impl From<u64> for DirectCallId {
    #[inline(always)]
    fn from(v: u64) -> Self {
        Self(v)
    }
}

impl core::fmt::Display for DirectCallId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Caller-side identity of one call: `group` scopes batch cancellation (connection epoch,
/// reload generation), `call_id` is the caller's own request id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DirectCallTag {
    /// Cancellation scope, see [`DirectWireDispatcher::cancel_group`].
    pub group: u64,
    /// Caller request id, see [`DirectWireDispatcher::cancel_call`].
    pub call_id: DirectCallId,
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

pub(super) struct Shared {
    pub(super) surface: SurfaceToken,
    sink: Arc<dyn DirectWireSink>,
    policy: Option<Arc<dyn DirectCallPolicy>>,
    pub(super) config: DirectWireDispatchConfig,
    /// Mirrors `state.stopped` so `is_stopped()` and hot-path admission checks are lock-free.
    stopped: AtomicBool,
    /// Canonical lock order: `state` -> `in_flight_map()`.
    state: Mutex<DispatchState>,
    pub(super) in_flight: AtomicUsize,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, DispatchState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

const START_STARTING: u8 = 0;
const START_COMPLETED: u8 = 1;
const START_CANCELLED: u8 = 2;

struct InFlightCall {
    owner: Arc<Shared>,
    tag: DirectCallTag,
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    _keep_alive: HostOpsKeepAlive,
    /// Points to the stack `AtomicU8` in [`DirectWireDispatcher::call`] only while
    /// `invoke_with_call_id` is in flight; cleared under `in_flight_map()` lock before
    /// `call()` returns or unwinds.
    start_state: Option<*const AtomicU8>,
}

// SAFETY: `ops` is an immutable C function-pointer table kept alive by `_keep_alive` until the
// entry drops after completion or cancellation. `start_state` is only written while holding
// `in_flight_map()` lock before `StartGuard` clears it under the same lock.
unsafe impl Send for InFlightCall {}

impl InFlightCall {
    /// Records whether this entry left `in_flight_map()` via completion or cancellation while
    /// `invoke_with_call_id` was still running. Caller MUST hold `in_flight_map()` lock.
    fn finish_start(&mut self, state: u8) {
        if let Some(ptr) = self.start_state.take() {
            // SAFETY: Holding `in_flight_map()` lock serializes with `StartGuard` clearing
            // `self.start_state`, so `ptr` is guaranteed live for this atomic store.
            unsafe { (*ptr).store(state, Ordering::Release) };
        }
    }
}

impl Drop for InFlightCall {
    fn drop(&mut self) {
        self.owner.in_flight.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Ensures `InFlightCall::start_state` is cleared under `in_flight_map()` lock before the stack
/// `AtomicU8` drops, even if `invoke_with_call_id` unwinds.
struct StartGuard<'a> {
    internal_id: u64,
    state: &'a AtomicU8,
    disarmed: bool,
}

impl<'a> StartGuard<'a> {
    fn new(internal_id: u64, state: &'a AtomicU8) -> Self {
        Self {
            internal_id,
            state,
            disarmed: false,
        }
    }

    fn disarm(&mut self) {
        self.disarmed = true;
    }
}

impl Drop for StartGuard<'_> {
    fn drop(&mut self) {
        if !self.disarmed
            && self.state.load(Ordering::Acquire) == START_STARTING
            && let Some(entry) = in_flight_map().get_mut(&self.internal_id)
        {
            entry.start_state = None;
        }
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
    let mut map = in_flight_map();
    let mut entry = map.remove(&internal_id)?;
    entry.finish_start(START_COMPLETED);
    Some(entry)
}

pub(super) fn next_internal_call_id() -> u64 {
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
    // Never unwind across an `extern "C"` boundary into host/bridge code.
    let _ = catch_unwind(AssertUnwindSafe(|| {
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
    }));
}

unsafe extern "C" fn ignore_done(_: *mut c_void, _: u64, _: i32, _: *const u8, _: usize) {}

pub(super) fn invoke_cancel(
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
    pub(super) shared: Arc<Shared>,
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
                stopped: AtomicBool::new(false),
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
        self.shared.stopped.load(Ordering::Acquire)
    }

    /// Calls currently in flight (started, not yet completed or cancelled).
    #[must_use]
    pub fn in_flight(&self) -> usize {
        self.shared.in_flight.load(Ordering::Acquire)
    }

    pub(super) fn resolve_target(
        &self,
        interface_id: InterfaceId,
        expected_schema_hash: Option<u64>,
        method_id: u32,
        req: &[u8],
    ) -> Result<(*const c_void, u64, HostOpsKeepAlive), NvModStatus> {
        if method_id == 0 {
            return Err(NvModStatus::InvalidArg);
        }
        if let Some(policy) = &self.shared.policy {
            policy.admit(interface_id, method_id, req)?;
        }
        let Some((ops, schema_hash, keep_alive)) =
            DirectHostRegistry::global().acquire_by_interface_id(interface_id)
        else {
            return Err(NvModStatus::Unsupported);
        };
        if let Some(expected) = expected_schema_hash
            && expected != schema_hash
        {
            return Err(NvModStatus::SchemaMismatch);
        }
        Ok((ops, schema_hash, keep_alive))
    }

    /// Dispatches `method_id` of `interface_id`, optionally verifying `expected_schema_hash`.
    /// Replies through [`DirectWireSink::on_reply`] (possibly before returning); a stopped
    /// dispatcher drops the call without consulting policy or emitting a reply.
    pub fn call(
        &self,
        tag: DirectCallTag,
        interface_id: InterfaceId,
        expected_schema_hash: Option<u64>,
        method_id: u32,
        req: &[u8],
    ) {
        if self.is_stopped() {
            return;
        }
        let shared = &self.shared;
        let reject = |status: NvModStatus| shared.sink.on_reply(tag, status.as_i32(), &[]);
        let (ops, schema_hash, keep_alive) =
            match self.resolve_target(interface_id, expected_schema_hash, method_id, req) {
                Ok(target) => target,
                Err(status) => return reject(status),
            };

        let internal_id = next_internal_call_id();
        let start_state = AtomicU8::new(START_STARTING);
        let mut start_guard = StartGuard::new(internal_id, &start_state);
        {
            // Insert under `state` so `shutdown()` can never miss an in-flight call.
            let state = shared.state();
            if state.stopped {
                start_guard.disarm();
                return;
            }
            if shared.in_flight.load(Ordering::Acquire) >= shared.config.max_in_flight {
                start_guard.disarm();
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
                start_state: Some(core::ptr::from_ref(&start_state)),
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

        start_guard.disarm();
        match start_state.load(Ordering::Acquire) {
            START_COMPLETED => {}
            START_CANCELLED => {
                if rc == 0 {
                    // `cancel_call`/`cancel_group`/`shutdown` ran while the bridge was starting an
                    // async op: cancel idempotently while `keep_alive` is still held.
                    invoke_cancel(internal_id, interface_id, schema_hash, ops, shared.surface);
                }
            }
            _ => {
                if rc != 0 {
                    let removed = in_flight_map().remove(&internal_id);
                    if let Some(entry) = removed
                        && !self.is_stopped()
                    {
                        shared.sink.on_reply(entry.tag, rc, &[]);
                    }
                } else {
                    let cancelled_while_starting = {
                        let mut map = in_flight_map();
                        if let Some(entry) = map.get_mut(&internal_id) {
                            entry.start_state = None;
                            false
                        } else {
                            start_state.load(Ordering::Acquire) == START_CANCELLED
                        }
                    };
                    if cancelled_while_starting {
                        invoke_cancel(internal_id, interface_id, schema_hash, ops, shared.surface);
                    }
                }
            }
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
                .filter_map(|id| {
                    let mut e = map.remove(&id)?;
                    e.finish_start(START_CANCELLED);
                    Some((id, e))
                })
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
        self.cancel_where(|tag| tag.call_id.raw() == call_id)
    }

    /// Cancels every in-flight call in `group`; returns how many were cancelled.
    pub fn cancel_group(&self, group: u64) -> usize {
        self.cancel_where(|tag| tag.group == group)
    }

    /// Forwards [`DirectEventHub::global`] events for this dispatcher's surface & `reload_gen`
    /// (and broadcasts) to [`DirectWireSink::on_event`] tagged `group`, replaying retained
    /// snapshots first. Replaces any previous observation; no-op once stopped.
    pub fn observe_events(&self, group: u64) {
        self.stop_observing_events();
        if self.is_stopped() {
            return;
        }
        let surface = self.shared.surface;
        let sink = Arc::clone(&self.shared.sink);
        let new_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
            move |target: SurfaceToken, service_id, event_id, flags, payload: nativeview_abi::NvOwnedBuf| {
                if target.is_null()
                    || (target.surface_id == surface.surface_id
                        && (target.reload_gen == 0 || target.reload_gen == surface.reload_gen))
                {
                    // SAFETY: Ownership or borrow of `payload` is valid through `on_event`.
                    let slice = unsafe { payload.try_as_slice() }.unwrap_or(&[]);
                    sink.on_event(group, service_id, event_id, flags, slice);
                }
                // SAFETY: Observer owns `payload` (no-op if borrowed).
                unsafe { payload.release_now() };
            },
        ));
        let displaced = {
            let mut state = self.shared.state();
            if state.stopped {
                new_id
            } else {
                core::mem::replace(&mut state.observer_id, new_id)
            }
        };
        if displaced != 0 {
            let _ = DirectEventHub::global().remove_observer(displaced);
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
        {
            let mut state = self.shared.state();
            state.stopped = true;
            self.shared.stopped.store(true, Ordering::Release);
        }
        self.stop_observing_events();
        self.cancel_where(|_| true);
    }
}

impl Drop for DirectWireDispatcher {
    fn drop(&mut self) {
        self.shutdown();
    }
}
