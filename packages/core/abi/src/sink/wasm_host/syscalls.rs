//! Raw `#[link(wasm_import_module = "nv_host")]` imports, safe guest helpers (`wasm_host_wake`,
//! `wasm_host_clock_ms`, `wasm_host_log`), and the host-testable [`WasmHostSyscalls`] trait.

use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use super::super::direct::NvModStatus;

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "nv_host")]
unsafe extern "C" {
    fn nv_host_call(
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req_ptr: u32,
        req_len: u32,
        resp_ptr: u32,
        resp_cap: u32,
        resp_len_out: u32,
        async_req_id: u64,
    ) -> i32;
    fn nv_host_take_reply(resp_ptr: u32, resp_len: u32) -> i32;
    fn nv_host_wake();
    fn nv_host_clock_ms(kind: u32) -> u64;
    fn nv_host_log(level: u32, ptr: u32, len: u32);
}

/// Triggers the host surface's `WakeBridge` when guest async work or timers become ready.
#[inline]
pub fn wasm_host_wake() {
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: `nv_host::nv_host_wake` is a strictly non-re-entrant host import.
        unsafe { nv_host_wake() };
    }
}

/// Reads the host's integer millisecond clock (`kind = 0`: monotonic ms since surface start,
/// `kind = 1`: UTC wall clock ms since Unix epoch).
#[must_use]
#[inline]
pub fn wasm_host_clock_ms(kind: u32) -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        // SAFETY: `nv_host::nv_host_clock_ms` is a strictly non-re-entrant host import.
        unsafe { nv_host_clock_ms(kind) }
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = kind;
        0
    }
}

/// Appends a bounded UTF-8 log record (`NV_HOST_LOG_{ERROR,WARN,INFO,DEBUG}`) to the host Dev
/// Sheet ring buffer.
#[inline]
pub fn wasm_host_log(level: u32, msg: &str) {
    #[cfg(target_arch = "wasm32")]
    {
        let bytes = msg.as_bytes();
        let ptr = if bytes.is_empty() {
            0u32
        } else {
            bytes.as_ptr() as usize as u32
        };
        let len = bytes.len().min(u32::MAX as usize) as u32;
        // SAFETY: `bytes` is live for this strictly non-re-entrant synchronous import call.
        unsafe { nv_host_log(level, ptr, len) };
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = (level, msg);
    }
}

/// Low-level non-re-entrant host syscall interface mirroring `#[link(wasm_import_module = "nv_host")]`.
///
/// Bound automatically to the real WASM host imports on `wasm32` and injectable via
/// [`super::WasmHostTransport::with_syscalls`] for deterministic host-side unit testing.
pub trait WasmHostSyscalls: Send + Sync {
    /// Unified sync/async/cancel Direct-FFI / `NV_IFACE_HOST` call.
    #[allow(clippy::too_many_arguments)]
    fn host_call(
        &self,
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req: &[u8],
        resp: &mut [u8],
        resp_len_out: &mut u32,
        async_req_id: u64,
    ) -> i32;

    /// Non-re-entrant drain of the single stashed sync reply after `NV_GUEST_STATUS_BUFFER_TOO_SMALL`.
    fn take_reply(&self, resp: &mut [u8]) -> i32;

    /// Triggers the host wake bridge.
    fn wake(&self);

    /// Reads monotonic (`0`) or UTC wall (`1`) millisecond clock.
    fn clock_ms(&self, kind: u32) -> u64;

    /// Emits a bounded UTF-8 log record.
    fn log(&self, level: u32, msg: &str);
}

pub(super) enum SyscallBackend {
    #[cfg(target_arch = "wasm32")]
    WasmImport,
    #[cfg(not(target_arch = "wasm32"))]
    Unsupported,
    Custom(Arc<dyn WasmHostSyscalls>),
}

impl SyscallBackend {
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub(super) fn host_call(
        &self,
        service_id: u32,
        schema_hash: u64,
        method_id: u32,
        req: &[u8],
        resp: &mut [u8],
        resp_len_out: &mut u32,
        async_req_id: u64,
    ) -> i32 {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::WasmImport => {
                let req_ptr = if req.is_empty() {
                    0u32
                } else {
                    req.as_ptr() as usize as u32
                };
                let resp_ptr = if resp.is_empty() {
                    0u32
                } else {
                    resp.as_mut_ptr() as usize as u32
                };
                let len_out_ptr = (resp_len_out as *mut u32) as usize as u32;
                // SAFETY: `req`, `resp`, and `resp_len_out` stay live and exclusively valid for
                // this strictly non-re-entrant synchronous host import call.
                unsafe {
                    nv_host_call(
                        service_id,
                        schema_hash,
                        method_id,
                        req_ptr,
                        req.len() as u32,
                        resp_ptr,
                        resp.len() as u32,
                        len_out_ptr,
                        async_req_id,
                    )
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Unsupported => {
                let _ = (service_id, schema_hash, method_id, req, resp, async_req_id);
                *resp_len_out = 0;
                NvModStatus::Unsupported.as_i32()
            }
            Self::Custom(ops) => ops.host_call(
                service_id,
                schema_hash,
                method_id,
                req,
                resp,
                resp_len_out,
                async_req_id,
            ),
        }
    }

    #[inline]
    pub(super) fn take_reply(&self, resp: &mut [u8]) -> i32 {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::WasmImport => {
                let resp_ptr = if resp.is_empty() {
                    0u32
                } else {
                    resp.as_mut_ptr() as usize as u32
                };
                // SAFETY: `resp` is exclusively writable for `resp.len()` bytes during this call.
                unsafe { nv_host_take_reply(resp_ptr, resp.len() as u32) }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Unsupported => {
                let _ = resp;
                NvModStatus::Unsupported.as_i32()
            }
            Self::Custom(ops) => ops.take_reply(resp),
        }
    }

    #[inline]
    pub(super) fn wake(&self) {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::WasmImport => wasm_host_wake(),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Unsupported => {}
            Self::Custom(ops) => ops.wake(),
        }
    }

    #[inline]
    pub(super) fn clock_ms(&self, kind: u32) -> u64 {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::WasmImport => wasm_host_clock_ms(kind),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Unsupported => {
                let _ = kind;
                0
            }
            Self::Custom(ops) => ops.clock_ms(kind),
        }
    }

    #[inline]
    pub(super) fn log(&self, level: u32, msg: &str) {
        match self {
            #[cfg(target_arch = "wasm32")]
            Self::WasmImport => wasm_host_log(level, msg),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Unsupported => {
                let _ = (level, msg);
            }
            Self::Custom(ops) => ops.log(level, msg),
        }
    }
}
