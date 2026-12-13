//! `wasmi` 2.0.x host state, zero-copy [`GuestMemoryAccess`] adapter, and `nv_host` linker
//! bindings forwarding to [`super::super::host_core`].

use nativeview_abi::NvModStatus;
use wasmi::{Caller, Linker, Memory, StoreLimits};

use crate::error::GuestLoadError;

use super::super::host_core::{
    handle_nv_host_call, handle_nv_host_clock_ms, handle_nv_host_log, handle_nv_host_take_reply,
    handle_nv_host_wake, GuestHostCore, GuestMemoryAccess,
};

/// Mutable host state owned by `wasmi::Store<WasmiHostState>`.
pub(crate) struct WasmiHostState {
    pub(crate) core: GuestHostCore,
    pub(crate) limits: StoreLimits,
    pub(crate) memory: Option<Memory>,
}

/// Zero-copy mutable linear-memory adapter backed by `wasmi::Memory::data_and_store_mut`.
struct WasmiSliceMemory<'a>(Option<&'a mut [u8]>);

impl GuestMemoryAccess for WasmiSliceMemory<'_> {
    #[inline]
    fn byte_len(&self) -> usize {
        self.0.as_deref().map_or(0, <[u8]>::len)
    }

    fn read_bytes(&self, ptr: u32, len: u32) -> Result<Vec<u8>, NvModStatus> {
        if len == 0 {
            return Ok(Vec::new());
        }
        self.read_slice(ptr, len).map(<[u8]>::to_vec)
    }

    fn read_slice(&self, ptr: u32, len: u32) -> Result<&[u8], NvModStatus> {
        if len == 0 {
            return Ok(&[]);
        }
        let data = self.0.as_deref().ok_or(NvModStatus::InternalError)?;
        let start = ptr as usize;
        let end = start
            .checked_add(len as usize)
            .ok_or(NvModStatus::InvalidArg)?;
        data.get(start..end).ok_or(NvModStatus::InvalidArg)
    }

    fn write_bytes(&mut self, ptr: u32, bytes: &[u8]) -> Result<(), NvModStatus> {
        if bytes.is_empty() {
            return Ok(());
        }
        let data = self.0.as_deref_mut().ok_or(NvModStatus::InternalError)?;
        let start = ptr as usize;
        let end = start
            .checked_add(bytes.len())
            .ok_or(NvModStatus::InvalidArg)?;
        let dst = data.get_mut(start..end).ok_or(NvModStatus::InvalidArg)?;
        dst.copy_from_slice(bytes);
        Ok(())
    }
}

/// Zero-copy read-only linear-memory adapter for `nv_host_log`.
struct WasmiReadOnlyMemory<'a>(&'a [u8]);

impl GuestMemoryAccess for WasmiReadOnlyMemory<'_> {
    #[inline]
    fn byte_len(&self) -> usize {
        self.0.len()
    }

    fn read_bytes(&self, ptr: u32, len: u32) -> Result<Vec<u8>, NvModStatus> {
        if len == 0 {
            return Ok(Vec::new());
        }
        self.read_slice(ptr, len).map(<[u8]>::to_vec)
    }

    fn read_slice(&self, ptr: u32, len: u32) -> Result<&[u8], NvModStatus> {
        if len == 0 {
            return Ok(&[]);
        }
        let start = ptr as usize;
        let end = start
            .checked_add(len as usize)
            .ok_or(NvModStatus::InvalidArg)?;
        self.0.get(start..end).ok_or(NvModStatus::InvalidArg)
    }

    fn write_bytes(&mut self, _ptr: u32, _bytes: &[u8]) -> Result<(), NvModStatus> {
        Err(NvModStatus::InternalError)
    }
}

/// Registers all 5 strictly non-re-entrant `nv_host` imports on `linker`.
pub(crate) fn register_nv_host_imports(
    linker: &mut Linker<WasmiHostState>,
) -> Result<(), GuestLoadError> {
    linker
        .func_wrap(
            "nv_host",
            "nv_host_call",
            |mut caller: Caller<'_, WasmiHostState>,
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
                    let mut mem = WasmiSliceMemory(Some(bytes));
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
                    let mut mem = WasmiSliceMemory(None);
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
            |mut caller: Caller<'_, WasmiHostState>, resp_ptr: u32, resp_len: u32| -> i32 {
                if let Some(memory) = caller.data().memory {
                    let (bytes, state) = memory.data_and_store_mut(&mut caller);
                    let mut mem = WasmiSliceMemory(Some(bytes));
                    handle_nv_host_take_reply(&mut state.core, &mut mem, resp_ptr, resp_len)
                } else {
                    let mut mem = WasmiSliceMemory(None);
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
            |caller: Caller<'_, WasmiHostState>| {
                handle_nv_host_wake(&caller.data().core);
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_clock_ms",
            |caller: Caller<'_, WasmiHostState>, kind: u32| -> u64 {
                handle_nv_host_clock_ms(&caller.data().core, kind)
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    linker
        .func_wrap(
            "nv_host",
            "nv_host_log",
            |caller: Caller<'_, WasmiHostState>, level: u32, ptr: u32, len: u32| {
                let Some(memory) = caller.data().memory else {
                    return;
                };
                let mem = WasmiReadOnlyMemory(memory.data(&caller));
                handle_nv_host_log(&caller.data().core, &mem, level, ptr, len);
            },
        )
        .map_err(|e| GuestLoadError::Instantiate(e.to_string()))?;

    Ok(())
}
