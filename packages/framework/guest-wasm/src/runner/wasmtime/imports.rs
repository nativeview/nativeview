//! Wasmtime host state, zero-copy [`GuestMemoryAccess`] adapters, and `nv_host` linker
//! bindings forwarding to [`super::super::host_core`].

use wasmtime::{Caller, Linker, Memory, StoreLimits};

use crate::error::GuestLoadError;

use super::super::host_core::{
    handle_nv_host_call, handle_nv_host_clock_ms, handle_nv_host_log, handle_nv_host_take_reply,
    handle_nv_host_wake, GuestHostCore, ReadOnlyMemory, SliceMemory,
};

/// Mutable host state owned by `wasmtime::Store<WasmtimeHostState>`.
pub(crate) struct WasmtimeHostState {
    pub(crate) core: GuestHostCore,
    pub(crate) limits: StoreLimits,
    pub(crate) memory: Option<Memory>,
}

/// Registers all 5 strictly non-re-entrant `nv_host` imports on `linker`. Zero WASI imports are
/// registered; any non-`nv_host` import is rejected by both static validation and the linker.
pub(crate) fn register_nv_host_imports(
    linker: &mut Linker<WasmtimeHostState>,
) -> Result<(), GuestLoadError> {
    linker
        .func_wrap(
            "nv_host",
            "nv_host_call",
            |mut caller: Caller<'_, WasmtimeHostState>,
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
                if let Some(memory) = caller.data().memory {
                    let (bytes, state) = memory.data_and_store_mut(&mut caller);
                    let mut mem = SliceMemory(Some(bytes));
                    handle_nv_host_call(
                        &mut state.core,
                        &mut mem,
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
                } else {
                    let mut mem = SliceMemory(None);
                    handle_nv_host_call(
                        &mut caller.data_mut().core,
                        &mut mem,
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
                }
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_take_reply",
            |mut caller: Caller<'_, WasmtimeHostState>, resp_ptr: u32, resp_len: u32| -> i32 {
                if let Some(memory) = caller.data().memory {
                    let (bytes, state) = memory.data_and_store_mut(&mut caller);
                    let mut mem = SliceMemory(Some(bytes));
                    handle_nv_host_take_reply(&mut state.core, &mut mem, resp_ptr, resp_len)
                } else {
                    let mut mem = SliceMemory(None);
                    handle_nv_host_take_reply(
                        &mut caller.data_mut().core,
                        &mut mem,
                        resp_ptr,
                        resp_len,
                    )
                }
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_wake",
            |caller: Caller<'_, WasmtimeHostState>| {
                handle_nv_host_wake(&caller.data().core);
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_clock_ms",
            |caller: Caller<'_, WasmtimeHostState>, kind: u32| -> u64 {
                handle_nv_host_clock_ms(&caller.data().core, kind)
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_log",
            |caller: Caller<'_, WasmtimeHostState>, level: u32, ptr: u32, len: u32| {
                let Some(memory) = caller.data().memory else {
                    return;
                };
                let mem = ReadOnlyMemory(memory.data(&caller));
                handle_nv_host_log(&caller.data().core, &mem, level, ptr, len);
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    Ok(())
}
