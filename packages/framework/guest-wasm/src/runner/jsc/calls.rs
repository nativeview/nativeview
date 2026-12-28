//! [`GuestBackend`] implementation and JS exception classification for [`JscBackend`].

use core::ptr;

use nativeview_abi::MAX_HOST_RPC_PAYLOAD_BYTES;

use crate::error::GuestTrapKind;

use super::super::backend::{BackendTrap, GuestBackend};
use super::super::host_core::GuestHostCore;
use super::ffi::{
    js_value_to_string, JSContextRef, JSObjectCallAsFunction, JSObjectRef, JSValueRef,
    JSValueToNumber,
};
use super::JscBackend;

pub(super) fn classify_jsc_exception(ctx: JSContextRef, exc: JSValueRef) -> BackendTrap {
    let message = js_value_to_string(ctx, exc);
    let kind = if nativeview_abi::contains_ignore_ascii_case(&message, "fuel") {
        GuestTrapKind::FuelExhausted
    } else if nativeview_abi::contains_ignore_ascii_case(&message, "out of memory")
        || nativeview_abi::contains_ignore_ascii_case(&message, "memory")
        || nativeview_abi::contains_ignore_ascii_case(&message, "grow")
    {
        GuestTrapKind::MemoryLimit
    } else {
        GuestTrapKind::WasmTrap
    };
    BackendTrap { kind, message }
}

impl JscBackend {
    pub(super) fn call_js(
        &mut self,
        func: JSObjectRef,
        args: &[JSValueRef],
    ) -> Result<JSValueRef, BackendTrap> {
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `func`, and `args` are valid JSC handles. No `&mut JscBridgeState`
        // reference is live during this FFI call.
        let ret = unsafe {
            JSObjectCallAsFunction(
                self.ctx,
                func,
                ptr::null_mut(),
                args.len(),
                args.as_ptr(),
                &raw mut exc,
            )
        };
        self.state_mut().refresh_memory_cache();
        if !exc.is_null() {
            if self.fuel_instrumented && self.fuel_remaining() == 0 {
                return Err(BackendTrap {
                    kind: GuestTrapKind::FuelExhausted,
                    message: format!(
                        "guest exhausted fuel budget ({})",
                        js_value_to_string(self.ctx, exc)
                    ),
                });
            }
            return Err(classify_jsc_exception(self.ctx, exc));
        }
        if self.state_ref().cached_len > self.max_memory_bytes {
            return Err(BackendTrap {
                kind: GuestTrapKind::MemoryLimit,
                message: format!(
                    "guest linear memory ({} bytes) exceeded limit ({} bytes)",
                    self.state_ref().cached_len,
                    self.max_memory_bytes
                ),
            });
        }
        Ok(ret)
    }

    pub(super) fn call_js_u32(
        &mut self,
        func: JSObjectRef,
        args: &[JSValueRef],
    ) -> Result<u32, BackendTrap> {
        let ret = self.call_js(func, args)?;
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx` and `ret` are valid JSC handles.
        let num = unsafe { JSValueToNumber(self.ctx, ret, &raw mut exc) };
        if !exc.is_null() {
            return Err(classify_jsc_exception(self.ctx, exc));
        }
        Ok((num as i64) as u32)
    }
}

impl GuestBackend for JscBackend {
    #[inline]
    fn set_fuel(&mut self, fuel: u64) {
        self.fuel_budget = fuel;
        if let Some(func) = self.exports.set_fuel {
            self.state_ref().write_u64_slot(0, fuel);
            let mut exc: JSValueRef = ptr::null();
            // SAFETY: `self.ctx` and `func` are valid protected JSC handles.
            let _ = unsafe {
                JSObjectCallAsFunction(
                    self.ctx,
                    func,
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                    &raw mut exc,
                )
            };
        }
    }

    #[inline]
    fn fuel_remaining(&self) -> u64 {
        if let Some(func) = self.exports.get_fuel {
            let mut exc: JSValueRef = ptr::null();
            // SAFETY: `self.ctx` and `func` are valid protected JSC handles; `get_fuel` only
            // reads `$__nv_fuel` and writes `u64[0]`.
            let _ = unsafe {
                JSObjectCallAsFunction(
                    self.ctx,
                    func,
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                    &raw mut exc,
                )
            };
            if exc.is_null() {
                return self.state_ref().read_u64_slot(0);
            }
        }
        self.fuel_budget
    }

    #[inline]
    fn memory_bytes(&self) -> usize {
        self.state_ref().cached_len
    }

    #[inline]
    fn host_core(&self) -> &GuestHostCore {
        &self.state_ref().core
    }

    #[inline]
    fn host_core_mut(&mut self) -> &mut GuestHostCore {
        &mut self.state_mut().core
    }

    #[inline]
    fn read_linear_mem(&self, ptr: u32, len: u32) -> Option<&[u8]> {
        if len == 0 {
            return Some(&[]);
        }
        if ptr == 0 || (len as usize) > MAX_HOST_RPC_PAYLOAD_BYTES {
            return None;
        }
        let st = self.state_ref();
        if st.cached_ptr.is_null() {
            return None;
        }
        let start = ptr as usize;
        let end = start.checked_add(len as usize)?;
        if end > st.cached_len {
            return None;
        }
        // SAFETY: `start..end` is bounds-checked within `st.cached_ptr..st.cached_ptr + st.cached_len`,
        // and the backing `ArrayBuffer` is GC-protected and immutable while `&self` is borrowed.
        Some(unsafe { core::slice::from_raw_parts(st.cached_ptr.add(start), len as usize) })
    }

    #[inline]
    fn write_linear_mem(&mut self, ptr: u32, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let st = self.state_mut();
        st.refresh_memory_cache();
        if st.cached_ptr.is_null() {
            return false;
        }
        let start = ptr as usize;
        let Some(end) = start.checked_add(bytes.len()) else {
            return false;
        };
        if end > st.cached_len {
            return false;
        }
        // SAFETY: `start..end` is bounds-checked within `st.cached_ptr..st.cached_ptr + st.cached_len`
        // and does not overlap `bytes`.
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), st.cached_ptr.add(start), bytes.len()) };
        true
    }

    fn call_abi_info(&mut self, out_ptr: u32) -> Result<u32, BackendTrap> {
        let args = [self.num(f64::from(out_ptr))];
        self.call_js_u32(self.exports.abi_info, &args)
    }

    fn call_alloc(&mut self, len: u32) -> Result<u32, BackendTrap> {
        let args = [self.num(f64::from(len))];
        self.call_js_u32(self.exports.alloc, &args)
    }

    fn call_free(&mut self, ptr: u32, len: u32) -> Result<(), BackendTrap> {
        let args = [self.num(f64::from(ptr)), self.num(f64::from(len))];
        let _ = self.call_js(self.exports.free, &args)?;
        Ok(())
    }

    fn call_create(
        &mut self,
        surface_id: u32,
        platform_os: u32,
        platform_kind: u32,
        color_scheme: u32,
        dpr_bits: u32,
    ) -> Result<u32, BackendTrap> {
        let args = [
            self.num(f64::from(surface_id)),
            self.num(f64::from(platform_os)),
            self.num(f64::from(platform_kind)),
            self.num(f64::from(color_scheme)),
            self.num(f64::from(dpr_bits)),
        ];
        self.call_js_u32(self.exports.create, &args)
    }

    fn call_destroy(&mut self, handle: u32) -> Result<(), BackendTrap> {
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(self.exports.destroy, &args)?;
        Ok(())
    }

    fn call_render(&mut self, handle: u32, frame_id: u64) -> Result<u64, BackendTrap> {
        self.state_ref().write_u64_slot(0, frame_id);
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(self.exports.render, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }

    fn call_dispatch(&mut self, handle: u32, ptr: u32, len: u32) -> Result<u32, BackendTrap> {
        let args = [
            self.num(f64::from(handle)),
            self.num(f64::from(ptr)),
            self.num(f64::from(len)),
        ];
        self.call_js_u32(self.exports.dispatch, &args)
    }

    fn call_drain_captures(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(self.exports.drain_captures, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }

    fn call_tick(
        &mut self,
        handle: u32,
        now_ms: u64,
        phase_flags: u32,
    ) -> Result<u64, BackendTrap> {
        self.state_ref().write_u64_slot(0, now_ms);
        let args = [self.num(f64::from(handle)), self.num(f64::from(phase_flags))];
        let _ = self.call_js(self.exports.tick, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }

    fn call_collect_overrides(&mut self, handle: u32, now_ms: u64) -> Result<u64, BackendTrap> {
        self.state_ref().write_u64_slot(0, now_ms);
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(self.exports.collect_overrides, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }

    fn call_set_props(
        &mut self,
        handle: u32,
        kind: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        let args = [
            self.num(f64::from(handle)),
            self.num(f64::from(kind)),
            self.num(f64::from(ptr)),
            self.num(f64::from(len)),
        ];
        self.call_js_u32(self.exports.set_props, &args)
    }

    fn call_snapshot(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(self.exports.snapshot, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }

    fn call_direct_msg(
        &mut self,
        handle: u32,
        msg_kind: u32,
        id_or_service: u64,
        status_or_event: i32,
        flags: u32,
        ptr: u32,
        len: u32,
    ) -> Result<u32, BackendTrap> {
        self.state_ref().write_u64_slot(0, id_or_service);
        let args = [
            self.num(f64::from(handle)),
            self.num(f64::from(msg_kind)),
            self.num(f64::from(status_or_event)),
            self.num(f64::from(flags)),
            self.num(f64::from(ptr)),
            self.num(f64::from(len)),
        ];
        self.call_js_u32(self.exports.direct_msg, &args)
    }

    #[inline]
    fn has_drain_emitted(&self) -> bool {
        self.exports.drain_emitted.is_some()
    }

    fn call_drain_emitted(&mut self, handle: u32) -> Result<u64, BackendTrap> {
        let Some(func) = self.exports.drain_emitted else {
            return Err(BackendTrap {
                kind: GuestTrapKind::WasmTrap,
                message: "nv_guest_drain_emitted export not present".into(),
            });
        };
        let args = [self.num(f64::from(handle))];
        let _ = self.call_js(func, &args)?;
        Ok(self.state_ref().read_u64_slot(0))
    }
}
