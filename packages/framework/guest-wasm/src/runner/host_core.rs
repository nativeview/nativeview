//! Engine-agnostic guest host state ([`GuestHostCore`]), linear memory abstraction
//! ([`GuestMemoryAccess`]), and the 5 strictly non-re-entrant `nv_host` import handlers.

#![cfg_attr(
    not(any(feature = "engine-wasmi", feature = "engine-wasmtime")),
    allow(dead_code)
)]

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use nativeview_abi::{
    InterfaceId, NvBufferSlice, NvHostCallbacks, NvHostStatus, NvModStatus,
    MAX_HOST_RPC_PAYLOAD_BYTES, METHOD_WINDOW_REQUEST_FRAME, METHOD_WINDOW_SET_INSPECTOR,
    NV_GUEST_STATUS_BUFFER_TOO_SMALL, NV_HOST_CLOCK_MONOTONIC, NV_HOST_CLOCK_WALL_UTC,
    SERVICE_WINDOW,
};
use nativeview_codec::{ByteSink, ByteWriter};
use nv_runtime::direct::wire_dispatch::{DirectCallId, DirectCallTag, DirectWireDispatcher};

use crate::error::{GuestLogBuffer, GuestLogLevel, MAX_LOG_MESSAGE_BYTES};
use crate::policy::{OriginPolicyProxy, ProxyAction, SVC_NOTIFICATIONS};

use super::queues::{GuestAsyncQueues, PendingAsyncCall, MAX_PENDING_ASYNC_CALLS};

/// Maximum queued deferred `METHOD_WINDOW_SET_INSPECTOR` calls from a dedicated guest worker.
const MAX_DEFERRED_INSPECTOR_CALLS: usize = 64;

/// Deferred inspector RPC requests queued from a worker thread for owner-thread execution.
pub(crate) type DeferredInspectorQueue = Arc<Mutex<VecDeque<(u64, Vec<u8>)>>>;

/// Engine-agnostic mutable host state shared by all WASM execution backends.
pub(crate) struct GuestHostCore {
    pub(crate) proxy: Arc<OriginPolicyProxy>,
    pub(crate) dispatcher: Arc<DirectWireDispatcher>,
    pub(crate) queues: Arc<GuestAsyncQueues>,
    pub(crate) logs: Arc<Mutex<GuestLogBuffer>>,
    pub(crate) start_instant: Instant,
    pub(crate) stashed_reply: Option<Vec<u8>>,
    pub(crate) host_callbacks: Option<NvHostCallbacks>,
    /// When running on a dedicated worker thread, `METHOD_WINDOW_SET_INSPECTOR` requests are
    /// queued here for safe execution on the UI/owner thread instead of invoking raw
    /// `host_callbacks` from the worker thread.
    pub(crate) deferred_inspector_calls: Option<DeferredInspectorQueue>,
    pub(crate) abi_validated: bool,
}

// SAFETY: `NvHostCallbacks` is a plain C function-pointer table whose `host_ctx` is only
// dereferenced on the surface owner thread while `WasmGuestApp` is bound to `SurfaceRuntime`.
unsafe impl Send for GuestHostCore {}

impl GuestHostCore {
    #[inline]
    pub(crate) fn monotonic_ms(&self) -> u64 {
        self.start_instant.elapsed().as_millis() as u64
    }
}

/// Engine-agnostic view over a guest instance's linear memory during an `nv_host_*` import call.
pub(crate) trait GuestMemoryAccess {
    /// Total byte length of guest linear memory (0 if memory is not yet bound).
    fn byte_len(&self) -> usize;

    /// Copies `len` bytes starting at `ptr` out of guest linear memory.
    fn read_bytes(&self, ptr: u32, len: u32) -> Result<Vec<u8>, NvModStatus> {
        if len == 0 {
            return Ok(Vec::new());
        }
        self.read_slice(ptr, len).map(<[u8]>::to_vec)
    }

    /// Borrows `len` bytes starting at `ptr` from guest linear memory.
    fn read_slice(&self, ptr: u32, len: u32) -> Result<&[u8], NvModStatus>;

    /// Copies `bytes` into guest linear memory starting at `ptr`.
    fn write_bytes(&mut self, ptr: u32, bytes: &[u8]) -> Result<(), NvModStatus>;

    /// Writes a little-endian `u32` to `ptr`, ignoring null (`ptr == 0`).
    fn write_u32(&mut self, ptr: u32, val: u32) -> Result<(), NvModStatus> {
        if ptr == 0 {
            return Ok(());
        }
        self.write_bytes(ptr, &val.to_le_bytes())
    }
}

/// Byte range `ptr..ptr + len` of guest linear memory (`InvalidArg` on overflow).
#[inline]
pub(crate) fn guest_range(ptr: u32, len: usize) -> Result<core::ops::Range<usize>, NvModStatus> {
    let start = ptr as usize;
    let end = start.checked_add(len).ok_or(NvModStatus::InvalidArg)?;
    Ok(start..end)
}

/// Zero-copy mutable linear-memory adapter over an engine's `Memory::data_and_store_mut` slice
/// (`None` while the guest exports no memory).
pub(crate) struct SliceMemory<'a>(pub(crate) Option<&'a mut [u8]>);

impl GuestMemoryAccess for SliceMemory<'_> {
    #[inline]
    fn byte_len(&self) -> usize {
        self.0.as_deref().map_or(0, <[u8]>::len)
    }

    fn read_slice(&self, ptr: u32, len: u32) -> Result<&[u8], NvModStatus> {
        if len == 0 {
            return Ok(&[]);
        }
        let data = self.0.as_deref().ok_or(NvModStatus::InternalError)?;
        data.get(guest_range(ptr, len as usize)?).ok_or(NvModStatus::InvalidArg)
    }

    fn write_bytes(&mut self, ptr: u32, bytes: &[u8]) -> Result<(), NvModStatus> {
        if bytes.is_empty() {
            return Ok(());
        }
        let data = self.0.as_deref_mut().ok_or(NvModStatus::InternalError)?;
        let dst = data.get_mut(guest_range(ptr, bytes.len())?).ok_or(NvModStatus::InvalidArg)?;
        dst.copy_from_slice(bytes);
        Ok(())
    }
}

/// Zero-copy read-only linear-memory adapter (`nv_host_log`).
pub(crate) struct ReadOnlyMemory<'a>(pub(crate) &'a [u8]);

impl GuestMemoryAccess for ReadOnlyMemory<'_> {
    #[inline]
    fn byte_len(&self) -> usize {
        self.0.len()
    }

    fn read_slice(&self, ptr: u32, len: u32) -> Result<&[u8], NvModStatus> {
        if len == 0 {
            return Ok(&[]);
        }
        self.0.get(guest_range(ptr, len as usize)?).ok_or(NvModStatus::InvalidArg)
    }

    fn write_bytes(&mut self, _ptr: u32, _bytes: &[u8]) -> Result<(), NvModStatus> {
        Err(NvModStatus::InternalError)
    }
}

/// Handles `nv_host.nv_host_call` against `core` and `mem`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_nv_host_call(
    core: &mut GuestHostCore,
    mem: &mut impl GuestMemoryAccess,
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
    core.stashed_reply = None;

    // Reject any host call attempted during WASM `start` or before `nv_guest_abi_info` passes.
    if !core.abi_validated {
        return NvModStatus::PermissionDenied.as_i32();
    }

    if (req_len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES {
        return NvModStatus::InvalidArg.as_i32();
    }

    // Read request bytes out of guest linear memory (non-re-entrant, bounds-checked).
    let req_bytes = match mem.read_bytes(req_ptr, req_len) {
        Ok(b) => b,
        Err(st) => return st.as_i32(),
    };

    // Policy-checked `NV_IFACE_HOST = 5` `SERVICE_WINDOW` calls (block arbitrary `SERVICE_CHANNEL`).
    if service_id == SERVICE_WINDOW {
        return handle_service_window(
            core,
            mem,
            method_id,
            async_req_id,
            &req_bytes,
            resp_ptr,
            resp_cap,
            resp_len_out,
        );
    }

    // Async cancel sentinel (`method_id == 0`).
    // Never drop `PostReplyAction` for an in-flight call until `cancel_call` confirms cancellation
    // (meaning `on_reply` will never fire) or `on_reply` consumes it on completion.
    if method_id == 0 {
        if async_req_id != 0 {
            let dispatcher = Arc::clone(&core.dispatcher);
            let queues = Arc::clone(&core.queues);
            let matching_ids: Vec<u64> = queues
                .pending_calls
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .filter(|(_, entry)| entry.guest_req_id == async_req_id)
                .map(|(&internal_id, _)| internal_id)
                .collect();
            for internal_id in matching_ids {
                if dispatcher.cancel_call(internal_id) > 0 {
                    let cancelled = queues
                        .pending_calls
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&internal_id);
                    if let Some(call) = cancelled {
                        core.proxy.abandon_call(&call.post_reply);
                    }
                }
            }
        }
        return NvModStatus::Ok.as_i32();
    }

    let proxy = Arc::clone(&core.proxy);
    let dispatcher = Arc::clone(&core.dispatcher);
    let queues = Arc::clone(&core.queues);

    match proxy.evaluate_call(service_id, method_id, &req_bytes) {
        ProxyAction::Deny(status) => status.as_i32(),
        ProxyAction::LocalReply { status, payload } => {
            if async_req_id == 0 {
                write_sync_reply(
                    core,
                    mem,
                    status.as_i32(),
                    &payload,
                    resp_ptr,
                    resp_cap,
                    resp_len_out,
                )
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
                write_sync_reply(
                    core,
                    mem,
                    NvModStatus::Ok.as_i32(),
                    &[],
                    resp_ptr,
                    resp_cap,
                    resp_len_out,
                )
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
                let written = write_sync_reply(
                    core,
                    mem,
                    status,
                    &reply_owned,
                    resp_ptr,
                    resp_cap,
                    resp_len_out,
                );
                proxy.release_early_events(
                    &post_reply,
                    status,
                    &reply_owned,
                    |svc, id, flags, bytes| queues.push_event(svc, id, flags, bytes),
                );
                written
            } else {
                let internal_call_id = queues.next_call_id();
                {
                    let mut map = queues
                        .pending_calls
                        .lock()
                        .unwrap_or_else(|e| e.into_inner());
                    if map.len() >= MAX_PENDING_ASYNC_CALLS {
                        proxy.abandon_call(&post_reply);
                        return NvModStatus::IoError.as_i32();
                    }
                    map.insert(
                        internal_call_id,
                        PendingAsyncCall {
                            guest_req_id: async_req_id,
                            post_reply,
                        },
                    );
                }
                let tag = DirectCallTag {
                    group: proxy.reload_gen(),
                    call_id: DirectCallId(internal_call_id),
                };
                dispatcher.call(
                    tag,
                    InterfaceId(service_id),
                    expected_schema,
                    method_id,
                    &req,
                );
                NvModStatus::Ok.as_i32()
            }
        }
    }
}

/// Handles `SERVICE_WINDOW` calls (`METHOD_WINDOW_REQUEST_FRAME` and local-dev
/// `METHOD_WINDOW_SET_INSPECTOR`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn handle_service_window(
    core: &mut GuestHostCore,
    mem: &mut impl GuestMemoryAccess,
    method_id: u32,
    request_id: u64,
    req: &[u8],
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
) -> i32 {
    if method_id == METHOD_WINDOW_REQUEST_FRAME {
        core.queues.trigger_wake();
        let _ = mem.write_u32(resp_len_out, 0);
        return NvModStatus::Ok.as_i32();
    }
    // `METHOD_WINDOW_SET_INSPECTOR` is restricted to explicit local dev mode.
    if method_id != METHOD_WINDOW_SET_INSPECTOR {
        return NvModStatus::PermissionDenied.as_i32();
    }
    if !core.proxy.allow_local_dev() {
        return NvModStatus::PermissionDenied.as_i32();
    }
    // Validate guest response buffer range BEFORE allocating any host scratch buffer.
    let cap = resp_cap as usize;
    if cap > MAX_HOST_RPC_PAYLOAD_BYTES {
        return NvModStatus::InvalidArg.as_i32();
    }
    if cap > 0 {
        let Some(end) = (resp_ptr as usize).checked_add(cap) else {
            return NvModStatus::InvalidArg.as_i32();
        };
        if end > mem.byte_len() {
            return NvModStatus::InvalidArg.as_i32();
        }
    }
    if let Some(ref deferred) = core.deferred_inspector_calls {
        let mut q = deferred.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_DEFERRED_INSPECTOR_CALLS {
            let _ = q.pop_front();
        }
        q.push_back((request_id, req.to_vec()));
        drop(q);
        let _ = mem.write_u32(resp_len_out, 0);
        return NvModStatus::Ok.as_i32();
    }
    let Some(cb) = core.host_callbacks else {
        return NvModStatus::Unsupported.as_i32();
    };
    let Some(invoke) = cb.invoke else {
        return NvModStatus::Unsupported.as_i32();
    };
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
        NvHostStatus::SchemaMismatch => NvModStatus::SchemaMismatch.as_i32(),
        _ => NvModStatus::InternalError.as_i32(),
    };
    let written = out_len.min(out_buf.len());
    write_sync_reply(
        core,
        mem,
        status,
        &out_buf[..written],
        resp_ptr,
        resp_cap,
        resp_len_out,
    )
}

/// Handles `nv_host.nv_host_take_reply`.
pub(crate) fn handle_nv_host_take_reply(
    core: &mut GuestHostCore,
    mem: &mut impl GuestMemoryAccess,
    resp_ptr: u32,
    resp_len: u32,
) -> i32 {
    if !core.abi_validated {
        return NvModStatus::PermissionDenied.as_i32();
    }
    // Always clear stash immediately even if caller passes a mismatched length.
    let Some(stashed) = core.stashed_reply.take() else {
        return NvModStatus::InvalidArg.as_i32();
    };
    if resp_len as usize != stashed.len() {
        return NvModStatus::InvalidArg.as_i32();
    }
    match mem.write_bytes(resp_ptr, &stashed) {
        Ok(()) => NvModStatus::Ok.as_i32(),
        Err(st) => st.as_i32(),
    }
}

/// Handles `nv_host.nv_host_wake`.
pub(crate) fn handle_nv_host_wake(core: &GuestHostCore) {
    core.queues.trigger_wake();
}

/// Handles `nv_host.nv_host_clock_ms`.
pub(crate) fn handle_nv_host_clock_ms(core: &GuestHostCore, kind: u32) -> u64 {
    match kind {
        NV_HOST_CLOCK_MONOTONIC => core.monotonic_ms(),
        NV_HOST_CLOCK_WALL_UTC => SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64),
        _ => 0,
    }
}

/// Handles `nv_host.nv_host_log`.
pub(crate) fn handle_nv_host_log(
    core: &GuestHostCore,
    mem: &impl GuestMemoryAccess,
    level: u32,
    ptr: u32,
    len: u32,
) {
    let clamped_len = (len as usize).min(MAX_LOG_MESSAGE_BYTES) as u32;
    let monotonic_ms = core.monotonic_ms();
    let Ok(slice) = mem.read_slice(ptr, clamped_len) else {
        return;
    };
    core.logs
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(GuestLogLevel::from_u32(level), monotonic_ms, slice);
}

/// Writes a synchronous reply into guest linear memory, stashing overflow replies for
/// `nv_host_take_reply`.
pub(crate) fn write_sync_reply(
    core: &mut GuestHostCore,
    mem: &mut impl GuestMemoryAccess,
    status: i32,
    payload: &[u8],
    resp_ptr: u32,
    resp_cap: u32,
    resp_len_out: u32,
) -> i32 {
    if payload.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
        let _ = mem.write_u32(resp_len_out, 0);
        return NvModStatus::InvalidArg.as_i32();
    }
    if payload.len() > (resp_cap as usize) {
        if status == NvModStatus::Ok.as_i32() {
            core.stashed_reply = Some(payload.to_vec());
            if mem.write_u32(resp_len_out, payload.len() as u32).is_err() {
                core.stashed_reply = None;
                return NvModStatus::InvalidArg.as_i32();
            }
            return NV_GUEST_STATUS_BUFFER_TOO_SMALL;
        }
        let _ = mem.write_u32(resp_len_out, 0);
        return status;
    }
    if !payload.is_empty() && mem.write_bytes(resp_ptr, payload).is_err() {
        return NvModStatus::InvalidArg.as_i32();
    }
    if resp_len_out != 0 && mem.write_u32(resp_len_out, payload.len() as u32).is_err() {
        return NvModStatus::InvalidArg.as_i32();
    }
    status
}
