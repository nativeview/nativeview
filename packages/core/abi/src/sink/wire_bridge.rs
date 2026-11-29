//! Zero-module-dep process-wide [`DirectWireBridgeRegistry`] allowing `nve-runtime`'s pairing
//! receiver to dispatch inbound wire `CallReq` / `CallCancel` frames to any registered
//! `NveMod<Name>HostOps` table without linking optional module crates.

use core::cell::Cell;
use core::ffi::c_void;
use core::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

use super::direct::{NveAsyncBytesDone, NveDirectWireBridgeFn, NveModStatus};
use super::{sink_bytes, SurfaceToken};
use crate::id::InterfaceId;

struct RegisteredWireBridge {
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NveDirectWireBridgeFn,
}

struct PendingOptionAdapter {
    on_done: NveAsyncBytesDone,
    done_ctx: *mut c_void,
}

// SAFETY: `on_done` is a static C callback and `done_ctx` is a host-synchronized opaque context
// satisfying the `NveAsyncBytesDone` cross-thread completion contract.
unsafe impl Send for PendingOptionAdapter {}

thread_local! {
    static CURRENT_WIRE_CALL_ID: Cell<u64> = const { Cell::new(0) };
}

static FALLBACK_WIRE_CALL_ID: AtomicU64 = AtomicU64::new(1);

/// Returns the active request ID scoped by [`DirectWireBridgeRegistry::invoke_with_call_id`],
/// falling back to a monotonic non-zero process ID when a bridge function is invoked directly.
#[must_use]
#[inline]
pub fn current_wire_call_id() -> u64 {
    let scoped = CURRENT_WIRE_CALL_ID.try_with(Cell::get).unwrap_or(0);
    if scoped != 0 {
        return scoped;
    }
    loop {
        let id = FALLBACK_WIRE_CALL_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return id;
        }
    }
}

struct ScopedCallIdGuard {
    prev: u64,
}

impl Drop for ScopedCallIdGuard {
    fn drop(&mut self) {
        let _ = CURRENT_WIRE_CALL_ID.try_with(|c| c.set(self.prev));
    }
}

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
        bridge_fn: NveDirectWireBridgeFn,
    ) -> NveModStatus {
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
        NveModStatus::Ok
    }

    /// Looks up the registered bridge function for `(interface_id, schema_hash)`.
    #[must_use]
    pub fn get(
        &self,
        interface_id: InterfaceId,
        schema_hash: u64,
    ) -> Option<NveDirectWireBridgeFn> {
        let guard = self.entries.read().unwrap_or_else(|e| e.into_inner());
        guard
            .iter()
            .find(|e| e.interface_id == interface_id && e.schema_hash == schema_hash)
            .map(|e| e.bridge_fn)
    }

    /// Invokes a registered bridge function with `call_id` bound into [`current_wire_call_id`].
    ///
    /// # Safety
    /// `ops`, `req`, `on_done`, and `done_ctx` must satisfy the [`NveDirectWireBridgeFn`] contract.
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
        on_done: NveAsyncBytesDone,
        done_ctx: *mut c_void,
    ) -> i32 {
        let Some(bridge_fn) = self.get(interface_id, schema_hash) else {
            return NveModStatus::Unsupported.as_i32();
        };
        let prev = CURRENT_WIRE_CALL_ID
            .try_with(|c| {
                let old = c.get();
                c.set(call_id);
                old
            })
            .unwrap_or(0);
        let _guard = ScopedCallIdGuard { prev };
        let req_ptr = crate::slab_ptr(req);
        // SAFETY: Forwarded caller contract; `req_ptr` is NULL when `req.is_empty()`.
        unsafe { bridge_fn(ops, surface, method_id, req_ptr, req.len(), on_done, done_ctx) }
    }

    /// Registers a single-shot `Option<T>` wire adaptation callback for an in-flight async
    /// `wire_to_direct_<snake>` call (`OkNone` -> `[0u8]`, `Ok(bytes)` -> `[1u8, ...bytes]`).
    pub fn register_async_option_adapter(
        &self,
        request_id: u64,
        on_done: NveAsyncBytesDone,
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

/// C-ABI `NveAsyncBytesDone` trampoline adapting direct `Option<T>` async completions
/// (`NveModStatus::OkNone` -> `Ok([0u8])`, `NveModStatus::Ok(bytes)` -> `Ok([1u8, ...bytes])`)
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
    let st = NveModStatus::from_i32(status);
    if st.is_ok_none() {
        let none_byte = [0u8; 1];
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NveModStatus::Ok.as_i32(),
                none_byte.as_ptr(),
                1,
            );
        }
        return;
    }
    if st.is_err() {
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
    // SAFETY: Caller guarantees `(ptr, len)` is readable for this call when valid.
    let Some(payload) = (unsafe { sink_bytes(ptr, len) }) else {
        // SAFETY: `adapter.on_done` / `adapter.done_ctx` were registered by the caller; `(NULL, 0)` is empty.
        unsafe {
            (adapter.on_done)(
                adapter.done_ctx,
                request_id,
                NveModStatus::Codec.as_i32(),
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
                NveModStatus::Ok.as_i32(),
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
                NveModStatus::Ok.as_i32(),
                buf.as_ptr(),
                buf.len(),
            );
        }
    }
}

/// Registers a `wire_to_direct_<snake>` bridge function in [`DirectWireBridgeRegistry::global`].
///
/// # Safety
/// `bridge_fn` must be a valid [`NveDirectWireBridgeFn`] remaining valid for the process lifetime.
pub unsafe extern "C" fn register_direct_wire_bridge(
    interface_id: InterfaceId,
    schema_hash: u64,
    bridge_fn: NveDirectWireBridgeFn,
) -> i32 {
    DirectWireBridgeRegistry::global()
        .register_wire_bridge(interface_id, schema_hash, bridge_fn)
        .as_i32()
}
