//! Zero-module-dependency paired-device host capability RPC & push-event driver.
//!
//! Consumes [`nve_wire::RpcLane`] on the `ReconnectingWireClient`'s single `current_thread` Tokio
//! runtime (zero extra threads):
//! - Inbound `Tag=1` (`CallReq`): acquires `(ops, schema_hash, HostOpsKeepAlive)` from
//!   [`DirectHostRegistry::global`] and dispatches through [`DirectWireBridgeRegistry::global`]
//!   (`wire_to_direct_<snake>`), returning `Tag=2` (`CallResp`) on completion.
//! - Inbound `Tag=3` (`CallCancel`) / disconnect / shutdown: removes in-flight entries and invokes
//!   the wire bridge cancel sentinel (`method_id == 0`, `internal_id.to_le_bytes()`) while holding
//!   `HostOpsKeepAlive`.
//! - Outbound `Tag=4` (`EventPush`): observes [`DirectEventHub::global`] (replaying retained
//!   snapshots on connect) and forwards events over `NveWireKind::Push`.

#[path = "pair_rpc_outbound.rs"]
mod outbound;

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use nve_abi::{
    sink_bytes, DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive, InterfaceId,
    NveModStatus, SurfaceToken,
};
use nve_wire::{
    decode_host_rpc_msg, HostRpcMsg, NveWireKind, ReconnectingWireClient, RpcLaneEvent,
    MAX_HOST_RPC_PAYLOAD_BYTES,
};

use self::outbound::OutboundFifo;
use crate::direct::DirectEventHub;

/// Per-driver cap on concurrent device-side host RPCs (prevents unbounded memory growth).
const MAX_IN_FLIGHT_PER_DRIVER: usize = 256;

static NEXT_DRIVER_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_INTERNAL_CALL_ID: AtomicU64 = AtomicU64::new(1);

fn next_driver_id() -> u64 {
    loop {
        let id = NEXT_DRIVER_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

fn next_internal_call_id() -> u64 {
    loop {
        let id = NEXT_INTERNAL_CALL_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

/// Synchronized lifecycle state preventing races between `shutdown()`, `attach_observer`, and
/// `handle_call_req`. Canonical lock order: `BridgeLifecycle` -> `in_flight_map()`.
struct BridgeLifecycle {
    stopped: bool,
    observer_id: u64,
}

impl BridgeLifecycle {
    fn new() -> Arc<Mutex<Self>> {
        Arc::new(Mutex::new(Self {
            stopped: false,
            observer_id: 0,
        }))
    }
}

struct DeviceInFlightCall {
    driver_id: u64,
    wire_call_id: u64,
    epoch: u64,
    outbound: Arc<OutboundFifo>,
    surface: SurfaceToken,
    interface_id: InterfaceId,
    schema_hash: u64,
    ops: *const c_void,
    _keep_alive: HostOpsKeepAlive,
}

// SAFETY: `ops` is an immutable C function-pointer table kept alive by `_keep_alive` until after
// completion or cancellation finishes.
unsafe impl Send for DeviceInFlightCall {}

fn in_flight_map() -> &'static Mutex<HashMap<u64, DeviceInFlightCall>> {
    static MAP: OnceLock<Mutex<HashMap<u64, DeviceInFlightCall>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe extern "C" fn pair_device_rpc_done(
    _user_ctx: *mut c_void,
    internal_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let entry = in_flight_map()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&internal_id);
    let Some(entry) = entry else {
        return;
    };
    // SAFETY: Direct-FFI callee guarantees `(ptr, len)` is valid for reads during this call.
    let (final_status, payload) = match unsafe { sink_bytes(ptr, len) } {
        Some(bytes) if bytes.len() <= MAX_HOST_RPC_PAYLOAD_BYTES => (status, bytes.to_vec()),
        Some(_) => (NveModStatus::InvalidArg.as_i32(), Vec::new()),
        None => (NveModStatus::Codec.as_i32(), Vec::new()),
    };
    entry
        .outbound
        .enqueue_call_resp(entry.epoch, entry.wire_call_id, final_status, payload);
    // `entry._keep_alive` drops here after the reply has been encoded and queued.
}

unsafe extern "C" fn noop_done(
    _user_ctx: *mut c_void,
    _request_id: u64,
    _status: i32,
    _ptr: *const u8,
    _len: usize,
) {
}

fn invoke_cancel_on_bridge(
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
            noop_done,
            core::ptr::null_mut(),
        )
    };
}

fn cancel_entry(internal_id: u64, entry: DeviceInFlightCall) {
    invoke_cancel_on_bridge(
        internal_id,
        entry.interface_id,
        entry.schema_hash,
        entry.ops,
        entry.surface,
    );
    drop(entry);
}

fn cancel_matching(predicate: impl Fn(&DeviceInFlightCall) -> bool) {
    let drained: Vec<(u64, DeviceInFlightCall)> = {
        let mut map = in_flight_map().lock().unwrap_or_else(|e| e.into_inner());
        let ids: Vec<u64> = map
            .iter()
            .filter_map(|(&id, entry)| predicate(entry).then_some(id))
            .collect();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(entry) = map.remove(&id) {
                out.push((id, entry));
            }
        }
        out
    };
    for (id, entry) in drained {
        cancel_entry(id, entry);
    }
}

fn detach_observer(lifecycle: &Mutex<BridgeLifecycle>) {
    let prev = {
        let mut lc = lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        core::mem::replace(&mut lc.observer_id, 0)
    };
    if prev != 0 {
        let _ = DirectEventHub::global().remove_observer(prev);
    }
}

fn attach_observer(
    lifecycle: &Arc<Mutex<BridgeLifecycle>>,
    surface: SurfaceToken,
    epoch: u64,
    outbound: &Arc<OutboundFifo>,
) {
    detach_observer(lifecycle);
    if lifecycle.lock().unwrap_or_else(|e| e.into_inner()).stopped {
        return;
    }
    let out = Arc::clone(outbound);
    let new_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
        move |target, service_id, event_id, flags, payload| {
            // Only forward broadcast events or events targeting this paired surface.
            if !target.is_null() && target.surface_id != surface.surface_id {
                return;
            }
            out.enqueue_event_push(epoch, service_id.0, event_id, flags, payload);
        },
    ));
    let remove_now = {
        let mut lc = lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        if lc.stopped {
            true
        } else {
            let old = core::mem::replace(&mut lc.observer_id, new_id);
            debug_assert_eq!(old, 0);
            false
        }
    };
    if remove_now {
        let _ = DirectEventHub::global().remove_observer(new_id);
    }
}

struct CallReqCtx<'a> {
    driver_id: u64,
    epoch: u64,
    surface: SurfaceToken,
    lifecycle: &'a Mutex<BridgeLifecycle>,
    outbound: &'a Arc<OutboundFifo>,
}

fn handle_call_req(
    ctx: &CallReqCtx<'_>,
    call_id: u64,
    service_id: u32,
    method_id: u32,
    req: &[u8],
) {
    let CallReqCtx {
        driver_id,
        epoch,
        surface,
        lifecycle,
        outbound,
    } = *ctx;
    if method_id == 0 {
        outbound.enqueue_call_resp(epoch, call_id, NveModStatus::InvalidArg.as_i32(), Vec::new());
        return;
    }
    let interface_id = InterfaceId(service_id);
    let Some((ops, schema_hash, keep_alive)) =
        DirectHostRegistry::global().acquire_by_interface_id(interface_id)
    else {
        outbound.enqueue_call_resp(epoch, call_id, NveModStatus::Unsupported.as_i32(), Vec::new());
        return;
    };

    let internal_id = next_internal_call_id();
    // Canonical lock order: `lifecycle` -> `in_flight_map()` so `shutdown()` can never race
    // insertion and miss an in-flight call.
    enum InsertOutcome {
        Inserted,
        Stopped,
        CapExceeded,
    }
    let outcome = {
        let lc = lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        if lc.stopped {
            InsertOutcome::Stopped
        } else {
            let mut map = in_flight_map().lock().unwrap_or_else(|e| e.into_inner());
            let driver_count = map.values().filter(|e| e.driver_id == driver_id).count();
            if driver_count >= MAX_IN_FLIGHT_PER_DRIVER {
                InsertOutcome::CapExceeded
            } else {
                map.insert(
                    internal_id,
                    DeviceInFlightCall {
                        driver_id,
                        wire_call_id: call_id,
                        epoch,
                        outbound: Arc::clone(outbound),
                        surface,
                        interface_id,
                        schema_hash,
                        ops,
                        _keep_alive: keep_alive.clone(),
                    },
                );
                InsertOutcome::Inserted
            }
        }
    };
    match outcome {
        InsertOutcome::Stopped => return,
        InsertOutcome::CapExceeded => {
            outbound.enqueue_call_resp(epoch, call_id, NveModStatus::IoError.as_i32(), Vec::new());
            return;
        }
        InsertOutcome::Inserted => {}
    }

    // SAFETY: `keep_alive` pins `ops` and its `host_ctx` for the full synchronous dispatch; if the
    // call continues asynchronously, the `DeviceInFlightCall` entry retains its own `keep_alive`.
    let rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            internal_id,
            interface_id,
            schema_hash,
            ops,
            surface,
            method_id,
            req,
            pair_device_rpc_done,
            core::ptr::null_mut(),
        )
    };

    if rc != 0 {
        let removed = in_flight_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&internal_id);
        if let Some(entry) = removed {
            entry
                .outbound
                .enqueue_call_resp(entry.epoch, entry.wire_call_id, rc, Vec::new());
        }
    } else if lifecycle.lock().unwrap_or_else(|e| e.into_inner()).stopped {
        // Close the narrow race where `shutdown()` ran while `invoke_with_call_id` was starting an
        // async op: cancel idempotently while `keep_alive` is still held.
        let _ = in_flight_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&internal_id);
        invoke_cancel_on_bridge(internal_id, interface_id, schema_hash, ops, surface);
    }
    drop(keep_alive);
}

/// Task-local RAII guard ensuring observer detachment & in-flight cancellation even when the
/// driver task is aborted at an `.await` point.
struct TaskCleanupGuard {
    driver_id: u64,
    lifecycle: Arc<Mutex<BridgeLifecycle>>,
    outbound: Arc<OutboundFifo>,
}

impl Drop for TaskCleanupGuard {
    fn drop(&mut self) {
        {
            let mut lc = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            lc.stopped = true;
        }
        self.outbound.close();
        detach_observer(&self.lifecycle);
        cancel_matching(|e| e.driver_id == self.driver_id);
    }
}

/// RAII handle driving paired-device `Rpc | Push` forwarding for one [`ReconnectingWireClient`].
pub(crate) struct PairHostRpcBridge {
    driver_id: u64,
    lifecycle: Arc<Mutex<BridgeLifecycle>>,
    outbound: Arc<OutboundFifo>,
    task: Option<tokio::task::JoinHandle<()>>,
    pump_task: Option<tokio::task::JoinHandle<()>>,
}

impl PairHostRpcBridge {
    /// Installs the lossless `Rpc | Push` host-service forwarder on `client` (if not already taken).
    pub(crate) fn attach(client: &ReconnectingWireClient, surface: SurfaceToken) -> Option<Self> {
        let mut lane = client.take_rpc_lane()?;
        let driver_id = next_driver_id();
        let lifecycle = BridgeLifecycle::new();
        let outbound = OutboundFifo::new();
        let surface = surface.canonicalize();

        let pump_task = lane
            .runtime
            .spawn(Arc::clone(&outbound).pump(lane.sender.clone()));

        let lc_task = Arc::clone(&lifecycle);
        let out_task = Arc::clone(&outbound);
        let task = lane.runtime.spawn(async move {
            let _cleanup = TaskCleanupGuard {
                driver_id,
                lifecycle: Arc::clone(&lc_task),
                outbound: Arc::clone(&out_task),
            };
            let mut active_epoch: u64 = 0;

            while !lc_task.lock().unwrap_or_else(|e| e.into_inner()).stopped {
                let Some(ev) = lane.events.recv().await else {
                    break;
                };
                if lc_task.lock().unwrap_or_else(|e| e.into_inner()).stopped {
                    break;
                }
                match ev {
                    RpcLaneEvent::Connected { epoch } => {
                        if epoch != active_epoch {
                            if active_epoch != 0 {
                                let old = active_epoch;
                                out_task.drop_epoch(old);
                                cancel_matching(|e| e.driver_id == driver_id && e.epoch == old);
                            }
                            active_epoch = epoch;
                            attach_observer(&lc_task, surface, epoch, &out_task);
                        }
                    }
                    RpcLaneEvent::Disconnected { epoch } => {
                        detach_observer(&lc_task);
                        out_task.drop_epoch(epoch);
                        cancel_matching(|e| e.driver_id == driver_id && e.epoch == epoch);
                        if active_epoch == epoch {
                            active_epoch = 0;
                        }
                    }
                    RpcLaneEvent::Frame(frame) => {
                        if frame.kind != NveWireKind::Rpc || active_epoch == 0 {
                            continue;
                        }
                        let Ok(msg) = decode_host_rpc_msg(&frame.payload, MAX_HOST_RPC_PAYLOAD_BYTES)
                        else {
                            continue;
                        };
                        match msg {
                            HostRpcMsg::CallReq {
                                call_id,
                                service_id,
                                method_id,
                                req,
                            } => {
                                handle_call_req(
                                    &CallReqCtx {
                                        driver_id,
                                        epoch: active_epoch,
                                        surface,
                                        lifecycle: &lc_task,
                                        outbound: &out_task,
                                    },
                                    call_id,
                                    service_id,
                                    method_id,
                                    &req,
                                );
                            }
                            HostRpcMsg::CallCancel { call_id } => {
                                cancel_matching(|e| {
                                    e.driver_id == driver_id && e.wire_call_id == call_id
                                });
                            }
                            HostRpcMsg::CallResp { .. } | HostRpcMsg::EventPush { .. } => {}
                        }
                    }
                }
            }
        });

        Some(Self {
            driver_id,
            lifecycle,
            outbound,
            task: Some(task),
            pump_task: Some(pump_task),
        })
    }

    pub(crate) fn shutdown(&mut self) {
        let obs = {
            let mut lc = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            lc.stopped = true;
            core::mem::replace(&mut lc.observer_id, 0)
        };
        self.outbound.close();
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if let Some(pump) = self.pump_task.take() {
            pump.abort();
        }
        if obs != 0 {
            let _ = DirectEventHub::global().remove_observer(obs);
        }
        cancel_matching(|e| e.driver_id == self.driver_id);
    }
}

impl Drop for PairHostRpcBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}
