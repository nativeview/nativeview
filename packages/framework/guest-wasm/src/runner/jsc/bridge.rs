//! `JavaScriptCore` host-bridge state ([`JscBridgeState`]), zero-copy linear-memory view
//! ([`JscLinearMemView`]), and the 5 non-re-entrant `nv_host` C callbacks.

use core::ptr;

use nativeview_abi::NvModStatus;

use super::super::host_core::{
    handle_nv_host_call, handle_nv_host_clock_ms, handle_nv_host_log, handle_nv_host_take_reply,
    handle_nv_host_wake, GuestHostCore, GuestMemoryAccess,
};
use super::ffi::{
    JSContextRef, JSGlobalContextRef, JSObjectGetArrayBufferByteLength, JSObjectGetPrivate,
    JSObjectGetProperty, JSObjectGetTypedArrayByteLength, JSObjectGetTypedArrayBytesPtr,
    JSObjectMakeTypedArrayWithArrayBuffer, JSObjectRef, JSTypedArrayType, JSValueIsObject,
    JSValueMakeNumber, JSValueMakeUndefined, JSValueProtect, JSValueRef, JSValueToNumber,
    JSValueToObject, JSValueUnprotect, JsString,
};

/// Number of `u64` slots in the shared 64-byte `ArrayBuffer` scratch space.
pub(crate) const U64_SCRATCH_SLOTS: usize = 8;

/// Heap-allocated bridge state attached to `rawHost` via `JSObjectSetPrivate`.
pub(crate) struct JscBridgeState {
    pub(crate) core: GuestHostCore,
    pub(crate) ctx: JSGlobalContextRef,
    pub(crate) memory_obj: JSObjectRef,
    pub(crate) cached_buf: JSObjectRef,
    pub(crate) cached_ptr: *mut u8,
    pub(crate) cached_len: usize,
    pub(crate) u64_scratch_ptr: *mut u64,
    pub(crate) in_host_import: bool,
    buffer_prop: JsString,
}

impl JscBridgeState {
    pub(crate) fn new(core: GuestHostCore, ctx: JSGlobalContextRef) -> Self {
        Self {
            core,
            ctx,
            memory_obj: ptr::null_mut(),
            cached_buf: ptr::null_mut(),
            cached_ptr: ptr::null_mut(),
            cached_len: 0,
            u64_scratch_ptr: ptr::null_mut(),
            in_host_import: false,
            buffer_prop: JsString::from_cstr(c"buffer"),
        }
    }

    /// Refreshes the cached linear-memory pointer/length if `memory.grow` detached the
    /// previous `ArrayBuffer` (or on initial bind).
    pub(crate) fn refresh_memory_cache(&mut self) {
        if self.ctx.is_null() || self.memory_obj.is_null() {
            return;
        }
        if !self.cached_buf.is_null() {
            let mut exc: JSValueRef = ptr::null();
            // SAFETY: `ctx` and `cached_buf` are valid JSC handles; `cached_buf` is protected.
            let len = unsafe {
                JSObjectGetArrayBufferByteLength(self.ctx, self.cached_buf, &raw mut exc)
            };
            if exc.is_null() && len > 0 && len == self.cached_len {
                return;
            }
        }

        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `ctx`, `memory_obj`, and `buffer_prop` are valid JSC handles.
        let buf_val = unsafe {
            JSObjectGetProperty(
                self.ctx,
                self.memory_obj,
                self.buffer_prop.as_raw(),
                &raw mut exc,
            )
        };
        if !exc.is_null() || buf_val.is_null() {
            self.cached_ptr = ptr::null_mut();
            self.cached_len = 0;
            return;
        }
        // SAFETY: `ctx` and `buf_val` are valid JSC handles.
        if !unsafe { JSValueIsObject(self.ctx, buf_val) } {
            self.cached_ptr = ptr::null_mut();
            self.cached_len = 0;
            return;
        }
        // SAFETY: `ctx` and `buf_val` are valid; `buf_val` was verified to be an object.
        let new_buf = unsafe { JSValueToObject(self.ctx, buf_val, &raw mut exc) };
        if !exc.is_null() || new_buf.is_null() {
            self.cached_ptr = ptr::null_mut();
            self.cached_len = 0;
            return;
        }
        if new_buf != self.cached_buf {
            // SAFETY: `ctx` and `new_buf` are valid JSC handles.
            unsafe { JSValueProtect(self.ctx, new_buf) };
            if !self.cached_buf.is_null() {
                // SAFETY: `self.cached_buf` was previously protected in `self.ctx`.
                unsafe { JSValueUnprotect(self.ctx, self.cached_buf) };
            }
            self.cached_buf = new_buf;
        }
        // Note: In Apple's JavaScriptCore, `JSObjectGetArrayBufferBytesPtr` throws on a
        // `WebAssembly.Memory`-backed `ArrayBuffer`, whereas a `Uint8Array` view created via
        // `JSObjectMakeTypedArrayWithArrayBuffer` exposes the backing pointer cleanly via
        // `JSObjectGetTypedArrayBytesPtr` (the backing pointer stays valid as long as `cached_buf`
        // is protected and not detached by `memory.grow`).
        let mut view_exc: JSValueRef = ptr::null();
        // SAFETY: `ctx` and `new_buf` are valid; `new_buf` is a protected `ArrayBuffer`.
        let view = unsafe {
            JSObjectMakeTypedArrayWithArrayBuffer(
                self.ctx,
                JSTypedArrayType::Uint8Array,
                new_buf,
                &raw mut view_exc,
            )
        };
        if !view_exc.is_null() || view.is_null() {
            self.cached_ptr = ptr::null_mut();
            self.cached_len = 0;
            return;
        }
        // SAFETY: `ctx` and `view` are valid; `view` is a `Uint8Array`.
        let new_len = unsafe { JSObjectGetTypedArrayByteLength(self.ctx, view, &raw mut exc) };
        if !exc.is_null() {
            self.cached_ptr = ptr::null_mut();
            self.cached_len = 0;
            return;
        }
        let new_ptr = if new_len > 0 {
            // SAFETY: `ctx` and `view` are valid; `view` is a non-empty `Uint8Array`.
            let raw = unsafe { JSObjectGetTypedArrayBytesPtr(self.ctx, view, &raw mut exc) };
            if !exc.is_null() {
                ptr::null_mut()
            } else {
                raw.cast::<u8>()
            }
        } else {
            ptr::null_mut()
        };
        self.cached_ptr = new_ptr;
        self.cached_len = if new_ptr.is_null() { 0 } else { new_len };
    }

    #[inline]
    pub(crate) fn mem_view(&self) -> JscLinearMemView {
        JscLinearMemView {
            ptr: self.cached_ptr,
            len: self.cached_len,
        }
    }

    #[inline]
    pub(crate) fn read_u64_slot(&self, index: usize) -> u64 {
        if self.u64_scratch_ptr.is_null() || index >= U64_SCRATCH_SLOTS {
            return 0;
        }
        // SAFETY: `u64_scratch_ptr` points into a 64-byte (8 × u64) protected ArrayBuffer.
        unsafe { ptr::read_unaligned(self.u64_scratch_ptr.add(index)) }
    }

    #[inline]
    pub(crate) fn write_u64_slot(&self, index: usize, value: u64) {
        if self.u64_scratch_ptr.is_null() || index >= U64_SCRATCH_SLOTS {
            return;
        }
        // SAFETY: `u64_scratch_ptr` points into a 64-byte (8 × u64) protected ArrayBuffer.
        unsafe { ptr::write_unaligned(self.u64_scratch_ptr.add(index), value) }
    }
}

/// Zero-copy [`GuestMemoryAccess`] view over JSC's `WebAssembly.Memory` backing store.
pub(crate) struct JscLinearMemView {
    ptr: *mut u8,
    len: usize,
}

impl GuestMemoryAccess for JscLinearMemView {
    #[inline]
    fn byte_len(&self) -> usize {
        self.len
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
        if self.ptr.is_null() {
            return Err(NvModStatus::InternalError);
        }
        let start = ptr as usize;
        let end = start
            .checked_add(len as usize)
            .ok_or(NvModStatus::InvalidArg)?;
        if end > self.len {
            return Err(NvModStatus::InvalidArg);
        }
        // SAFETY: `start..end` is bounds-checked within `self.ptr..self.ptr + self.len`.
        Ok(unsafe { core::slice::from_raw_parts(self.ptr.add(start), len as usize) })
    }

    fn write_bytes(&mut self, ptr: u32, bytes: &[u8]) -> Result<(), NvModStatus> {
        if bytes.is_empty() {
            return Ok(());
        }
        if self.ptr.is_null() {
            return Err(NvModStatus::InternalError);
        }
        let start = ptr as usize;
        let end = start
            .checked_add(bytes.len())
            .ok_or(NvModStatus::InvalidArg)?;
        if end > self.len {
            return Err(NvModStatus::InvalidArg);
        }
        // SAFETY: `start..end` is bounds-checked within `self.ptr..self.ptr + self.len` and does
        // not overlap `bytes` (host slice).
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.ptr.add(start), bytes.len()) };
        Ok(())
    }
}

#[inline]
fn js_arg_u32(ctx: JSContextRef, args: *const JSValueRef, count: usize, index: usize) -> u32 {
    if index >= count || args.is_null() {
        return 0;
    }
    let mut exc: JSValueRef = ptr::null();
    // SAFETY: `index < count` and `args` points to `count` valid `JSValueRef`s.
    let val = unsafe { *args.add(index) };
    // SAFETY: `ctx` and `val` are valid JSC handles.
    let num = unsafe { JSValueToNumber(ctx, val, &raw mut exc) };
    if !exc.is_null() || !num.is_finite() {
        return 0;
    }
    (num as i64) as u32
}

pub(crate) unsafe extern "C" fn raw_host_call(
    ctx: JSContextRef,
    _function: JSObjectRef,
    this_object: JSObjectRef,
    argument_count: usize,
    arguments: *const JSValueRef,
    _exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: `this_object` is the `rawHost` JSObject whose private data is `*mut JscBridgeState`.
    let state_ptr = unsafe { JSObjectGetPrivate(this_object) }.cast::<JscBridgeState>();
    if state_ptr.is_null() {
        // SAFETY: `ctx` is a valid JSC context for this callback.
        return unsafe { JSValueMakeNumber(ctx, f64::from(NvModStatus::InternalError.as_i32())) };
    }
    // SAFETY: `JscBackend` holds no `&mut JscBridgeState` across FFI calls into JSC, and
    // `in_host_import` prevents re-entrancy.
    let state = unsafe { &mut *state_ptr };
    if state.in_host_import {
        // SAFETY: `ctx` is valid.
        return unsafe {
            JSValueMakeNumber(ctx, f64::from(NvModStatus::PermissionDenied.as_i32()))
        };
    }
    state.in_host_import = true;
    state.refresh_memory_cache();

    let service_id = js_arg_u32(ctx, arguments, argument_count, 0);
    let method_id = js_arg_u32(ctx, arguments, argument_count, 1);
    let req_ptr = js_arg_u32(ctx, arguments, argument_count, 2);
    let req_len = js_arg_u32(ctx, arguments, argument_count, 3);
    let resp_ptr = js_arg_u32(ctx, arguments, argument_count, 4);
    let resp_cap = js_arg_u32(ctx, arguments, argument_count, 5);
    let resp_len_out = js_arg_u32(ctx, arguments, argument_count, 6);
    let schema_hash = state.read_u64_slot(0);
    let async_req_id = state.read_u64_slot(1);

    let mut mem = state.mem_view();
    let status = handle_nv_host_call(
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
    );
    state.in_host_import = false;
    // SAFETY: `ctx` is valid.
    unsafe { JSValueMakeNumber(ctx, f64::from(status)) }
}

pub(crate) unsafe extern "C" fn raw_host_take_reply(
    ctx: JSContextRef,
    _function: JSObjectRef,
    this_object: JSObjectRef,
    argument_count: usize,
    arguments: *const JSValueRef,
    _exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: `this_object` is `rawHost`.
    let state_ptr = unsafe { JSObjectGetPrivate(this_object) }.cast::<JscBridgeState>();
    if state_ptr.is_null() {
        // SAFETY: `ctx` is valid.
        return unsafe { JSValueMakeNumber(ctx, f64::from(NvModStatus::InternalError.as_i32())) };
    }
    // SAFETY: Exclusive access inside non-re-entrant host callback.
    let state = unsafe { &mut *state_ptr };
    if state.in_host_import {
        // SAFETY: `ctx` is valid.
        return unsafe {
            JSValueMakeNumber(ctx, f64::from(NvModStatus::PermissionDenied.as_i32()))
        };
    }
    state.in_host_import = true;
    state.refresh_memory_cache();

    let resp_ptr = js_arg_u32(ctx, arguments, argument_count, 0);
    let resp_len = js_arg_u32(ctx, arguments, argument_count, 1);
    let mut mem = state.mem_view();
    let status = handle_nv_host_take_reply(&mut state.core, &mut mem, resp_ptr, resp_len);
    state.in_host_import = false;
    // SAFETY: `ctx` is valid.
    unsafe { JSValueMakeNumber(ctx, f64::from(status)) }
}

pub(crate) unsafe extern "C" fn raw_host_wake(
    ctx: JSContextRef,
    _function: JSObjectRef,
    this_object: JSObjectRef,
    _argument_count: usize,
    _arguments: *const JSValueRef,
    _exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: `this_object` is `rawHost`.
    let state_ptr = unsafe { JSObjectGetPrivate(this_object) }.cast::<JscBridgeState>();
    if !state_ptr.is_null() {
        // SAFETY: Exclusive access inside non-re-entrant host callback.
        let state = unsafe { &mut *state_ptr };
        if !state.in_host_import {
            state.in_host_import = true;
            handle_nv_host_wake(&state.core);
            state.in_host_import = false;
        }
    }
    // SAFETY: `ctx` is valid.
    unsafe { JSValueMakeUndefined(ctx) }
}

pub(crate) unsafe extern "C" fn raw_host_clock_ms(
    ctx: JSContextRef,
    _function: JSObjectRef,
    this_object: JSObjectRef,
    argument_count: usize,
    arguments: *const JSValueRef,
    _exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: `this_object` is `rawHost`.
    let state_ptr = unsafe { JSObjectGetPrivate(this_object) }.cast::<JscBridgeState>();
    if !state_ptr.is_null() {
        // SAFETY: Exclusive access inside non-re-entrant host callback.
        let state = unsafe { &mut *state_ptr };
        if state.in_host_import {
            state.write_u64_slot(0, 0);
        } else {
            state.in_host_import = true;
            let kind = js_arg_u32(ctx, arguments, argument_count, 0);
            let ms = handle_nv_host_clock_ms(&state.core, kind);
            state.write_u64_slot(0, ms);
            state.in_host_import = false;
        }
    }
    // SAFETY: `ctx` is valid.
    unsafe { JSValueMakeUndefined(ctx) }
}

pub(crate) unsafe extern "C" fn raw_host_log(
    ctx: JSContextRef,
    _function: JSObjectRef,
    this_object: JSObjectRef,
    argument_count: usize,
    arguments: *const JSValueRef,
    _exception: *mut JSValueRef,
) -> JSValueRef {
    // SAFETY: `this_object` is `rawHost`.
    let state_ptr = unsafe { JSObjectGetPrivate(this_object) }.cast::<JscBridgeState>();
    if !state_ptr.is_null() {
        // SAFETY: Exclusive access inside non-re-entrant host callback.
        let state = unsafe { &mut *state_ptr };
        if !state.in_host_import {
            state.in_host_import = true;
            state.refresh_memory_cache();
            let level = js_arg_u32(ctx, arguments, argument_count, 0);
            let ptr = js_arg_u32(ctx, arguments, argument_count, 1);
            let len = js_arg_u32(ctx, arguments, argument_count, 2);
            let mem = state.mem_view();
            handle_nv_host_log(&state.core, &mem, level, ptr, len);
            state.in_host_import = false;
        }
    }
    // SAFETY: `ctx` is valid.
    unsafe { JSValueMakeUndefined(ctx) }
}
