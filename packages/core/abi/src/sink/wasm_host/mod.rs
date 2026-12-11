//! Strictly non-re-entrant `nv_host` WASM import transport ([`WasmHostTransport`]) implementing
//! [`nativeview_codec::ByteTransport`] plus safe guest helpers ([`wasm_host_wake`],
//! [`wasm_host_clock_ms`], [`wasm_host_log`]).

mod syscalls;

use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nativeview_codec::{ByteTransport, CodecError, TransportDoneFn, TransportError};

use super::direct::NvModStatus;
use crate::guest::{
    MAX_HOST_RPC_PAYLOAD_BYTES, NV_GUEST_STATUS_BUFFER_TOO_SMALL, NV_HOST_CLOCK_MONOTONIC,
};
use crate::host::{HostServiceId, NvHostStatus, METHOD_WINDOW_REQUEST_FRAME, SERVICE_WINDOW};

use syscalls::SyscallBackend;
pub use syscalls::{wasm_host_clock_ms, wasm_host_log, wasm_host_wake, WasmHostSyscalls};

/// Stack scratch buffer capacity (4 KiB) for zero-allocation synchronous `nv_host_call` replies.
pub const WASM_HOST_SCRATCH_BYTES: usize = 4096;

/// High-bit tag partitioning [`WasmHostTransport`] async request IDs (`bit 63 == 1`) from
/// [`crate::LocalAsyncTable`] IDs (`bit 63 == 0`) so `nv_guest_direct_msg(COMPLETION)` dispatches
/// strictly to the single owning table.
pub const WASM_HOST_REQ_ID_BIT: u64 = 1u64 << 63;

/// Callback receiving incoming Direct-FFI push events delivered via `nv_guest_direct_msg(1, ...)`.
/// Returns `true` when the guest needs a re-render.
pub type WasmPushEventFn =
    Arc<dyn Fn(HostServiceId, u32, u32, &[u8]) -> bool + Send + Sync + 'static>;

struct PendingAsyncEntry {
    service_id: u32,
    schema_hash: u64,
    on_done: TransportDoneFn,
}

struct WasmHostState {
    backend: SyscallBackend,
    next_req_id: AtomicU64,
    schema_hashes: RwLock<HashMap<u32, u64>>,
    pending_async: Mutex<HashMap<u64, PendingAsyncEntry>>,
    push_listener: RwLock<Option<WasmPushEventFn>>,
}

impl WasmHostState {
    fn new(backend: SyscallBackend) -> Self {
        Self {
            backend,
            next_req_id: AtomicU64::new(1),
            schema_hashes: RwLock::new(HashMap::new()),
            pending_async: Mutex::new(HashMap::new()),
            push_listener: RwLock::new(None),
        }
    }

    #[inline]
    fn alloc_req_id(&self) -> u64 {
        loop {
            let seq = self.next_req_id.fetch_add(1, Ordering::Relaxed) & !WASM_HOST_REQ_ID_BIT;
            if seq != 0 {
                return WASM_HOST_REQ_ID_BIT | seq;
            }
        }
    }

    #[inline]
    fn effective_schema_hash(&self, service_id: u32, explicit_hash: u64) -> u64 {
        if explicit_hash != 0 {
            explicit_hash
        } else {
            self.schema_hash_for(service_id)
        }
    }

    #[inline]
    fn schema_hash_for(&self, service_id: u32) -> u64 {
        self.schema_hashes
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&service_id)
            .copied()
            .unwrap_or(0)
    }
}

fn status_payload_to_transport_err(status: i32, payload: &[u8]) -> TransportError {
    if status == NvModStatus::ErrMessage.as_i32() {
        return if !payload.is_empty() {
            TransportError::Internal(String::from_utf8_lossy(payload).into_owned())
        } else {
            TransportError::Status(status)
        };
    }
    if status < 0 {
        let mod_st = NvModStatus::from_i32(status);
        if !payload.is_empty() {
            let detail = String::from_utf8_lossy(payload).into_owned();
            return match mod_st {
                NvModStatus::InvalidArg => TransportError::Invalid(detail),
                NvModStatus::IoError => TransportError::Io(detail),
                NvModStatus::InternalError => TransportError::Internal(detail),
                other => TransportError::from(other),
            };
        }
        return TransportError::from(mod_st);
    }
    if status == NvModStatus::OkNone.as_i32() {
        return TransportError::Status(status);
    }
    TransportError::Codec(CodecError::BadEnum {
        ty: "NvModStatus",
        raw: i64::from(status),
    })
}

/// Non-re-entrant [`ByteTransport`] bridging generated `Wire<Mod>Client<WasmHostTransport>` calls
/// across `nv_host` linear-memory WASM imports into the host's `OriginPolicyProxy` and
/// `DirectWireDispatcher` / `DirectWireBridgeRegistry`.
#[derive(Clone)]
pub struct WasmHostTransport {
    state: Arc<WasmHostState>,
}

impl WasmHostTransport {
    /// Returns the process-wide [`WasmHostTransport`] backed by the `nv_host` WASM imports
    /// (or an unsupported stub on non-`wasm32` targets).
    #[must_use]
    pub fn global() -> Self {
        static GLOBAL: OnceLock<Arc<WasmHostState>> = OnceLock::new();
        let state = GLOBAL.get_or_init(|| {
            #[cfg(target_arch = "wasm32")]
            let backend = SyscallBackend::WasmImport;
            #[cfg(not(target_arch = "wasm32"))]
            let backend = SyscallBackend::Unsupported;
            Arc::new(WasmHostState::new(backend))
        });
        Self {
            state: Arc::clone(state),
        }
    }

    /// Creates an isolated [`WasmHostTransport`] backed by custom [`WasmHostSyscalls`] (for
    /// deterministic host-side unit tests and embedded harnesses).
    #[must_use]
    pub fn with_syscalls<S: WasmHostSyscalls + 'static>(syscalls: Arc<S>) -> Self {
        Self {
            state: Arc::new(WasmHostState::new(SyscallBackend::Custom(syscalls))),
        }
    }

    /// Registers a module's compile-time `schema_hash` for `service_id` so `nv_host_call` passes
    /// the exact hash to `DirectWireBridgeRegistry::get(service_id, schema_hash)`.
    pub fn register_schema_hash(&self, service_id: u32, schema_hash: u64) {
        self.state
            .schema_hashes
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(service_id, schema_hash);
    }

    /// Allocates a non-zero monotonic request ID from this transport's high-bit-tagged counter.
    #[must_use]
    #[inline]
    pub fn allocate_req_id(&self) -> u64 {
        self.state.alloc_req_id()
    }

    /// Returns `true` iff `req_id` belongs to the [`WasmHostTransport`] high-bit ID partition
    /// (`(req_id & WASM_HOST_REQ_ID_BIT) != 0`), as opposed to [`crate::LocalAsyncTable`].
    #[must_use]
    #[inline]
    pub const fn is_transport_req_id(req_id: u64) -> bool {
        (req_id & WASM_HOST_REQ_ID_BIT) != 0
    }

    /// Triggers the host wake bridge.
    #[inline]
    pub fn wake(&self) {
        self.state.backend.wake();
    }

    /// Reads monotonic (`0`) or UTC wall (`1`) milliseconds from the host clock.
    #[must_use]
    #[inline]
    pub fn clock_ms(&self, kind: u32) -> u64 {
        self.state.backend.clock_ms(kind)
    }

    /// Convenience helper reading the monotonic host clock (`kind = 0`).
    #[must_use]
    #[inline]
    pub fn monotonic_ms(&self) -> u64 {
        self.clock_ms(NV_HOST_CLOCK_MONOTONIC)
    }

    /// Emits a bounded UTF-8 log message to the host Dev Sheet ring buffer.
    #[inline]
    pub fn log(&self, level: u32, msg: &str) {
        self.state.backend.log(level, msg);
    }

    /// Installs or clears the callback invoked when `nv_guest_direct_msg(msg_kind = 1)` delivers
    /// a Direct-FFI push event.
    pub fn set_push_event_listener(&self, listener: Option<WasmPushEventFn>) {
        *self
            .state
            .push_listener
            .write()
            .unwrap_or_else(|e| e.into_inner()) = listener;
    }

    /// Delivers an asynchronous completion arriving from `nv_guest_direct_msg(msg_kind = 0)`.
    ///
    /// Returns `true` iff a matching pending async call existed and was completed.
    pub fn deliver_async_completion(&self, req_id: u64, status: i32, payload: &[u8]) -> bool {
        if !Self::is_transport_req_id(req_id) {
            return false;
        }
        let entry = self
            .state
            .pending_async
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&req_id);
        let Some(entry) = entry else {
            return false;
        };
        if status == NvModStatus::Ok.as_i32() {
            (entry.on_done)(Ok(payload));
        } else {
            (entry.on_done)(Err(status_payload_to_transport_err(status, payload)));
        }
        true
    }

    /// Delivers an inbound Direct-FFI push event arriving from `nv_guest_direct_msg(msg_kind = 1)`.
    pub fn deliver_push_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let listener = self
            .state
            .push_listener
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        listener.is_some_and(|cb| cb(service_id, event_id, flags, payload))
    }

    /// Cancels and drops every pending asynchronous continuation on teardown/detach, notifying the
    /// host with `method_id = 0` for each cancelled request.
    pub fn cancel_all_pending(&self) {
        let entries: Vec<(u64, PendingAsyncEntry)> = {
            let mut guard = self
                .state
                .pending_async
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            guard.drain().collect()
        };
        for (req_id, entry) in entries {
            let mut dummy_len = 0u32;
            let _ = self.state.backend.host_call(
                entry.service_id,
                entry.schema_hash,
                0,
                &[],
                &mut [],
                &mut dummy_len,
                req_id,
            );
            (entry.on_done)(Err(TransportError::Cancelled));
        }
    }

    /// Returns the number of currently in-flight asynchronous requests tracked by this transport.
    #[must_use]
    pub fn pending_async_count(&self) -> usize {
        self.state
            .pending_async
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }

    /// Bridges an `NV_IFACE_HOST = 5` `NvHostCallbacks::invoke` call onto `nv_host_wake` /
    /// `nv_host_call` (handling `SERVICE_WINDOW / METHOD_WINDOW_REQUEST_FRAME` via `wake()`).
    ///
    /// # Safety
    /// When `out_cap > 0`, `out_buf` must be writable for `out_cap` bytes; `out_len` must be null
    /// or writable.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn invoke_host_service(
        &self,
        service_id: u32,
        method_id: u32,
        request_id: u64,
        req: &[u8],
        out_buf: *mut u8,
        out_cap: usize,
        out_len: *mut usize,
    ) -> i32 {
        if service_id == SERVICE_WINDOW && method_id == METHOD_WINDOW_REQUEST_FRAME {
            if !out_len.is_null() {
                // SAFETY: Caller guarantees non-null `out_len` is writable.
                unsafe { out_len.write(0) };
            }
            self.wake();
            return NvHostStatus::Ok.as_i32();
        }
        if req.len() > MAX_HOST_RPC_PAYLOAD_BYTES || (out_cap > 0 && out_buf.is_null()) {
            return NvHostStatus::InvalidArg.as_i32();
        }
        let capped_out = out_cap.min(MAX_HOST_RPC_PAYLOAD_BYTES);
        let out_slice = if capped_out == 0 {
            &mut []
        } else {
            // SAFETY: Caller guarantees `out_buf` is writable for `out_cap` bytes when non-empty.
            unsafe { core::slice::from_raw_parts_mut(out_buf, capped_out) }
        };
        let mut resp_len = 0u32;
        let rc = self.state.backend.host_call(
            service_id,
            0,
            method_id,
            req,
            out_slice,
            &mut resp_len,
            request_id,
        );
        if rc == NV_GUEST_STATUS_BUFFER_TOO_SMALL {
            if !out_len.is_null() {
                // SAFETY: Caller guarantees non-null `out_len` is writable.
                unsafe { out_len.write(resp_len as usize) };
            }
            let _ = self.state.backend.take_reply(&mut []);
            return NvHostStatus::BufferTooSmall.as_i32();
        }
        if request_id != 0 && rc == NvHostStatus::Pending.as_i32() {
            if !out_len.is_null() {
                // SAFETY: Caller guarantees non-null `out_len` is writable.
                unsafe { out_len.write(0) };
            }
            return NvHostStatus::Pending.as_i32();
        }
        if rc == NvModStatus::Ok.as_i32() {
            let written = resp_len as usize;
            if written > capped_out {
                if !out_len.is_null() {
                    // SAFETY: Caller guarantees non-null `out_len` is writable.
                    unsafe { out_len.write(0) };
                }
                return NvHostStatus::InternalError.as_i32();
            }
            if !out_len.is_null() {
                // SAFETY: Caller guarantees non-null `out_len` is writable.
                unsafe { out_len.write(written) };
            }
            return NvHostStatus::Ok.as_i32();
        }
        if !out_len.is_null() {
            // SAFETY: Caller guarantees non-null `out_len` is writable.
            unsafe { out_len.write(0) };
        }
        match NvModStatus::from_i32(rc) {
            NvModStatus::Unsupported => NvHostStatus::Unsupported.as_i32(),
            NvModStatus::PermissionDenied => NvHostStatus::PermissionDenied.as_i32(),
            NvModStatus::InvalidArg => NvHostStatus::InvalidArg.as_i32(),
            NvModStatus::NotFound => NvHostStatus::NotFound.as_i32(),
            NvModStatus::Cancelled => NvHostStatus::Cancelled.as_i32(),
            NvModStatus::IoError => NvHostStatus::IoError.as_i32(),
            _ => NvHostStatus::InternalError.as_i32(),
        }
    }

    fn call_sync_inner(
        &self,
        service_id: u32,
        explicit_schema_hash: u64,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        if method_id == 0 {
            return Err(TransportError::Invalid(
                "method_id 0 is reserved for async cancellation".into(),
            ));
        }
        if req.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            return Err(TransportError::BufferOverflow {
                needed: req.len(),
                capacity: MAX_HOST_RPC_PAYLOAD_BYTES,
            });
        }
        let schema_hash = self
            .state
            .effective_schema_hash(service_id, explicit_schema_hash);
        let mut scratch = [0u8; WASM_HOST_SCRATCH_BYTES];
        let mut resp_len = 0u32;
        let status = self.state.backend.host_call(
            service_id,
            schema_hash,
            method_id,
            req,
            &mut scratch,
            &mut resp_len,
            0,
        );
        if status == NV_GUEST_STATUS_BUFFER_TOO_SMALL {
            let needed = resp_len as usize;
            if needed > MAX_HOST_RPC_PAYLOAD_BYTES {
                let _ = self.state.backend.take_reply(&mut []);
                return Err(TransportError::BufferOverflow {
                    needed,
                    capacity: MAX_HOST_RPC_PAYLOAD_BYTES,
                });
            }
            if needed <= WASM_HOST_SCRATCH_BYTES {
                let _ = self.state.backend.take_reply(&mut []);
                return Err(TransportError::Codec(CodecError::LenOverflow {
                    len: needed,
                    max: MAX_HOST_RPC_PAYLOAD_BYTES,
                }));
            }
            let mut big = vec![0u8; needed];
            let take_status = self.state.backend.take_reply(&mut big);
            if take_status == NvModStatus::Ok.as_i32() {
                on_reply(&big);
                return Ok(());
            }
            let err_payload: &[u8] = if take_status == NvModStatus::ErrMessage.as_i32() {
                &big
            } else {
                &[]
            };
            return Err(status_payload_to_transport_err(take_status, err_payload));
        }
        let written = resp_len as usize;
        if written > WASM_HOST_SCRATCH_BYTES {
            return Err(TransportError::BufferOverflow {
                needed: written,
                capacity: WASM_HOST_SCRATCH_BYTES,
            });
        }
        let reply = &scratch[..written];
        if status == NvModStatus::Ok.as_i32() {
            on_reply(reply);
            Ok(())
        } else {
            Err(status_payload_to_transport_err(status, reply))
        }
    }

    fn call_async_cancellable_inner(
        &self,
        service_id: u32,
        explicit_schema_hash: u64,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) -> Option<u64> {
        if method_id == 0 {
            on_done(Err(TransportError::Invalid(
                "method_id 0 is reserved for async cancellation".into(),
            )));
            return None;
        }
        if req.len() > MAX_HOST_RPC_PAYLOAD_BYTES {
            on_done(Err(TransportError::BufferOverflow {
                needed: req.len(),
                capacity: MAX_HOST_RPC_PAYLOAD_BYTES,
            }));
            return None;
        }
        let schema_hash = self
            .state
            .effective_schema_hash(service_id, explicit_schema_hash);
        let req_id = self.state.alloc_req_id();
        self.state
            .pending_async
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                req_id,
                PendingAsyncEntry {
                    service_id,
                    schema_hash,
                    on_done,
                },
            );
        let mut dummy_len = 0u32;
        let rc = self.state.backend.host_call(
            service_id,
            schema_hash,
            method_id,
            req,
            &mut [],
            &mut dummy_len,
            req_id,
        );
        if rc == NvModStatus::Ok.as_i32() {
            return Some(req_id);
        }
        let removed = self
            .state
            .pending_async
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&req_id);
        if let Some(entry) = removed {
            (entry.on_done)(Err(status_payload_to_transport_err(rc, &[])));
        }
        None
    }
}

impl Default for WasmHostTransport {
    fn default() -> Self {
        Self::global()
    }
}

impl ByteTransport for WasmHostTransport {
    fn call_sync(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        self.call_sync_inner(service_id, 0, method_id, req, on_reply)
    }

    fn call_sync_with_schema(
        &self,
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req: &[u8],
        on_reply: &mut dyn FnMut(&[u8]),
    ) -> Result<(), TransportError> {
        self.call_sync_inner(service_id, schema_hash, method_id, req, on_reply)
    }

    fn call_async(&self, service_id: u32, method_id: u32, req: &[u8], on_done: TransportDoneFn) {
        let _ = self.call_async_cancellable_inner(service_id, 0, method_id, req, on_done);
    }

    fn call_async_cancellable(
        &self,
        service_id: u32,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) -> Option<u64> {
        self.call_async_cancellable_inner(service_id, 0, method_id, req, on_done)
    }

    fn call_async_cancellable_with_schema(
        &self,
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req: &[u8],
        on_done: TransportDoneFn,
    ) -> Option<u64> {
        self.call_async_cancellable_inner(service_id, schema_hash, method_id, req, on_done)
    }

    fn cancel_async(&self, call_id: u64) {
        if call_id == 0 {
            return;
        }
        let removed = self
            .state
            .pending_async
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&call_id);
        let (service_id, schema_hash) = match removed {
            Some(entry) => (entry.service_id, entry.schema_hash),
            None => (0, 0),
        };
        let mut dummy_len = 0u32;
        let _ = self.state.backend.host_call(
            service_id,
            schema_hash,
            0,
            &[],
            &mut [],
            &mut dummy_len,
            call_id,
        );
    }
}
