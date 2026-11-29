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

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use nve_abi::{
    sink_bytes, DirectHostRegistry, DirectWireBridgeRegistry, HostOpsKeepAlive, InterfaceId,
    NveModStatus, SurfaceToken,
};
use nve_wire::{
    decode_host_rpc_msg, encode_host_rpc_frame, HostRpcMsg, NveWireKind, ReconnectingWireClient,
    RpcLaneEvent, RpcLaneSender, MAX_HOST_RPC_PAYLOAD_BYTES,
};

use crate::direct::DirectEventHub;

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

struct DeviceInFlightCall {
    driver_id: u64,
    wire_call_id: u64,
    epoch: u64,
    sender: RpcLaneSender,
    runtime: tokio::runtime::Handle,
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

fn send_frame_lossless(
    sender: &RpcLaneSender,
    runtime: &tokio::runtime::Handle,
    epoch: u64,
    msg: &HostRpcMsg,
) {
    let Ok(bytes) = encode_host_rpc_frame(msg, 0) else {
        return;
    };
    let buf = Bytes::from(bytes);
    if sender.try_send(epoch, buf.clone()).is_err() {
        let s = sender.clone();
        runtime.spawn(async move {
            let _ = s.send(epoch, buf).await;
        });
    }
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
        Some(bytes) => (status, bytes.to_vec()),
        None => (NveModStatus::Codec.as_i32(), Vec::new()),
    };
    send_frame_lossless(
        &entry.sender,
        &entry.runtime,
        entry.epoch,
        &HostRpcMsg::CallResp {
            call_id: entry.wire_call_id,
            status: final_status,
            payload,
        },
    );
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

fn cancel_entry(internal_id: u64, entry: DeviceInFlightCall) {
    let cancel_bytes = internal_id.to_le_bytes();
    // SAFETY: `entry._keep_alive` pins `entry.ops` and its `host_ctx` valid for this call.
    let _ = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            0,
            entry.interface_id,
            entry.schema_hash,
            entry.ops,
            entry.surface,
            0,
            &cancel_bytes,
            noop_done,
            core::ptr::null_mut(),
        )
    };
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

struct CallReqCtx<'a> {
    driver_id: u64,
    epoch: u64,
    surface: SurfaceToken,
    sender: &'a RpcLaneSender,
    runtime: &'a tokio::runtime::Handle,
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
        sender,
        runtime,
    } = *ctx;
    if method_id == 0 {
        send_frame_lossless(
            sender,
            runtime,
            epoch,
            &HostRpcMsg::CallResp {
                call_id,
                status: NveModStatus::InvalidArg.as_i32(),
                payload: Vec::new(),
            },
        );
        return;
    }
    let interface_id = InterfaceId(service_id);
    let Some((ops, schema_hash, keep_alive)) =
        DirectHostRegistry::global().acquire_by_interface_id(interface_id)
    else {
        send_frame_lossless(
            sender,
            runtime,
            epoch,
            &HostRpcMsg::CallResp {
                call_id,
                status: NveModStatus::Unsupported.as_i32(),
                payload: Vec::new(),
            },
        );
        return;
    };

    let internal_id = next_internal_call_id();
    in_flight_map().lock().unwrap_or_else(|e| e.into_inner()).insert(
        internal_id,
        DeviceInFlightCall {
            driver_id,
            wire_call_id: call_id,
            epoch,
            sender: sender.clone(),
            runtime: runtime.clone(),
            surface,
            interface_id,
            schema_hash,
            ops,
            _keep_alive: keep_alive.clone(),
        },
    );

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
    drop(keep_alive);

    if rc != 0 {
        let removed = in_flight_map()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&internal_id);
        if let Some(entry) = removed {
            send_frame_lossless(
                &entry.sender,
                &entry.runtime,
                entry.epoch,
                &HostRpcMsg::CallResp {
                    call_id: entry.wire_call_id,
                    status: rc,
                    payload: Vec::new(),
                },
            );
        }
    }
}

/// RAII handle driving paired-device `Rpc | Push` forwarding for one [`ReconnectingWireClient`].
pub(crate) struct PairHostRpcBridge {
    driver_id: u64,
    stopped: Arc<AtomicBool>,
    observer_id: Arc<AtomicU64>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl PairHostRpcBridge {
    /// Installs the lossless `Rpc | Push` host-service forwarder on `client` (if not already taken).
    pub(crate) fn attach(client: &ReconnectingWireClient, surface: SurfaceToken) -> Option<Self> {
        let mut lane = client.take_rpc_lane()?;
        let driver_id = next_driver_id();
        let stopped = Arc::new(AtomicBool::new(false));
        let observer_id = Arc::new(AtomicU64::new(0));
        let surface = surface.canonicalize();

        let stopped_task = Arc::clone(&stopped);
        let obs_task = Arc::clone(&observer_id);
        let runtime = lane.runtime.clone();
        let sender = lane.sender.clone();
        let task = lane.runtime.spawn(async move {
            let mut active_epoch: u64 = 0;

            let attach_observer =
                |epoch: u64, obs_slot: &AtomicU64, sender: &RpcLaneSender, rt: &tokio::runtime::Handle| {
                    let prev = obs_slot.swap(0, Ordering::AcqRel);
                    if prev != 0 {
                        let _ = DirectEventHub::global().remove_observer(prev);
                    }
                    let s = sender.clone();
                    let r = rt.clone();
                    let new_id = DirectEventHub::global().add_observer_and_replay_retained(Arc::new(
                        move |_target, service_id, event_id, flags, payload| {
                            send_frame_lossless(
                                &s,
                                &r,
                                epoch,
                                &HostRpcMsg::EventPush {
                                    service_id: service_id.0,
                                    event_id,
                                    flags,
                                    payload: payload.to_vec(),
                                },
                            );
                        },
                    ));
                    obs_slot.store(new_id, Ordering::Release);
                };

            while !stopped_task.load(Ordering::Acquire) {
                let Some(ev) = lane.events.recv().await else {
                    break;
                };
                if stopped_task.load(Ordering::Acquire) {
                    break;
                }
                match ev {
                    RpcLaneEvent::Connected { epoch } => {
                        if epoch != active_epoch {
                            if active_epoch != 0 {
                                let old = active_epoch;
                                cancel_matching(|e| e.driver_id == driver_id && e.epoch == old);
                            }
                            active_epoch = epoch;
                            attach_observer(epoch, &obs_task, &sender, &runtime);
                        }
                    }
                    RpcLaneEvent::Disconnected { epoch } => {
                        let prev = obs_task.swap(0, Ordering::AcqRel);
                        if prev != 0 {
                            let _ = DirectEventHub::global().remove_observer(prev);
                        }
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
                                        sender: &sender,
                                        runtime: &runtime,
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

            let prev = obs_task.swap(0, Ordering::AcqRel);
            if prev != 0 {
                let _ = DirectEventHub::global().remove_observer(prev);
            }
            cancel_matching(|e| e.driver_id == driver_id);
        });

        Some(Self {
            driver_id,
            stopped,
            observer_id,
            task: Some(task),
        })
    }

    pub(crate) fn shutdown(&mut self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            task.abort();
        }
        let obs = self.observer_id.swap(0, Ordering::AcqRel);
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
