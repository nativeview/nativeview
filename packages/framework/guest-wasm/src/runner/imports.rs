//! The 5 strictly non-re-entrant `nv_host` WASM imports (`nv_host_call`, `nv_host_take_reply`,
//! `nv_host_wake`, `nv_host_clock_ms`, `nv_host_log`) and `wasmi` [`HostState`].

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::{
    HostServiceId, InterfaceId, NvBufferSlice, NvHostCallbacks, NvHostStatus, NvModStatus,
    MAX_HOST_RPC_PAYLOAD_BYTES, METHOD_WINDOW_REQUEST_FRAME, METHOD_WINDOW_SET_INSPECTOR,
    NV_GUEST_STATUS_BUFFER_TOO_SMALL, NV_HOST_CLOCK_MONOTONIC, NV_HOST_CLOCK_WALL_UTC,
    SERVICE_WINDOW,
};
use nativeview_codec::{ByteSink, ByteWriter};
use nativeview_engine::WakeBridge;
use nv_runtime::direct::wire_dispatch::{
    DirectCallTag, DirectWireDispatcher, DirectWireSink,
};
use wasmi::{Caller, Linker, Memory, StoreLimits};

use crate::error::{GuestLoadError, GuestLogBuffer, GuestLogLevel, MAX_LOG_MESSAGE_BYTES};
use crate::policy::{OriginPolicyProxy, PostReplyAction, ProxyAction, SVC_NOTIFICATIONS};

/// Pending async completion delivered back to the guest on the owner thread.
pub(crate) struct PendingCompletion {
    pub(crate) req_id: u64,
    pub(crate) status: i32,
    pub(crate) payload: Vec<u8>,
}

/// Pending filtered `DirectEventHub` event delivered back to the guest on the owner thread.
pub(crate) struct PendingEvent {
    pub(crate) service_id: HostServiceId,
    pub(crate) event_id: u32,
    pub(crate) flags: u32,
    pub(crate) payload: Vec<u8>,
}

/// Thread-safe inbound completion & event queue bridging [`DirectWireSink`] onto the owner thread.
pub(crate) struct GuestAsyncQueues {
    pub(crate) has_pending: AtomicBool,
    pub(crate) wake_pending: AtomicBool,
    pub(crate) wake_bridge: Mutex<Option<Arc<WakeBridge>>>,
    pub(crate) completions: Mutex<VecDeque<PendingCompletion>>,
    pub(crate) events: Mutex<VecDeque<PendingEvent>>,
    pub(crate) pending_post_replies: Mutex<HashMap<u64, PostReplyAction>>,
}

impl GuestAsyncQueues {
    pub(crate) fn new() -> Self {
        Self {
            has_pending: AtomicBool::new(false),
            wake_pending: AtomicBool::new(false),
            wake_bridge: Mutex::new(None),
            completions: Mutex::new(VecDeque::new()),
            events: Mutex::new(VecDeque::new()),
            pending_post_replies: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn trigger_wake(&self) {
        self.wake_pending.store(true, Ordering::Release);
        let bridge = self
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(b) = bridge {
            b.trigger();
        }
    }

    pub(crate) fn push_completion(&self, req_id: u64, status: i32, payload: Vec<u8>) {
        self.completions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(PendingCompletion {
                req_id,
                status,
                payload,
            });
        self.has_pending.store(true, Ordering::Release);
        self.trigger_wake();
    }

    pub(crate) fn push_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: Vec<u8>,
    ) {
        self.events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(PendingEvent {
                service_id,
                event_id,
                flags,
                payload,
            });
        self.has_pending.store(true, Ordering::Release);
        self.trigger_wake();
    }

    pub(crate) fn clear_all(&self) {
        self.completions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.events.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.pending_post_replies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.has_pending.store(false, Ordering::Release);
        self.wake_pending.store(false, Ordering::Release);
    }
}

/// [`DirectWireSink`] enforcing `(origin_id, reload_gen)` fencing and `OriginPolicyProxy::filter_event`.
pub(crate) struct GuestWireSink {
    proxy: Arc<OriginPolicyProxy>,
    queues: Arc<GuestAsyncQueues>,
}

impl GuestWireSink {
    pub(crate) fn new(proxy: Arc<OriginPolicyProxy>, queues: Arc<GuestAsyncQueues>) -> Self {
        Self { proxy, queues }
    }
}

impl DirectWireSink for GuestWireSink {
    fn on_reply(&self, tag: DirectCallTag, status: i32, payload: &[u8]) {
        // Drop late async completions whenever the `(origin_id, reload_gen)` fence has moved.
        if tag.group != self.proxy.reload_gen() {
            return;
        }
        let post = self
            .queues
            .pending_post_replies
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&tag.call_id)
            .unwrap_or(PostReplyAction::None);
        let filtered = self.proxy.apply_post_reply(&post, status, payload);
        self.queues
            .push_completion(tag.call_id, status, filtered.into_owned());
    }

    fn on_event(
        &self,
        group: u64,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) {
        if group != self.proxy.reload_gen() {
            return;
        }
        let Some(filtered) = self
            .proxy
            .filter_event(service_id, event_id, flags, payload)
        else {
            return;
        };
        self.queues
            .push_event(service_id, event_id, flags, filtered.into_owned());
    }
}

/// Mutable host state owned by the `wasmi::Store<HostState>`.
pub(crate) struct HostState {
    pub(crate) limits: StoreLimits,
    pub(crate) proxy: Arc<OriginPolicyProxy>,
    pub(crate) dispatcher: Arc<DirectWireDispatcher>,
    pub(crate) queues: Arc<GuestAsyncQueues>,
    pub(crate) logs: Arc<Mutex<GuestLogBuffer>>,
    pub(crate) start_instant: Instant,
    pub(crate) stashed_reply: Option<Vec<u8>>,
    pub(crate) host_callbacks: Option<NvHostCallbacks>,
    pub(crate) memory: Option<Memory>,
}

// SAFETY: `NvHostCallbacks` is a plain C function-pointer table whose `host_ctx` is only
// dereferenced on the surface owner thread while `WasmGuestApp` is bound to `SurfaceRuntime`.
unsafe impl Send for HostState {}

impl HostState {
    pub(crate) fn monotonic_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }
}

/// Registers all 5 strictly non-re-entrant `nv_host` imports on `linker`.
pub(crate) fn register_nv_host_imports(linker: &mut Linker<HostState>) -> Result<(), GuestLoadError> {
    linker
        .func_wrap(
            "nv_host",
            "nv_host_call",
            |mut caller: Caller<'_, HostState>,
             service_id: u32,
             schema_hash: u64,
             method_id: u32,
             req_ptr: u32,
             req_len: u32,
             resp_ptr: u32,
             resp_cap: u32,
             resp_len_out: u32,
             async_req_id: u64|
             -> i32 {
                handle_nv_host_call(
                    &mut caller,
                    service_id,
                    schema_hash,
                    method_id,
                    req_ptr,
                    req_len,
                    resp_ptr,
                    resp_cap,
                    resp_len_out,
                    async_req_id,
                )
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_take_reply",
            |mut caller: Caller<'_, HostState>, resp_ptr: u32, resp_len: u32| -> i32 {
                handle_nv_host_take_reply(&mut caller, resp_ptr, resp_len)
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap("nv_host", "nv_host_wake", |caller: Caller<'_, HostState>| {
            caller.data().queues.trigger_wake();
        })
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_clock_ms",
            |caller: Caller<'_, HostState>, kind: u32| -> u64 {
                match kind {
                    NV_HOST_CLOCK_MONOTONIC => caller.data().monotonic_ms(),
                    NV_HOST_CLOCK_WALL_UTC => SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |d| d.as_millis() as u64),
                    _ => 0,
                }
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_log",
            |caller: Caller<'_, HostState>, level: u32, ptr: u32, len: u32| {
                handle_nv_host_log(&caller, level, ptr, len);
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_nv_host_call(
    caller: &mut Caller<'_, HostState>,
    service_id: u32,
    schema_hash: u64,
    method_id: u32,
    req_ptr: u32,
    req_len: u32,
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
    async_req_id: u64,
) -> i32 {
    // Clearing any forgotten stashed sync reply prevents stale replies from leaking across calls.
    caller.data_mut().stashed_reply = None;

    if (req_len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES {
        return NvModStatus::InvalidArg.as_i32();
    }

    // Read request bytes out of guest linear memory (non-re-entrant, bounds-checked).
    let req_bytes = match read_guest_bytes(caller, req_ptr, req_len) {
        Ok(b) => b,
        Err(st) => return st.as_i32(),
    };

    // Policy-checked `NV_IFACE_HOST = 5` `SERVICE_WINDOW` calls (block arbitrary `SERVICE_CHANNEL`).
    if service_id == SERVICE_WINDOW {
        return handle_service_window(
            caller,
            method_id,
            async_req_id,
            &req_bytes,
            resp_ptr,
            resp_cap,
            resp_len_out,
        );
    }

    // Async cancel sentinel (`method_id == 0`).
    if method_id == 0 {
        if async_req_id != 0 {
            let dispatcher = Arc::clone(&caller.data().dispatcher);
            let queues = Arc::clone(&caller.data().queues);
            queues
                .pending_post_replies
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&async_req_id);
            let _ = dispatcher.cancel_call(async_req_id);
        }
        return NvModStatus::Ok.as_i32();
    }

    let proxy = Arc::clone(&caller.data().proxy);
    let dispatcher = Arc::clone(&caller.data().dispatcher);
    let queues = Arc::clone(&caller.data().queues);

    match proxy.evaluate_call(service_id, method_id, &req_bytes) {
        ProxyAction::Deny(status) => status.as_i32(),
        ProxyAction::LocalReply { status, payload } => {
            if async_req_id == 0 {
                write_sync_reply(caller, status.as_i32(), &payload, resp_ptr, resp_cap, resp_len_out)
            } else {
                queues.push_completion(async_req_id, status.as_i32(), payload);
                NvModStatus::Ok.as_i32()
            }
        }
        ProxyAction::CancelNotifications { os_ids } => {
            for os_id in os_ids {
                let mut w = ByteWriter::with_capacity(4 + os_id.len());
                if w.put_str(&os_id).is_ok() {
                    dispatcher.call_sync(
                        InterfaceId(SVC_NOTIFICATIONS),
                        None,
                        5,
                        w.as_slice(),
                        |_, _| (),
                    );
                }
            }
            if async_req_id == 0 {
                write_sync_reply(caller, NvModStatus::Ok.as_i32(), &[], resp_ptr, resp_cap, resp_len_out)
            } else {
                queues.push_completion(async_req_id, NvModStatus::Ok.as_i32(), Vec::new());
                NvModStatus::Ok.as_i32()
            }
        }
        ProxyAction::Forward { req, post_reply } => {
            let expected_schema = (schema_hash != 0).then_some(schema_hash);
            if async_req_id == 0 {
                let (status, reply_owned) = dispatcher.call_sync(
                    InterfaceId(service_id),
                    expected_schema,
                    method_id,
                    &req,
                    |st, reply| {
                        let filtered = proxy.apply_post_reply(&post_reply, st, reply);
                        (st, filtered.into_owned())
                    },
                );
                write_sync_reply(caller, status, &reply_owned, resp_ptr, resp_cap, resp_len_out)
            } else {
                if post_reply != PostReplyAction::None {
                    queues
                        .pending_post_replies
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(async_req_id, post_reply);
                }
                let tag = DirectCallTag {
                    group: proxy.reload_gen(),
                    call_id: async_req_id,
                };
                dispatcher.call(tag, InterfaceId(service_id), expected_schema, method_id, &req);
                NvModStatus::Ok.as_i32()
            }
        }
    }
}

fn handle_service_window(
    caller: &mut Caller<'_, HostState>,
    method_id: u32,
    request_id: u64,
    req: &[u8],
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
) -> i32 {
    if method_id == METHOD_WINDOW_REQUEST_FRAME {
        caller.data().queues.trigger_wake();
        let _ = write_u32_to_guest(caller, resp_len_out, 0);
        return NvModStatus::Ok.as_i32();
    }
    // Only allow safe policy-checked window methods (`METHOD_WINDOW_SET_INSPECTOR`).
    if method_id != METHOD_WINDOW_SET_INSPECTOR {
        return NvModStatus::PermissionDenied.as_i32();
    }
    let Some(cb) = caller.data().host_callbacks else {
        return NvModStatus::Unsupported.as_i32();
    };
    let Some(invoke) = cb.invoke else {
        return NvModStatus::Unsupported.as_i32();
    };
    let cap = (resp_cap as usize).min(MAX_HOST_RPC_PAYLOAD_BYTES);
    let mut out_buf = vec![0u8; cap];
    let mut out_len: usize = 0;
    // SAFETY: `cb` was bound by `SurfaceRuntime` for the lifetime of this app on the owner thread.
    let rc = unsafe {
        invoke(
            cb.host_ctx,
            SERVICE_WINDOW,
            method_id,
            request_id,
            NvBufferSlice::from_slice(req),
            if cap == 0 {
                core::ptr::null_mut()
            } else {
                out_buf.as_mut_ptr()
            },
            cap,
            &raw mut out_len,
        )
    };
    let status = match NvHostStatus::from_i32(rc) {
        NvHostStatus::Ok => NvModStatus::Ok.as_i32(),
        NvHostStatus::Unsupported => NvModStatus::Unsupported.as_i32(),
        NvHostStatus::PermissionDenied => NvModStatus::PermissionDenied.as_i32(),
        NvHostStatus::InvalidArg => NvModStatus::InvalidArg.as_i32(),
        NvHostStatus::NotFound => NvModStatus::NotFound.as_i32(),
        NvHostStatus::Cancelled => NvModStatus::Cancelled.as_i32(),
        NvHostStatus::IoError => NvModStatus::IoError.as_i32(),
        _ => NvModStatus::InternalError.as_i32(),
    };
    let written = out_len.min(out_buf.len());
    write_sync_reply(caller, status, &out_buf[..written], resp_ptr, resp_cap, resp_len_out)
}

fn handle_nv_host_take_reply(
    caller: &mut Caller<'_, HostState>,
    resp_ptr: u32,
    resp_len: u32,
) -> i32 {
    // Always clear stash immediately even if caller passes a mismatched length.
    let Some(stashed) = caller.data_mut().stashed_reply.take() else {
        return NvModStatus::InvalidArg.as_i32();
    };
    if resp_len as usize != stashed.len() {
        return NvModStatus::InvalidArg.as_i32();
    }
    match write_guest_bytes(caller, resp_ptr, &stashed) {
        Ok(()) => NvModStatus::Ok.as_i32(),
        Err(st) => st.as_i32(),
    }
}

fn handle_nv_host_log(caller: &Caller<'_, HostState>, level: u32, ptr: u32, len: u32) {
    let clamped_len = (len as usize).min(MAX_LOG_MESSAGE_BYTES);
    let monotonic_ms = caller.data().monotonic_ms();
    let Some(mem) = caller.data().memory else {
        return;
    };
    let data = mem.data(caller);
    let start = ptr as usize;
    let Some(end) = start.checked_add(clamped_len) else {
        return;
    };
    let Some(slice) = data.get(start..end) else {
        return;
    };
    caller
        .data()
        .logs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(GuestLogLevel::from_raw(level), monotonic_ms, slice);
}

fn write_sync_reply(
    caller: &mut Caller<'_, HostState>,
    status: i32,
    payload: &[u8],
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
) -> i32 {
    if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
        let _ = write_u32_to_guest(caller, resp_len_out, 0);
        return NvModStatus::InvalidArg.as_i32();
    }
    if payload.len() > (resp_cap as usize) {
        // Only stash positive/Ok replies exceeding scratch cap; errors still report length 0 if oversized.
        if status == NvModStatus::Ok.as_i32() {
            caller.data_mut().stashed_reply = Some(payload.to_vec());
            if write_u32_to_guest(caller, resp_len_out, payload.len() as u32).is_err() {
                caller.data_mut().stashed_reply = None;
                return NvModStatus::InvalidArg.as_i32();
            }
            return NV_GUEST_STATUS_BUFFER_TOO_SMALL;
        }
        let _ = write_u32_to_guest(caller, resp_len_out, 0);
        return status;
    }
    if !payload.is_empty() && write_guest_bytes(caller, resp_ptr, payload).is_err() {
        return NvModStatus::InvalidArg.as_i32();
    }
    if resp_len_out != 0 && write_u32_to_guest(caller, resp_len_out, payload.len() as u32).is_err() {
        return NvModStatus::InvalidArg.as_i32();
    }
    status
}

fn read_guest_bytes(
    caller: &Caller<'_, HostState>,
    ptr: u32,
    len: u32,
) -> Result<Vec<u8>, NvModStatus> {
    if len == 0 {
        return Ok(Vec::new());
    }
    let Some(mem) = caller.data().memory else {
        return Err(NvModStatus::InternalError);
    };
    let start = ptr as usize;
    let end = start
        .checked_add(len as usize)
        .ok_or(NvModStatus::InvalidArg)?;
    let slice = mem
        .data(caller)
        .get(start..end)
        .ok_or(NvModStatus::InvalidArg)?;
    Ok(slice.to_vec())
}

fn write_guest_bytes(
    caller: &mut Caller<'_, HostState>,
    ptr: u32,
    bytes: &[u8],
) -> Result<(), NvModStatus> {
    if bytes.is_empty() {
        return Ok(());
    }
    let Some(mem) = caller.data().memory else {
        return Err(NvModStatus::InternalError);
    };
    let start = ptr as usize;
    let end = start
        .checked_add(bytes.len())
        .ok_or(NvModStatus::InvalidArg)?;
    let dst = mem
        .data_mut(caller)
        .get_mut(start..end)
        .ok_or(NvModStatus::InvalidArg)?;
    dst.copy_from_slice(bytes);
    Ok(())
}

fn write_u32_to_guest(
    caller: &mut Caller<'_, HostState>,
    ptr: u32,
    val: u32,
) -> Result<(), NvModStatus> {
    if ptr == 0 {
        return Ok(());
    }
    write_guest_bytes(caller, ptr, &val.to_le_bytes())
}
