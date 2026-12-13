//! Apple `JavaScriptCore.framework` [`GuestBackend`] implementation isolated behind
//! `all(feature = "engine-jsc", target_vendor = "apple", not(target_os = "watchos"))`.

mod bridge;
mod calls;
mod ffi;
mod rewrite;
mod trampoline;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_sandbox;

use core::ffi::{c_void, CStr};
use core::ptr;

use crate::error::GuestLoadError;

use super::host_core::GuestHostCore;
use super::WasmGuestLimits;

use bridge::{
    raw_host_call, raw_host_clock_ms, raw_host_log, raw_host_take_reply, raw_host_wake,
    JscBridgeState, U64_SCRATCH_SLOTS,
};
use ffi::{
    js_value_to_string, kJSClassDefinitionEmpty, JSClassCreate, JSClassRef, JSClassRelease,
    JSContextGroupCreate, JSContextGroupRef, JSContextGroupRelease, JSEvaluateScript,
    JSGlobalContextCreateInGroup, JSGlobalContextRef, JSGlobalContextRelease,
    JSObjectCallAsFunction, JSObjectGetArrayBufferByteLength, JSObjectGetArrayBufferBytesPtr,
    JSObjectGetProperty, JSObjectGetTypedArrayBytesPtr, JSObjectIsFunction, JSObjectMake,
    JSObjectMakeFunctionWithCallback, JSObjectMakeTypedArray, JSObjectRef, JSObjectSetPrivate,
    JSObjectSetProperty, JSTypedArrayType, JSValueIsNull, JSValueIsObject, JSValueIsUndefined,
    JSValueMakeNumber, JSValueProtect, JSValueRef, JSValueToObject, JSValueUnprotect, JsString,
    K_JS_PROPERTY_ATTRIBUTE_NONE,
};
use trampoline::{BOOTSTRAP_JS, COMPILE_ERR_PREFIX};

/// Protected JS function handles for `nv_guest` v1 exports (direct for 32-bit, wrapped for 64-bit).
pub(super) struct JscExports {
    pub(super) abi_info: JSObjectRef,
    pub(super) alloc: JSObjectRef,
    pub(super) free: JSObjectRef,
    pub(super) create: JSObjectRef,
    pub(super) destroy: JSObjectRef,
    pub(super) render: JSObjectRef,
    pub(super) dispatch: JSObjectRef,
    pub(super) drain_captures: JSObjectRef,
    pub(super) tick: JSObjectRef,
    pub(super) collect_overrides: JSObjectRef,
    pub(super) set_props: JSObjectRef,
    pub(super) snapshot: JSObjectRef,
    pub(super) direct_msg: JSObjectRef,
    pub(super) drain_emitted: Option<JSObjectRef>,
    pub(super) set_fuel: Option<JSObjectRef>,
    pub(super) get_fuel: Option<JSObjectRef>,
}

impl JscExports {
    const fn empty() -> Self {
        Self {
            abi_info: ptr::null_mut(),
            alloc: ptr::null_mut(),
            free: ptr::null_mut(),
            create: ptr::null_mut(),
            destroy: ptr::null_mut(),
            render: ptr::null_mut(),
            dispatch: ptr::null_mut(),
            drain_captures: ptr::null_mut(),
            tick: ptr::null_mut(),
            collect_overrides: ptr::null_mut(),
            set_props: ptr::null_mut(),
            snapshot: ptr::null_mut(),
            direct_msg: ptr::null_mut(),
            drain_emitted: None,
            set_fuel: None,
            get_fuel: None,
        }
    }
}

/// Owned `JavaScriptCore.framework` WebAssembly sandbox backend driving one `nv_guest` instance.
pub(crate) struct JscBackend {
    group: JSContextGroupRef,
    pub(super) ctx: JSGlobalContextRef,
    raw_host_class: JSClassRef,
    raw_host: JSObjectRef,
    protected: Vec<JSValueRef>,
    pub(super) exports: JscExports,
    state: *mut JscBridgeState,
    pub(super) fuel_budget: u64,
    pub(super) fuel_instrumented: bool,
    pub(super) max_memory_bytes: usize,
}

// SAFETY: Each `JscBackend` owns a private, isolated `JSContextGroupRef` and `JSGlobalContextRef`
// that never shares JS objects with any other context, and all access is externally synchronized
// by `Mutex<GuestVm>`.
unsafe impl Send for JscBackend {}

impl Drop for JscBackend {
    fn drop(&mut self) {
        if !self.state.is_null() {
            // SAFETY: No JSC call is active during `Drop`; `self.state` is exclusively owned.
            let state = unsafe { &mut *self.state };
            if !state.cached_buf.is_null() && !self.ctx.is_null() {
                // SAFETY: `state.cached_buf` was protected in `self.ctx`.
                unsafe { JSValueUnprotect(self.ctx, state.cached_buf) };
                state.cached_buf = ptr::null_mut();
            }
        }
        if !self.ctx.is_null() {
            for val in self.protected.drain(..) {
                if !val.is_null() {
                    // SAFETY: Every handle in `self.protected` was protected in `self.ctx`.
                    unsafe { JSValueUnprotect(self.ctx, val) };
                }
            }
        }
        if !self.raw_host.is_null() {
            // SAFETY: Detach private pointer before releasing the context so no finalizer can
            // observe a dangling `JscBridgeState`.
            unsafe { JSObjectSetPrivate(self.raw_host, ptr::null_mut()) };
        }
        if !self.ctx.is_null() {
            // SAFETY: `self.ctx` was created by `JSGlobalContextCreateInGroup`.
            unsafe { JSGlobalContextRelease(self.ctx) };
        }
        if !self.group.is_null() {
            // SAFETY: `self.group` was created by `JSContextGroupCreate`.
            unsafe { JSContextGroupRelease(self.group) };
        }
        if !self.raw_host_class.is_null() {
            // SAFETY: `self.raw_host_class` was created by `JSClassCreate`.
            unsafe { JSClassRelease(self.raw_host_class) };
        }
        if !self.state.is_null() {
            // SAFETY: `self.state` was allocated via `Box::into_raw` and is freed once here.
            unsafe { drop(Box::from_raw(self.state)) };
            self.state = ptr::null_mut();
        }
    }
}

impl JscBackend {
    /// Compiles and instantiates `wasm_bytes` inside an isolated `JSContextGroupRef` +
    /// `JSGlobalContextRef`, binds the 5 `nv_host` callbacks, and resolves all `nv_guest` v1 exports.
    pub(crate) fn instantiate(
        wasm_bytes: &[u8],
        limits: WasmGuestLimits,
        host_core: GuestHostCore,
    ) -> Result<Self, GuestLoadError> {
        let prepared = rewrite::prepare_wasm_for_jsc(wasm_bytes, limits)?;

        // SAFETY: `JSContextGroupCreate` takes no arguments and returns a retained group.
        let group = unsafe { JSContextGroupCreate() };
        if group.is_null() {
            return Err(GuestLoadError::Instantiate(
                "JSContextGroupCreate returned null".into(),
            ));
        }
        // SAFETY: `group` is a valid non-null `JSContextGroupRef`.
        let ctx = unsafe { JSGlobalContextCreateInGroup(group, ptr::null_mut()) };
        if ctx.is_null() {
            // SAFETY: `group` was created above.
            unsafe { JSContextGroupRelease(group) };
            return Err(GuestLoadError::Instantiate(
                "JSGlobalContextCreateInGroup returned null".into(),
            ));
        }

        // SAFETY: `kJSClassDefinitionEmpty` is a valid constant exported by JavaScriptCore.
        let mut class_def = unsafe { kJSClassDefinitionEmpty };
        class_def.class_name = c"NvRawHost".as_ptr();
        // SAFETY: `class_def` is a valid `JSClassDefinition`.
        let raw_host_class = unsafe { JSClassCreate(&raw const class_def) };
        if raw_host_class.is_null() {
            // SAFETY: `ctx` and `group` were created above.
            unsafe {
                JSGlobalContextRelease(ctx);
                JSContextGroupRelease(group);
            }
            return Err(GuestLoadError::Instantiate(
                "JSClassCreate returned null".into(),
            ));
        }

        let state = Box::into_raw(Box::new(JscBridgeState::new(host_core, ctx)));
        // SAFETY: `ctx` and `raw_host_class` are valid; `state` is a valid heap pointer.
        let raw_host = unsafe { JSObjectMake(ctx, raw_host_class, state.cast::<c_void>()) };

        let mut backend = Self {
            group,
            ctx,
            raw_host_class,
            raw_host,
            protected: Vec::with_capacity(24),
            exports: JscExports::empty(),
            state,
            fuel_budget: limits.create_fuel,
            fuel_instrumented: prepared.fuel_instrumented,
            max_memory_bytes: limits.max_memory_bytes,
        };
        if backend.raw_host.is_null() {
            return Err(GuestLoadError::Instantiate(
                "JSObjectMake(rawHost) returned null".into(),
            ));
        }
        backend.protect_value(backend.raw_host);

        backend.attach_raw_host_fn(c"call", raw_host_call)?;
        backend.attach_raw_host_fn(c"take_reply", raw_host_take_reply)?;
        backend.attach_raw_host_fn(c"wake", raw_host_wake)?;
        backend.attach_raw_host_fn(c"clock_ms", raw_host_clock_ms)?;
        backend.attach_raw_host_fn(c"log", raw_host_log)?;

        let wasm_array = backend.make_wasm_uint8_array(&prepared.bytes)?;
        let bootstrap_fn = backend.eval_bootstrap()?;

        let args = [wasm_array as JSValueRef, backend.raw_host as JSValueRef];
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `ctx`, `bootstrap_fn`, and `args` are valid JSC handles.
        let result_val = unsafe {
            JSObjectCallAsFunction(
                backend.ctx,
                bootstrap_fn,
                ptr::null_mut(),
                args.len(),
                args.as_ptr(),
                &raw mut exc,
            )
        };
        if !exc.is_null() || result_val.is_null() {
            let msg = js_value_to_string(backend.ctx, exc);
            if let Some(rest) = msg.split_once(COMPILE_ERR_PREFIX).map(|(_, r)| r) {
                return Err(GuestLoadError::Compile(rest.to_owned()));
            }
            return Err(GuestLoadError::Instantiate(msg));
        }

        let result_obj = backend
            .as_object(result_val)
            .ok_or_else(|| GuestLoadError::Instantiate("bootstrap did not return object".into()))?;

        backend.bind_scratch_and_memory(result_obj, limits.max_memory_bytes)?;
        backend.bind_exports(result_obj)?;
        Ok(backend)
    }

    fn bind_scratch_and_memory(
        &mut self,
        result_obj: JSObjectRef,
        max_memory_bytes: usize,
    ) -> Result<(), GuestLoadError> {
        let u64_buf = self
            .get_object_prop(result_obj, c"u64Buf")
            .ok_or_else(|| GuestLoadError::Instantiate("missing bootstrap u64Buf".into()))?;
        self.protect_value(u64_buf);
        let mut buf_exc: JSValueRef = ptr::null();
        // SAFETY: `ctx` and `u64_buf` are valid JSC handles.
        let u64_len =
            unsafe { JSObjectGetArrayBufferByteLength(self.ctx, u64_buf, &raw mut buf_exc) };
        // SAFETY: `ctx` and `u64_buf` are valid JSC handles.
        let u64_ptr =
            unsafe { JSObjectGetArrayBufferBytesPtr(self.ctx, u64_buf, &raw mut buf_exc) };
        if !buf_exc.is_null() || u64_ptr.is_null() || u64_len < U64_SCRATCH_SLOTS * 8 {
            return Err(GuestLoadError::Instantiate(
                "invalid u64Buf scratch ArrayBuffer".into(),
            ));
        }

        let memory_obj = self
            .get_object_prop(result_obj, c"memory")
            .ok_or(GuestLoadError::MissingExport("memory"))?;
        self.protect_value(memory_obj);

        let st = self.state_mut();
        st.u64_scratch_ptr = u64_ptr.cast::<u64>();
        st.memory_obj = memory_obj;
        st.refresh_memory_cache();
        if st.cached_buf.is_null() {
            return Err(GuestLoadError::MissingExport("memory"));
        }
        if st.cached_len > max_memory_bytes {
            return Err(GuestLoadError::Instantiate(format!(
                "initial linear memory ({} bytes) exceeds limit ({} bytes)",
                st.cached_len, max_memory_bytes
            )));
        }
        Ok(())
    }

    fn bind_exports(&mut self, result_obj: JSObjectRef) -> Result<(), GuestLoadError> {
        let exports_obj = self
            .get_object_prop(result_obj, c"exports")
            .ok_or_else(|| GuestLoadError::Instantiate("missing bootstrap exports".into()))?;
        let wrappers_obj = self
            .get_object_prop(result_obj, c"wrappers")
            .ok_or_else(|| GuestLoadError::Instantiate("missing bootstrap wrappers".into()))?;

        // Validate all 13 required WASM exports exist and are functions before binding wrappers.
        let abi_info = self.require_fn(exports_obj, "nv_guest_abi_info")?;
        let alloc = self.require_fn(exports_obj, "nv_hybrid_alloc")?;
        let free = self.require_fn(exports_obj, "nv_hybrid_free")?;
        let create = self.require_fn(exports_obj, "nv_guest_create")?;
        let destroy = self.require_fn(exports_obj, "nv_guest_destroy")?;
        let _ = self.require_fn(exports_obj, "nv_guest_render")?;
        let dispatch = self.require_fn(exports_obj, "nv_guest_dispatch")?;
        let _ = self.require_fn(exports_obj, "nv_guest_drain_captures")?;
        let _ = self.require_fn(exports_obj, "nv_guest_tick")?;
        let _ = self.require_fn(exports_obj, "nv_guest_collect_overrides")?;
        let set_props = self.require_fn(exports_obj, "nv_guest_set_props")?;
        let _ = self.require_fn(exports_obj, "nv_guest_snapshot")?;
        let _ = self.require_fn(exports_obj, "nv_guest_direct_msg")?;

        let render = self.require_wrapper_fn(wrappers_obj, c"render", "nv_guest_render")?;
        let drain_captures = self.require_wrapper_fn(
            wrappers_obj,
            c"drain_captures",
            "nv_guest_drain_captures",
        )?;
        let tick = self.require_wrapper_fn(wrappers_obj, c"tick", "nv_guest_tick")?;
        let collect_overrides = self.require_wrapper_fn(
            wrappers_obj,
            c"collect_overrides",
            "nv_guest_collect_overrides",
        )?;
        let snapshot = self.require_wrapper_fn(wrappers_obj, c"snapshot", "nv_guest_snapshot")?;
        let direct_msg =
            self.require_wrapper_fn(wrappers_obj, c"direct_msg", "nv_guest_direct_msg")?;
        let drain_emitted = self.optional_fn(wrappers_obj, c"drain_emitted");
        let set_fuel = self.optional_fn(wrappers_obj, c"set_fuel");
        let get_fuel = self.optional_fn(wrappers_obj, c"get_fuel");

        self.exports = JscExports {
            abi_info,
            alloc,
            free,
            create,
            destroy,
            render,
            dispatch,
            drain_captures,
            tick,
            collect_overrides,
            set_props,
            snapshot,
            direct_msg,
            drain_emitted,
            set_fuel,
            get_fuel,
        };
        Ok(())
    }

    #[inline]
    pub(super) fn state_ref(&self) -> &JscBridgeState {
        // SAFETY: `self.state` is valid for the lifetime of `self` and no JSC call is active.
        unsafe { &*self.state }
    }

    #[inline]
    pub(super) fn state_mut(&mut self) -> &mut JscBridgeState {
        // SAFETY: `self.state` is valid for the lifetime of `self` and no JSC call is active.
        unsafe { &mut *self.state }
    }

    fn protect_value(&mut self, val: JSValueRef) {
        if !val.is_null() {
            // SAFETY: `self.ctx` and `val` are valid JSC handles.
            unsafe { JSValueProtect(self.ctx, val) };
            self.protected.push(val);
        }
    }

    fn attach_raw_host_fn(
        &self,
        name: &CStr,
        cb: ffi::JSObjectCallAsFunctionCallback,
    ) -> Result<(), GuestLoadError> {
        let key = JsString::from_cstr(name);
        // SAFETY: `self.ctx` and `key` are valid JSC handles.
        let func = unsafe { JSObjectMakeFunctionWithCallback(self.ctx, key.as_raw(), cb) };
        if func.is_null() {
            return Err(GuestLoadError::Instantiate(
                "JSObjectMakeFunctionWithCallback returned null".into(),
            ));
        }
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `self.raw_host`, `key`, and `func` are valid JSC handles.
        unsafe {
            JSObjectSetProperty(
                self.ctx,
                self.raw_host,
                key.as_raw(),
                func,
                K_JS_PROPERTY_ATTRIBUTE_NONE,
                &raw mut exc,
            );
        }
        if !exc.is_null() {
            return Err(GuestLoadError::Instantiate(js_value_to_string(
                self.ctx, exc,
            )));
        }
        Ok(())
    }

    fn make_wasm_uint8_array(&self, wasm_bytes: &[u8]) -> Result<JSObjectRef, GuestLoadError> {
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx` is valid.
        let arr = unsafe {
            JSObjectMakeTypedArray(
                self.ctx,
                JSTypedArrayType::Uint8Array,
                wasm_bytes.len(),
                &raw mut exc,
            )
        };
        if !exc.is_null() || arr.is_null() {
            return Err(GuestLoadError::Instantiate(js_value_to_string(
                self.ctx, exc,
            )));
        }
        if !wasm_bytes.is_empty() {
            // SAFETY: `self.ctx` and `arr` are valid; `arr` has length `wasm_bytes.len()`.
            let dst = unsafe { JSObjectGetTypedArrayBytesPtr(self.ctx, arr, &raw mut exc) };
            if !exc.is_null() || dst.is_null() {
                return Err(GuestLoadError::Instantiate(js_value_to_string(
                    self.ctx, exc,
                )));
            }
            // SAFETY: `dst` is a newly allocated `Uint8Array` of `wasm_bytes.len()` bytes.
            unsafe {
                ptr::copy_nonoverlapping(wasm_bytes.as_ptr(), dst.cast::<u8>(), wasm_bytes.len());
            }
        }
        Ok(arr)
    }

    fn eval_bootstrap(&self) -> Result<JSObjectRef, GuestLoadError> {
        let script = JsString::from_cstr(BOOTSTRAP_JS);
        let source_url = JsString::from_cstr(c"nv_jsc_bootstrap.js");
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `script`, and `source_url` are valid JSC handles.
        let val = unsafe {
            JSEvaluateScript(
                self.ctx,
                script.as_raw(),
                ptr::null_mut(),
                source_url.as_raw(),
                1,
                &raw mut exc,
            )
        };
        if !exc.is_null() || val.is_null() {
            return Err(GuestLoadError::Instantiate(js_value_to_string(
                self.ctx, exc,
            )));
        }
        let Some(obj) = self.as_object(val) else {
            return Err(GuestLoadError::Instantiate(
                "bootstrap script did not evaluate to a function".into(),
            ));
        };
        // SAFETY: `self.ctx` and `obj` are valid JSC handles.
        if !unsafe { JSObjectIsFunction(self.ctx, obj) } {
            return Err(GuestLoadError::Instantiate(
                "bootstrap script result is not callable".into(),
            ));
        }
        Ok(obj)
    }

    fn as_object(&self, val: JSValueRef) -> Option<JSObjectRef> {
        if val.is_null() {
            return None;
        }
        // SAFETY: `self.ctx` and `val` are valid JSC handles.
        if !unsafe { JSValueIsObject(self.ctx, val) } {
            return None;
        }
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx` and `val` are valid JSC handles.
        let obj = unsafe { JSValueToObject(self.ctx, val, &raw mut exc) };
        if !exc.is_null() || obj.is_null() {
            None
        } else {
            Some(obj)
        }
    }

    fn get_object_prop(&self, obj: JSObjectRef, name: &CStr) -> Option<JSObjectRef> {
        let key = JsString::from_cstr(name);
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `obj`, and `key` are valid JSC handles.
        let val = unsafe { JSObjectGetProperty(self.ctx, obj, key.as_raw(), &raw mut exc) };
        if !exc.is_null() || val.is_null() {
            return None;
        }
        self.as_object(val)
    }

    fn require_fn(
        &mut self,
        obj: JSObjectRef,
        export_name: &'static str,
    ) -> Result<JSObjectRef, GuestLoadError> {
        let key = JsString::from_str(export_name);
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `obj`, and `key` are valid JSC handles.
        let val = unsafe { JSObjectGetProperty(self.ctx, obj, key.as_raw(), &raw mut exc) };
        if !exc.is_null() || val.is_null() {
            return Err(GuestLoadError::MissingExport(export_name));
        }
        let Some(func) = self.as_object(val) else {
            return Err(GuestLoadError::MissingExport(export_name));
        };
        // SAFETY: `self.ctx` and `func` are valid JSC handles.
        if !unsafe { JSObjectIsFunction(self.ctx, func) } {
            return Err(GuestLoadError::MissingExport(export_name));
        }
        self.protect_value(func);
        Ok(func)
    }

    fn require_wrapper_fn(
        &mut self,
        wrappers_obj: JSObjectRef,
        prop: &CStr,
        export_name: &'static str,
    ) -> Result<JSObjectRef, GuestLoadError> {
        let Some(func) = self.get_object_prop(wrappers_obj, prop) else {
            return Err(GuestLoadError::MissingExport(export_name));
        };
        // SAFETY: `self.ctx` and `func` are valid JSC handles.
        if !unsafe { JSObjectIsFunction(self.ctx, func) } {
            return Err(GuestLoadError::MissingExport(export_name));
        }
        self.protect_value(func);
        Ok(func)
    }

    fn optional_fn(&mut self, obj: JSObjectRef, prop: &CStr) -> Option<JSObjectRef> {
        let key = JsString::from_cstr(prop);
        let mut exc: JSValueRef = ptr::null();
        // SAFETY: `self.ctx`, `obj`, and `key` are valid JSC handles.
        let val = unsafe { JSObjectGetProperty(self.ctx, obj, key.as_raw(), &raw mut exc) };
        if !exc.is_null() || val.is_null() {
            return None;
        }
        // SAFETY: `self.ctx` and `val` are valid JSC handles.
        if unsafe { JSValueIsNull(self.ctx, val) || JSValueIsUndefined(self.ctx, val) } {
            return None;
        }
        let func = self.as_object(val)?;
        // SAFETY: `self.ctx` and `func` are valid JSC handles.
        if !unsafe { JSObjectIsFunction(self.ctx, func) } {
            return None;
        }
        self.protect_value(func);
        Some(func)
    }

    #[inline]
    pub(super) fn num(&self, v: f64) -> JSValueRef {
        // SAFETY: `self.ctx` is a valid JSC context.
        unsafe { JSValueMakeNumber(self.ctx, v) }
    }
}
