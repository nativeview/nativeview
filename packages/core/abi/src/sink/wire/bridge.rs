//! Zero-module-dep process-wide [`DirectWireBridgeRegistry`] allowing `nativeview-runtime`'s pairing
//! receiver to dispatch inbound wire `CallReq` / `CallCancel` frames to any registered
//! `NvMod<Name>HostOps` table without linking optional module crates.

use core::ffi::c_void;
use core::mem::size_of;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

use nativeview_codec::{ByteReader, CodecError, NvDecode, TransportError};

use super::super::direct::{DirectOpsHeader, NvAsyncBytesDone, NvDirectWireBridgeFn, NvModStatus};
use super::super::direct::client::DirectHostOps;
use super::super::{sink_bytes, SurfaceToken};
use crate::id::InterfaceId;

struct RegisteredWireBridge {
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NvDirectWireBridgeFn,
}

struct PendingOptionAdapter {
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
}

// SAFETY: `on_done` is a static C callback and `done_ctx` is a host-synchronized opaque context
// satisfying the `NvAsyncBytesDone` cross-thread completion contract.
unsafe impl Send for PendingOptionAdapter {}

/// Process-global registry mapping `(InterfaceId, schema_hash)` to generated `wire_to_direct_<snake>`
/// bridge functions plus cancellation-safe option-adaptation slots for async direct ops.
pub struct DirectWireBridgeRegistry {
    entries: RwLock<Vec<RegisteredWireBridge>>,
    option_adapters: Mutex<HashMap<u64, PendingOptionAdapter>>,
}

impl DirectWireBridgeRegistry {
    /// Returns the process-global wire bridge registry.
    #[inline]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DirectWireBridgeRegistry> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    /// Creates an empty isolated wire-to-direct bridge registry.
    #[must_use]
    pub fn new() -> Self {
        let entries = RwLock::new(Vec::new());
        drop(entries.read());
        Self {
            entries,
            option_adapters: Mutex::new(HashMap::new()),
        }
    }

    /// Registers (or replaces) the `wire_to_direct_<snake>` bridge for `(interface_id, schema_hash)`.
    pub fn register_wire_bridge(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
        bridge_fn: NvDirectWireBridgeFn,
    ) -> NvModStatus {
        let mut guard = self.entries.write().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard
            .iter_mut()
            .find(|e| e.interface_id == interface_id && e.schema_hash == schema_hash)
        {
            existing.bridge_fn = bridge_fn;
        } else {
            guard.push(RegisteredWireBridge {
                interface_id,
                schema_hash,
                bridge_fn,
            });
        }
        NvModStatus::Ok
    }

    /// Looks up the registered bridge function for `(interface_id, schema_hash)`.
    #[must_use]
    pub fn get(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
    ) -> Option<NvDirectWireBridgeFn> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|e| e.interface_id == interface_id && e.schema_hash == schema_hash)
            .map(|e| e.bridge_fn)
    }

    /// Returns the `schema_hash` of the first registered wire bridge matching `interface_id`
    /// (diagnostic helper for surfacing schema-hash drift instead of silent `Unsupported`).
    #[must_use]
    pub fn registered_hash_for(&self, interface_id: InterfaceId) -> Option<u64> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|e| e.interface_id == interface_id)
            .map(|e| e.schema_hash)
    }

    /// Invokes a registered bridge function passing `call_id` explicitly across the C ABI.
    ///
    /// # Safety
    /// `ops`, `req`, `on_done`, and `done_ctx` must satisfy the [`NvDirectWireBridgeFn`] contract.
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn invoke_with_call_id(
        &self,
        call_id: u64,
        interface_id: InterfaceId,
        schema_hash: u64,
        ops: *const c_void,
        surface: SurfaceToken,
        method_id: u32,
        req: &[u8],
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        let Some(bridge_fn) = self.get(interface_id, schema_hash) else {
            return NvModStatus::Unsupported.as_i32();
        };
        let req_ptr = crate::slab_ptr(req);
        // SAFETY: Forwarded caller contract; `req_ptr` is NULL when `req.is_empty()`.
        unsafe {
            bridge_fn(
                ops,
                surface,
                call_id,
                method_id,
                req_ptr,
                req.len(),
                on_done,
                done_ctx,
            )
        }
    }

    /// Registers a single-shot `Option<T>` wire adaptation callback for an in-flight async
    /// `wire_to_direct_<snake>` call (`OkNone` -> `[0u8]`, `Ok(bytes)` -> `[1u8, ...bytes]`).
    pub fn register_async_option_adapter(
        &self,
        request_id: u64,
        on_done: NvAsyncBytesDone,
        done_ctx: *mut c_void,
    ) {
        let mut guard = self
            .option_adapters
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        guard.insert(request_id, PendingOptionAdapter { on_done, done_ctx });
    }

    /// Removes and drops an in-flight async option adapter on cancellation or immediate start error
    /// so cancelled operations that never invoke `on_done` leak zero memory.
    pub fn cancel_async_adapter(&self, request_id: u64) -> bool {
        self.option_adapters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request_id)
            .is_some()
    }

    fn take_option_adapter(&self, request_id: u64) -> Option<PendingOptionAdapter> {
        self.option_adapters
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&request_id)
    }
}

impl Default for DirectWireBridgeRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// C-ABI `NvAsyncBytesDone` trampoline adapting direct `Option<T>` async completions
/// (`NvModStatus::OkNone` -> `Ok([0u8])`, `NvModStatus::Ok(bytes)` -> `Ok([1u8, ...bytes])`)
/// into canonical wire framing for [`DirectWireBridgeRegistry`].
///
/// # Safety
/// When `(ptr, len)` is structurally valid, `ptr` must be readable for `len` bytes during this call.
pub unsafe extern "C" fn wire_option_async_done_trampoline(
    _user_ctx: *mut c_void,
    request_id: u64,
    status: i32,
    ptr: *const u8,
    len: usize,
) {
    let Some(adapter) = DirectWireBridgeRegistry::global().take_option_adapter(request_id) else {
        return;
    };
    if status == NvModStatus::OkNone.as_i32() {
        let none_byte = [0u8; 1];
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NvModStatus::Ok.as_i32(),
                none_byte.as_ptr(),
                1,
            );
        }
        return;
    }
    if status < 0 {
        let st = NvModStatus::from_i32(status);
        // SAFETY: Forward error payload (if valid) or empty slice on corrupt pair.
        let bytes = unsafe { sink_bytes(ptr, len) }.unwrap_or(&[]);
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller and `bytes` is live.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                st.as_i32(),
                crate::slab_ptr(bytes),
                bytes.len(),
            );
        }
        return;
    }
    if status != NvModStatus::Ok.as_i32() {
        // Reject any unknown positive status (`> OkNone`) as a protocol/codec violation.
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller; `(NULL, 0)` is empty.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NvModStatus::Codec.as_i32(),
                core::ptr::null(),
                0,
            );
        }
        return;
    }
    // SAFETY: Caller guarantees `(ptr, len)` is readable for this call when valid.
    let Some(payload) = (unsafe { sink_bytes(ptr, len) }) else {
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller; `(NULL, 0)` is empty.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NvModStatus::Codec.as_i32(),
                core::ptr::null(),
                0,
            );
        }
        return;
    };
    const STACK_CAP: usize = 512;
    if payload.len() < STACK_CAP {
        let mut buf = [0u8; STACK_CAP];
        buf[0] = 1;
        buf[1..1 + payload.len()].copy_from_slice(payload);
        // SAFETY: Stack slice is valid for the synchronous `on_done` call.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NvModStatus::Ok.as_i32(),
                buf.as_ptr(),
                1 + payload.len(),
            );
        }
    } else {
        let mut buf = Vec::with_capacity(1 + payload.len());
        buf.push(1);
        buf.extend_from_slice(payload);
        // SAFETY: Heap slice is valid for the synchronous `on_done` call.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NvModStatus::Ok.as_i32(),
                buf.as_ptr(),
                buf.len(),
            );
        }
    }
}

/// Registers a `wire_to_direct_<snake>` bridge function in [`DirectWireBridgeRegistry::global`].
///
/// # Safety
/// `bridge_fn` must be a valid [`NvDirectWireBridgeFn`] remaining valid for the process lifetime.
pub unsafe extern "C" fn register_direct_wire_bridge(
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NvDirectWireBridgeFn,
) -> i32 {
    DirectWireBridgeRegistry::global()
        .register_wire_bridge(interface_id, schema_hash, bridge_fn)
        .as_i32()
}

/// Registers `bridge_fn` for `Ops` in [`DirectWireBridgeRegistry::global`].
#[inline]
pub fn register_wire_bridge_for<Ops: DirectHostOps>(bridge_fn: NvDirectWireBridgeFn) {
    let _ = DirectWireBridgeRegistry::global().register_wire_bridge(
        InterfaceId(Ops::SERVICE_ID.0),
        Ops::SCHEMA_HASH,
        bridge_fn,
    );
}

/// Shared envelope for generated `wire_to_direct_<snake>` functions: null-handle guard,
/// `catch_unwind`, `sink_bytes`, `DirectOpsHeader::validate_prefix`, `surface.canonicalize()`,
/// and `method_id == 0` cancellation handling.
///
/// # Safety
/// `ops`, `req_ptr`, `req_len`, `on_done`, and `done_ctx` must satisfy the [`NvDirectWireBridgeFn`] contract.
#[allow(clippy::too_many_arguments)]
#[inline]
pub unsafe fn run_wire_to_direct<Ops: DirectHostOps>(
    ops: *const c_void,
    surface: SurfaceToken,
    request_id: u64,
    method_id: u32,
    req_ptr: *const u8,
    req_len: usize,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
    dispatch: impl FnOnce(*const Ops, &Ops, SurfaceToken, u64, u32, &[u8], NvAsyncBytesDone, *mut c_void) -> i32,
) -> i32 {
    if ops.is_null() {
        return NvModStatus::NullHandle.as_i32();
    }
    super::super::catch_unwind_with(
        || {
            // SAFETY: Forwarded caller contract for `(req_ptr, req_len)`.
            let Some(req) = (unsafe { sink_bytes(req_ptr, req_len) }) else {
                return NvModStatus::InvalidArg.as_i32();
            };
            let ops_ptr = ops.cast::<Ops>();
            // SAFETY: `ops` is non-null; `validate_prefix` checks alignment and header fields.
            let header_ok = unsafe {
                DirectOpsHeader::validate_prefix(
                    ops,
                    InterfaceId(Ops::SERVICE_ID.0),
                    Ops::SCHEMA_HASH,
                    size_of::<Ops>(),
                ) && (*ops.cast::<DirectOpsHeader>()).reserved == Ops::EXPECTED_RESERVED
            };
            if !ops_ptr.is_aligned() || !header_ok {
                return NvModStatus::SchemaMismatch.as_i32();
            }
            // SAFETY: Header validation confirmed `ops_ptr` is aligned and at least `size_of::<Ops>()`.
            let ops_ref = unsafe { &*ops_ptr };
            let canon_surface = surface.canonicalize();
            if method_id == 0 {
                if req.len() != 8 {
                    return NvModStatus::InvalidArg.as_i32();
                }
                let cancel_id = u64::from_le_bytes([
                    req[0], req[1], req[2], req[3], req[4], req[5], req[6], req[7],
                ]);
                let _ = DirectWireBridgeRegistry::global().cancel_async_adapter(cancel_id);
                if let Some(cancel) = ops_ref.cancel_fn() {
                    // SAFETY: Validated `ops_ref` and canonical `canon_surface`.
                    unsafe { cancel(ops_ref.host_ctx(), canon_surface, cancel_id) };
                }
                return NvModStatus::Ok.as_i32();
            }
            dispatch(
                ops_ptr,
                ops_ref,
                canon_surface,
                request_id,
                method_id,
                req,
                on_done,
                done_ctx,
            )
        },
        |_| (),
    )
    .unwrap_or(NvModStatus::InternalError.as_i32())
}

/// Invokes `on_done` with `Ok` status and `reply` bytes on a synchronous `wire_to_direct` path.
///
/// # Safety
/// `on_done` and `done_ctx` must satisfy the [`NvAsyncBytesDone`] C ABI contract.
#[inline]
pub unsafe fn wire_to_direct_reply_ok(
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
    request_id: u64,
    reply: &[u8],
) {
    // SAFETY: Forwarded caller contract; empty slices normalize to `(NULL, 0)`.
    unsafe {
        on_done(
            done_ctx,
            request_id,
            NvModStatus::Ok.as_i32(),
            crate::slab_ptr(reply),
            reply.len(),
        );
    }
}

/// Converts a synchronous `dispatch_<snake>_wire` result into a C-ABI `NvModStatus` `i32`.
#[inline]
pub fn wire_to_direct_sync_status(res: Result<(), TransportError>) -> i32 {
    match res {
        Ok(()) => NvModStatus::Ok.as_i32(),
        Err(te) => NvModStatus::from(te).as_i32(),
    }
}

/// Starts an asynchronous `wire_to_direct` op, registering and rolling back the `Option<T>`
/// wire-framing adapter automatically when `is_option_ok` is `true`.
#[inline]
pub fn wire_to_direct_call_async(
    request_id: u64,
    is_option_ok: bool,
    on_done: NvAsyncBytesDone,
    done_ctx: *mut c_void,
    start: impl FnOnce(Option<NvAsyncBytesDone>, *mut c_void) -> i32,
) -> i32 {
    if is_option_ok {
        DirectWireBridgeRegistry::global()
            .register_async_option_adapter(request_id, on_done, done_ctx);
        let rc = start(
            Some(wire_option_async_done_trampoline),
            core::ptr::null_mut(),
        );
        if rc != 0 {
            let _ = DirectWireBridgeRegistry::global().cancel_async_adapter(request_id);
            return if rc < 0 {
                rc
            } else {
                NvModStatus::Codec.as_i32()
            };
        }
        NvModStatus::Ok.as_i32()
    } else {
        let rc = start(Some(on_done), done_ctx);
        if rc == 0 {
            NvModStatus::Ok.as_i32()
        } else if rc < 0 {
            rc
        } else {
            NvModStatus::Codec.as_i32()
        }
    }
}

/// Validates one `T: NvDecode` value from `r` and returns its exact borrowed wire slice
/// without re-encoding into a temporary buffer.
#[inline]
pub fn read_validated_wire_slice<'a, T: NvDecode>(
    r: &mut ByteReader<'a>,
) -> Result<&'a [u8], CodecError> {
    let remaining = r.remaining_slice();
    let start = r.pos();
    let _ = T::decode(r)?;
    let consumed = r.pos().checked_sub(start).ok_or(CodecError::BadMagic)?;
    remaining.get(..consumed).ok_or(CodecError::BadMagic)
}

/// Validates an entire wire request slice as `T: NvDecode` (asserting zero trailing bytes) and
/// returns `req` unchanged for zero-reencode forwarding to a direct host op.
#[inline]
pub fn validate_wire_exact<T: NvDecode>(req: &[u8]) -> Result<&[u8], TransportError> {
    let _ = T::decode_exact(req)?;
    Ok(req)
}

/// Zero-copy decoder for NV's `OptRawBytes` wire framing (`[0]` -> `None`, `[1, bytes...]` -> `Some`).
#[inline]
pub fn decode_opt_raw_bytes_ref(bytes: &[u8]) -> Result<Option<&[u8]>, CodecError> {
    match bytes.split_first() {
        None => Err(CodecError::Truncated {
            needed: 1,
            remaining: 0,
        }),
        Some((0, &[])) => Ok(None),
        Some((0, rest)) => Err(CodecError::TrailingBytes(rest.len())),
        Some((1, rest)) => Ok(Some(rest)),
        Some((&b, _)) => Err(CodecError::BadBool(b)),
    }
}

/// Zero-copy decoder for NV's `OptRawStr` wire framing (`[0]` -> `None`, `[1, utf8...]` -> `Some`).
#[inline]
pub fn decode_opt_raw_str_ref(bytes: &[u8]) -> Result<Option<&str>, CodecError> {
    match decode_opt_raw_bytes_ref(bytes)? {
        None => Ok(None),
        Some(rest) => core::str::from_utf8(rest)
            .map(Some)
            .map_err(|_| CodecError::InvalidUtf8),
    }
}
