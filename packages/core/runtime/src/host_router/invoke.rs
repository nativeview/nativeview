//! Host-side service invocation (`invoke_from_host`) for [`super::RuntimeHostRouter`].

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nativeview_abi::{
    DirectHostRegistry, DirectWireBridgeRegistry, HostRequestId, HostServiceId, InterfaceId,
    NvBufferSlice, NvHostInvokeCompleteFn, NvHostStatus, SurfaceToken,
    NV_HOST_METHOD_VERIFY_SCHEMA, NV_HYBRID_INTERFACE_ID_BASE, NV_SERVICE_WINDOW,
};
use nativeview_host_services::InvokeResult;

use super::caller_slots::{
    cancel_entry_unlocked, deliver_completion, CallerEntry, CommitOutcome, DirectBridgeCancel,
    DirectFinish, EntryState, HostCallerGuard, HostCallerSlots, HostCompletionTarget, SyncOutBuf,
};
use super::events::{
    direct_bridge_on_done, mod_status_to_host_status, write_error_to_out_buf,
    write_reply_to_out_buf,
};
use super::{AcquiredBackend, HostRouterShared};

unsafe fn deliver_commit_outcome(
    outcome: CommitOutcome,
    host_req_id: u64,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    zero_out_len: bool,
) -> i32 {
    match outcome {
        CommitOutcome::Armed => {
            if zero_out_len && !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            if !out_request_id.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_request_id` pointer.
                unsafe { *out_request_id = HostRequestId(host_req_id) };
            }
            NvHostStatus::Pending.as_i32()
        }
        CommitOutcome::Deferred(entry, status, payload, _drain_guard) => {
            if zero_out_len && !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            if !out_request_id.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_request_id` pointer.
                unsafe { *out_request_id = HostRequestId(host_req_id) };
            }
            deliver_completion(entry, status.as_i32(), payload.into_raw());
            NvHostStatus::Pending.as_i32()
        }
        CommitOutcome::CancelledBeforePending(entry) => {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            cancel_entry_unlocked(entry, false);
            NvHostStatus::Cancelled.as_i32()
        }
    }
}

unsafe fn finalize_pending(
    slots: &HostCallerSlots,
    guard: &mut HostCallerGuard<'_>,
    host_req_id: u64,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    zero_out_len: bool,
) -> i32 {
    let outcome = slots.commit_pending(host_req_id);
    guard.disarm();
    // SAFETY: Caller verified pointer alignment.
    unsafe { deliver_commit_outcome(outcome, host_req_id, out_len, out_request_id, zero_out_len) }
}

/// Core implementation of host-side `invoke_host_service` on [`HostRouterShared`].
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn invoke_from_host(
    shared: &Arc<HostRouterShared>,
    owner_tag: u64,
    service_id: HostServiceId,
    method_id: u32,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
    out_request_id: *mut HostRequestId,
    on_complete: Option<NvHostInvokeCompleteFn>,
    complete_ctx: *mut c_void,
    cached_surface_token: &AtomicU64,
) -> i32 {
    if (!out_len.is_null() && !out_len.is_aligned())
        || (!out_request_id.is_null() && !out_request_id.is_aligned())
    {
        return NvHostStatus::InvalidArg.as_i32();
    }
    // SAFETY: Caller guarantees `request` is readable for `request.len` bytes when valid.
    let Some(req_bytes) = (unsafe { request.try_as_slice() }) else {
        if !out_len.is_null() {
            // SAFETY: Caller supplied a writable aligned `out_len` pointer.
            unsafe { *out_len = 0 };
        }
        return NvHostStatus::InvalidArg.as_i32();
    };
    if !out_request_id.is_null() {
        // SAFETY: Caller supplied a writable aligned `out_request_id` pointer.
        unsafe { *out_request_id = HostRequestId(0) };
    }
    let target = on_complete.map(|cb| HostCompletionTarget {
        cb,
        ctx: complete_ctx,
    });

    // 1. Schema verification (`method_id == NV_HOST_METHOD_VERIFY_SCHEMA (0)`).
    //    Payload: 8-byte LE `client_schema_hash` followed by optional UTF-8 `service_name`.
    //    Runs against `DirectHostRegistry` first so schema/service-ID drift fails loudly with
    //    `NV_HOST_SCHEMA_MISMATCH (-9)` + diagnostic message naming the service and both hashes.
    if method_id == NV_HOST_METHOD_VERIFY_SCHEMA {
        let Some((client_schema_hash, service_name)) = req_bytes.split_first_chunk() else {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            return NvHostStatus::InvalidArg.as_i32();
        };
        let client_schema_hash = u64::from_le_bytes(*client_schema_hash);
        let Ok(service_name) = std::str::from_utf8(service_name) else {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            return NvHostStatus::InvalidArg.as_i32();
        };
        let iface = InterfaceId(service_id.raw());
        return match DirectHostRegistry::global().verify_schema(
            iface,
            client_schema_hash,
            service_name,
        ) {
            Ok(true) => {
                if !out_len.is_null() {
                    // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                    unsafe { *out_len = 0 };
                }
                NvHostStatus::Ok.as_i32()
            }
            Ok(false) => {
                if !out_len.is_null() {
                    // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                    unsafe { *out_len = 0 };
                }
                NvHostStatus::Unsupported.as_i32()
            }
            Err(msg) => {
                // SAFETY: `out_buf`, `out_cap`, `out_len` validated by caller contract.
                unsafe {
                    write_error_to_out_buf(
                        NvHostStatus::SchemaMismatch,
                        &msg,
                        out_buf,
                        out_cap,
                        out_len,
                    )
                }
            }
        };
    }

    // 2. Try installed `RuntimeHostRouter` backend (`Callbacks` or `Provider`).
    let backend_rc = match shared.acquire_backend() {
        AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
        AcquiredBackend::Callbacks(slot_guard) => {
            let cb = slot_guard.callbacks();
            if let Some(invoke_fn) = cb.invoke {
                let host_req_id = shared.host_caller_slots.alloc_id();
                shared.host_caller_slots.insert(CallerEntry {
                    request_id: host_req_id,
                    owner_tag,
                    state: EntryState::InInvoke {
                        cancel_requested: false,
                        deferred: None,
                    },
                    target,
                    sync_out: None,
                    direct_cancel: None,
                    provider_sink: None,
                });
                let mut guard = HostCallerGuard::new(&shared.host_caller_slots, host_req_id);
                // SAFETY: `slot_guard` drains cross-thread clear/replace until this call returns.
                let rc = unsafe {
                    invoke_fn(
                        cb.host_ctx,
                        service_id.raw(),
                        method_id,
                        host_req_id,
                        request,
                        out_buf,
                        out_cap,
                        out_len,
                    )
                };
                if NvHostStatus::from_i32(rc) == NvHostStatus::Pending {
                    // SAFETY: `out_len` and `out_request_id` checked aligned above.
                    unsafe {
                        finalize_pending(
                            &shared.host_caller_slots,
                            &mut guard,
                            host_req_id,
                            out_len,
                            out_request_id,
                            false,
                        )
                    }
                } else {
                    rc
                }
            } else {
                NvHostStatus::Unsupported.as_i32()
            }
        }
        AcquiredBackend::Provider(provider) => {
            let host_req_id = shared.host_caller_slots.alloc_id();
            shared.host_caller_slots.insert(CallerEntry {
                request_id: host_req_id,
                owner_tag,
                state: EntryState::InInvoke {
                    cancel_requested: false,
                    deferred: None,
                },
                target,
                sync_out: None,
                direct_cancel: None,
                provider_sink: provider.host_completion_sink().cloned(),
            });
            let mut guard = HostCallerGuard::new(&shared.host_caller_slots, host_req_id);
            match provider.invoke_raw_with_id(service_id.raw(), method_id, host_req_id, req_bytes) {
                Ok(InvokeResult::Ready(bytes)) => {
                    drop(guard);
                    write_reply_to_out_buf(
                        NvHostStatus::Ok,
                        bytes.as_slice(),
                        out_buf,
                        out_cap,
                        out_len,
                    )
                }
                Ok(InvokeResult::Pending { .. }) => {
                    // SAFETY: `out_len` and `out_request_id` checked aligned above.
                    unsafe {
                        finalize_pending(
                            &shared.host_caller_slots,
                            &mut guard,
                            host_req_id,
                            out_len,
                            out_request_id,
                            true,
                        )
                    }
                }
                Err(err) => {
                    if !out_len.is_null() {
                        // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                        unsafe { *out_len = 0 };
                    }
                    err.to_status().as_i32()
                }
            }
        }
    };

    if backend_rc != NvHostStatus::Unsupported.as_i32() {
        return backend_rc;
    }

    // 3. Fallback to Direct-FFI wire bridge when registered in `DirectHostRegistry`.
    let iface = InterfaceId(service_id.raw());
    let Some((ops, schema_hash, keep_alive)) =
        DirectHostRegistry::global().acquire_by_interface_id(iface)
    else {
        if iface.0 > NV_SERVICE_WINDOW
            && iface.0 < NV_HYBRID_INTERFACE_ID_BASE
            && !DirectHostRegistry::global().is_empty()
        {
            let registered = DirectHostRegistry::global()
                .registered_services_snapshot()
                .into_iter()
                .map(|(id, hash)| format!("0x{:08X} (schema_hash=0x{hash:016X})", id.0))
                .collect::<Vec<_>>()
                .join(", ");
            let msg = format!(
                "service-ID/schema mismatch: client invoked retired manual service_id=0x{:08X} (expected XXH64 ID >= 0x{NV_HYBRID_INTERFACE_ID_BASE:08X}); registered runtime services: [{registered}]; rebuild the module crate to regenerate stale bindings",
                iface.0
            );
            // SAFETY: `out_buf`, `out_cap`, `out_len` validated by caller contract.
            return unsafe {
                write_error_to_out_buf(
                    NvHostStatus::SchemaMismatch,
                    &msg,
                    out_buf,
                    out_cap,
                    out_len,
                )
            };
        }
        return NvHostStatus::Unsupported.as_i32();
    };
    if DirectWireBridgeRegistry::global().get(iface, schema_hash).is_none() {
        if let Some(bridge_hash) = DirectWireBridgeRegistry::global().registered_hash_for(iface) {
            let msg = format!(
                "schema mismatch for service_id=0x{:08X}: host ops schema_hash=0x{schema_hash:016X}, wire bridge schema_hash=0x{bridge_hash:016X}",
                iface.0
            );
            // SAFETY: `out_buf`, `out_cap`, `out_len` validated by caller contract.
            return unsafe {
                write_error_to_out_buf(
                    NvHostStatus::SchemaMismatch,
                    &msg,
                    out_buf,
                    out_cap,
                    out_len,
                )
            };
        }
        return NvHostStatus::Unsupported.as_i32();
    }
    let router_token = shared.router_token();
    if router_token == 0 {
        return NvHostStatus::Cancelled.as_i32();
    }
    let surface_token = SurfaceToken::from_u64(cached_surface_token.load(Ordering::Acquire));
    let host_req_id = shared.host_caller_slots.alloc_id();
    let mut sync_buf = SyncOutBuf {
        out_buf,
        out_cap,
        out_len,
        status: NvHostStatus::InternalError.as_i32(),
        completed: false,
    };
    shared.host_caller_slots.insert(CallerEntry {
        request_id: host_req_id,
        owner_tag,
        state: EntryState::InInvoke {
            cancel_requested: false,
            deferred: None,
        },
        target,
        sync_out: Some(&mut sync_buf as *mut SyncOutBuf),
        direct_cancel: Some(DirectBridgeCancel {
            interface_id: iface,
            schema_hash,
            ops,
            surface: surface_token,
            _keep_alive: keep_alive,
        }),
        provider_sink: None,
    });
    let mut guard = HostCallerGuard::new(&shared.host_caller_slots, host_req_id);
    // SAFETY: `ops` is pinned by `CallerEntry::direct_cancel._keep_alive` until completion,
    // cancellation, or `HostCallerGuard::drop` on unwind; `router_token` is a generational handle.
    let start_rc = unsafe {
        DirectWireBridgeRegistry::global().invoke_with_call_id(
            host_req_id,
            iface,
            schema_hash,
            ops,
            surface_token,
            method_id,
            req_bytes,
            direct_bridge_on_done,
            std::ptr::without_provenance_mut(router_token),
        )
    };
    let finish = shared
        .host_caller_slots
        .finish_direct_invoke(host_req_id, &sync_buf, start_rc);
    guard.disarm();
    match finish {
        DirectFinish::Sync(status) => status,
        DirectFinish::Failed => {
            if !out_len.is_null() {
                // SAFETY: Caller supplied a writable aligned `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            mod_status_to_host_status(start_rc).as_i32()
        }
        DirectFinish::Pending(outcome) => {
            // SAFETY: `out_len` and `out_request_id` checked aligned above.
            unsafe { deliver_commit_outcome(outcome, host_req_id, out_len, out_request_id, true) }
        }
    }
}

pub(super) unsafe extern "C" fn router_channel_publish(
    host_ctx: *mut c_void,
    channel_id: u32,
    flags: u32,
    payload: NvBufferSlice,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let res = nativeview_abi::catch_unwind_with(
        || {
            let Some(binding) = super::lookup_owner_binding(host_ctx) else {
                return NvHostStatus::Cancelled.as_i32();
            };
            // SAFETY: Caller guarantees `payload` is readable for `payload.len` bytes when valid.
            let Some(bytes) = (unsafe { payload.try_as_slice() }) else {
                return NvHostStatus::InvalidArg.as_i32();
            };
            if !binding.active.load(Ordering::Acquire) {
                return NvHostStatus::Cancelled.as_i32();
            }
            match binding.shared.acquire_backend() {
                AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
                AcquiredBackend::Callbacks(slot_guard) => {
                    let cb = slot_guard.callbacks();
                    let Some(pub_fn) = cb.channel_publish else {
                        return NvHostStatus::Unsupported.as_i32();
                    };
                    // SAFETY: `slot_guard` drains cross-thread `set_callbacks(None)`; `payload` validated.
                    unsafe { pub_fn(cb.host_ctx, channel_id, flags, payload) }
                }
                AcquiredBackend::Provider(provider) => {
                    let retain = (flags & nativeview_abi::NV_CHANNEL_FLAG_RETAIN) != 0;
                    match provider.channel_publish(channel_id, retain, bytes) {
                        Ok(()) => NvHostStatus::Ok.as_i32(),
                        Err(err) => err.to_status().as_i32(),
                    }
                }
            }
        },
        |_| (),
    );
    res.unwrap_or(NvHostStatus::InternalError.as_i32())
}

#[allow(clippy::too_many_arguments)]
pub(super) unsafe extern "C" fn router_invoke(
    host_ctx: *mut c_void,
    service_id: u32,
    method_id: u32,
    caller_request_id: u64,
    request: NvBufferSlice,
    out_buf: *mut u8,
    out_cap: usize,
    out_len: *mut usize,
) -> i32 {
    if host_ctx.is_null() {
        return NvHostStatus::InvalidArg.as_i32();
    }
    let res = nativeview_abi::catch_unwind_with(
        || {
            let Some(binding) = super::lookup_owner_binding(host_ctx) else {
                return NvHostStatus::Cancelled.as_i32();
            };
            // SAFETY: Caller guarantees `request` is readable for `request.len` bytes when valid.
            let Some(req_bytes) = (unsafe { request.try_as_slice() }) else {
                return NvHostStatus::InvalidArg.as_i32();
            };

            // Handle `SERVICE_WINDOW::METHOD_WINDOW_REQUEST_FRAME` centrally with 0 allocs.
            if service_id == nativeview_abi::SERVICE_WINDOW
                && method_id == nativeview_abi::METHOD_WINDOW_REQUEST_FRAME
            {
                if !out_len.is_null() {
                    // SAFETY: Caller supplied a writable `out_len` pointer.
                    unsafe { *out_len = 0 };
                }
                if binding.active.load(Ordering::Acquire) {
                    binding.frame_requested.store(true, Ordering::Release);
                    binding.shared.wake.trigger();
                }
                return NvHostStatus::Ok.as_i32();
            }

            if !binding.active.load(Ordering::Acquire) {
                return NvHostStatus::Cancelled.as_i32();
            }

            match binding.shared.acquire_backend() {
                AcquiredBackend::None => NvHostStatus::Unsupported.as_i32(),
                AcquiredBackend::Callbacks(slot_guard) => {
                    let cb = slot_guard.callbacks();
                    let Some(invoke_fn) = cb.invoke else {
                        return NvHostStatus::Unsupported.as_i32();
                    };
                    let Some(host_req_id) = binding.shared.sink.register_in_flight_for_owner(
                        binding.owner_tag,
                        caller_request_id,
                        service_id,
                        method_id,
                    ) else {
                        return NvHostStatus::InvalidArg.as_i32();
                    };
                    let mut in_flight = super::InFlightGuard::new(&binding.shared.sink, host_req_id);
                    if !binding.active.load(Ordering::Acquire) {
                        return NvHostStatus::Cancelled.as_i32();
                    }
                    // SAFETY: `invoke_fn` and `cb.host_ctx` remain valid while the acquired backend
                    // guard is held; `request`, `out_buf`, and `out_len` are validated by the caller.
                    let rc = unsafe {
                        invoke_fn(
                            cb.host_ctx,
                            service_id,
                            method_id,
                            host_req_id,
                            request,
                            out_buf,
                            out_cap,
                            out_len,
                        )
                    };
                    if NvHostStatus::from_i32(rc) == NvHostStatus::Pending {
                        in_flight.disarm();
                    }
                    rc
                }
                AcquiredBackend::Provider(provider) => {
                    let Some(host_req_id) = binding.shared.sink.register_in_flight_for_owner(
                        binding.owner_tag,
                        caller_request_id,
                        service_id,
                        method_id,
                    ) else {
                        return NvHostStatus::InvalidArg.as_i32();
                    };
                    let mut in_flight = super::InFlightGuard::new(&binding.shared.sink, host_req_id);
                    if !binding.active.load(Ordering::Acquire) {
                        return NvHostStatus::Cancelled.as_i32();
                    }
                    match provider.invoke_raw_with_id(service_id, method_id, host_req_id, req_bytes) {
                        Ok(InvokeResult::Ready(bytes)) => {
                            drop(in_flight);
                            if !out_len.is_null() {
                                // SAFETY: Caller provided a non-null writable `out_len` pointer.
                                unsafe { *out_len = bytes.len() };
                            }
                            if bytes.len() > out_cap {
                                return NvHostStatus::BufferTooSmall.as_i32();
                            }
                            if !bytes.is_empty() {
                                if out_buf.is_null() {
                                    return NvHostStatus::InvalidArg.as_i32();
                                }
                                // SAFETY: `out_buf` is non-null with capacity `out_cap >= bytes.len()`.
                                unsafe {
                                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_buf, bytes.len());
                                }
                            }
                            NvHostStatus::Ok.as_i32()
                        }
                        Ok(InvokeResult::Pending { .. }) => {
                            in_flight.disarm();
                            if !out_len.is_null() {
                                // SAFETY: Caller provided a non-null writable `out_len` pointer.
                                unsafe { *out_len = 0 };
                            }
                            NvHostStatus::Pending.as_i32()
                        }
                        Err(err) => err.to_status().as_i32(),
                    }
                }
            }
        },
        |_| (),
    );
    match res {
        Ok(code) => code,
        Err(_) => {
            if !out_len.is_null() {
                // SAFETY: Caller provided a non-null writable `out_len` pointer.
                unsafe { *out_len = 0 };
            }
            NvHostStatus::InternalError.as_i32()
        }
    }
}
