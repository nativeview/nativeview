//! Bounded SHA-256 LRU cache of compiled `WebAssembly.Module` objects for Apple JavaScriptCore.
//!
//! Each distinct `(sha256, limits)` entry owns its own private `JSContextGroupRef` + holder
//! `JSGlobalContextRef` + GC-protected immutable `WebAssembly.Module` (`module_obj`). Distinct
//! WASM binaries never share a `JSContextGroupRef` (preserving per-origin VM/GC isolation), while
//! repeated opens/reloads of the same binary reuse the compiled `WebAssembly.Module` inside a
//! brand-new `JSGlobalContextRef` in that group (fresh `WebAssembly.Instance`, linear memory,
//! tables, and globals).

use core::ptr;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

use sha2::{Digest, Sha256};

use crate::error::GuestLoadError;

use super::super::sandbox::max_memory_pages;
use super::super::WasmGuestLimits;
use super::ffi::{
    js_value_to_string, JSContextGroupCreate, JSContextGroupRef, JSContextGroupRelease,
    JSEvaluateScript, JSGlobalContextCreateInGroup, JSGlobalContextRef, JSGlobalContextRelease,
    JSObjectCallAsFunction, JSObjectGetTypedArrayBytesPtr, JSObjectIsFunction,
    JSObjectMakeTypedArray, JSObjectRef, JSTypedArrayType, JSValueIsObject, JSValueProtect,
    JSValueRef, JSValueToObject, JSValueUnprotect, JsString,
};
use super::rewrite;
use super::trampoline::{COMPILE_ERR_PREFIX, COMPILE_MODULE_JS};

const MAX_CACHED_JSC_MODULES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JscModuleCacheKey {
    sha256: [u8; 32],
    max_memory_pages: u64,
    max_table_elements: u64,
    fuel_instrumented: bool,
    initial_fuel: u64,
}

/// Owned immutable compiled `WebAssembly.Module` in its own private `JSContextGroupRef`.
pub(super) struct CachedJscModule {
    pub(super) group: JSContextGroupRef,
    cache_ctx: JSGlobalContextRef,
    pub(super) module_obj: JSObjectRef,
    pub(super) fuel_instrumented: bool,
}

// SAFETY: `CachedJscModule` owns an immutable `WebAssembly.Module` (`module_obj`) protected in
// `cache_ctx` within a private `JSContextGroupRef` (`group`). JavaScriptCore synchronizes all C
// API access to contexts in a group via the group's internal `JSLock`. Every `JscBackend` holds an
// `Arc<CachedJscModule>` and releases its own `JSGlobalContextRef` before dropping the `Arc`,
// guaranteeing `group` outlives every context created in it.
unsafe impl Send for CachedJscModule {}
unsafe impl Sync for CachedJscModule {}

impl Drop for CachedJscModule {
    fn drop(&mut self) {
        if !self.cache_ctx.is_null() {
            if !self.module_obj.is_null() {
                // SAFETY: `self.module_obj` was protected in `self.cache_ctx`.
                unsafe { JSValueUnprotect(self.cache_ctx, self.module_obj) };
                self.module_obj = ptr::null_mut();
            }
            // SAFETY: `self.cache_ctx` was created by `JSGlobalContextCreateInGroup`.
            unsafe { JSGlobalContextRelease(self.cache_ctx) };
            self.cache_ctx = ptr::null_mut();
        }
        if !self.group.is_null() {
            // SAFETY: `self.group` was created by `JSContextGroupCreate`.
            unsafe { JSContextGroupRelease(self.group) };
            self.group = ptr::null();
        }
    }
}

/// Returns a cached compiled `WebAssembly.Module` for `(wasm_bytes, limits)` or prepares +
/// compiles it once and inserts it into the bounded LRU cache.
pub(super) fn compile_or_cached_module(
    wasm_bytes: &[u8],
    limits: WasmGuestLimits,
) -> Result<Arc<CachedJscModule>, GuestLoadError> {
    static CACHE: OnceLock<Mutex<VecDeque<(JscModuleCacheKey, Arc<CachedJscModule>)>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(VecDeque::with_capacity(MAX_CACHED_JSC_MODULES)));

    let key = JscModuleCacheKey {
        sha256: Sha256::digest(wasm_bytes).into(),
        max_memory_pages: max_memory_pages(limits),
        max_table_elements: limits.max_table_elements as u64,
        fuel_instrumented: limits.jsc_fuel_instrumentation,
        initial_fuel: if limits.jsc_fuel_instrumentation {
            limits.create_fuel
        } else {
            0
        },
    };

    {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, entry) = guard.remove(pos).expect("valid index");
            let cloned = Arc::clone(&entry);
            guard.push_front((k, entry));
            return Ok(cloned);
        }
    }

    let prepared = rewrite::prepare_wasm_for_jsc(wasm_bytes, limits)?;
    let compiled = Arc::new(compile_module_in_private_group(
        &prepared.bytes,
        prepared.fuel_instrumented,
    )?);

    let evicted = {
        let mut guard = cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = guard.iter().position(|(k, _)| *k == key) {
            let (k, existing) = guard.remove(pos).expect("valid index");
            let cloned = Arc::clone(&existing);
            guard.push_front((k, existing));
            return Ok(cloned);
        }
        let evicted = if guard.len() >= MAX_CACHED_JSC_MODULES {
            guard.pop_back()
        } else {
            None
        };
        guard.push_front((key, Arc::clone(&compiled)));
        evicted
    };
    drop(evicted);

    Ok(compiled)
}

fn compile_module_in_private_group(
    wasm_bytes: &[u8],
    fuel_instrumented: bool,
) -> Result<CachedJscModule, GuestLoadError> {
    // SAFETY: `JSContextGroupCreate` returns a retained private group.
    let group = unsafe { JSContextGroupCreate() };
    if group.is_null() {
        return Err(GuestLoadError::Instantiate(
            "JSContextGroupCreate returned null".into(),
        ));
    }
    // SAFETY: `group` is non-null.
    let cache_ctx = unsafe { JSGlobalContextCreateInGroup(group, ptr::null_mut()) };
    if cache_ctx.is_null() {
        // SAFETY: `group` was created above.
        unsafe { JSContextGroupRelease(group) };
        return Err(GuestLoadError::Instantiate(
            "JSGlobalContextCreateInGroup returned null".into(),
        ));
    }

    let mut holder = CachedJscModule {
        group,
        cache_ctx,
        module_obj: ptr::null_mut(),
        fuel_instrumented,
    };

    let arr = make_wasm_uint8_array(holder.cache_ctx, wasm_bytes)?;
    let compile_fn = eval_compile_fn(holder.cache_ctx)?;

    let args = [arr as JSValueRef];
    let mut exc: JSValueRef = ptr::null();
    // SAFETY: `cache_ctx`, `compile_fn`, and `args` are valid JSC handles.
    let val = unsafe {
        JSObjectCallAsFunction(
            holder.cache_ctx,
            compile_fn,
            ptr::null_mut(),
            args.len(),
            args.as_ptr(),
            &raw mut exc,
        )
    };
    if !exc.is_null() || val.is_null() {
        let msg = js_value_to_string(holder.cache_ctx, exc);
        if let Some(rest) = msg.split_once(COMPILE_ERR_PREFIX).map(|(_, r)| r) {
            return Err(GuestLoadError::Compile(rest.to_owned()));
        }
        return Err(GuestLoadError::Compile(msg));
    }

    // SAFETY: `cache_ctx` and `val` are valid JSC handles.
    if !unsafe { JSValueIsObject(holder.cache_ctx, val) } {
        return Err(GuestLoadError::Compile(
            "WebAssembly.Module did not return an object".into(),
        ));
    }
    let mut obj_exc: JSValueRef = ptr::null();
    // SAFETY: `cache_ctx` and `val` are valid JSC handles.
    let module_obj = unsafe { JSValueToObject(holder.cache_ctx, val, &raw mut obj_exc) };
    if !obj_exc.is_null() || module_obj.is_null() {
        return Err(GuestLoadError::Compile(js_value_to_string(
            holder.cache_ctx,
            obj_exc,
        )));
    }
    // SAFETY: `cache_ctx` and `module_obj` are valid JSC handles; unprotected in `Drop`.
    unsafe { JSValueProtect(holder.cache_ctx, module_obj) };
    holder.module_obj = module_obj;
    Ok(holder)
}

fn make_wasm_uint8_array(
    ctx: JSGlobalContextRef,
    wasm_bytes: &[u8],
) -> Result<JSObjectRef, GuestLoadError> {
    let mut exc: JSValueRef = ptr::null();
    // SAFETY: `ctx` is a valid JSC context.
    let arr = unsafe {
        JSObjectMakeTypedArray(
            ctx,
            JSTypedArrayType::Uint8Array,
            wasm_bytes.len(),
            &raw mut exc,
        )
    };
    if !exc.is_null() || arr.is_null() {
        return Err(GuestLoadError::Instantiate(js_value_to_string(ctx, exc)));
    }
    if !wasm_bytes.is_empty() {
        // SAFETY: `ctx` and `arr` are valid; `arr` has length `wasm_bytes.len()`.
        let dst = unsafe { JSObjectGetTypedArrayBytesPtr(ctx, arr, &raw mut exc) };
        if !exc.is_null() || dst.is_null() {
            return Err(GuestLoadError::Instantiate(js_value_to_string(ctx, exc)));
        }
        // SAFETY: `dst` is a newly allocated `Uint8Array` of `wasm_bytes.len()` bytes.
        unsafe {
            ptr::copy_nonoverlapping(wasm_bytes.as_ptr(), dst.cast::<u8>(), wasm_bytes.len());
        }
    }
    Ok(arr)
}

fn eval_compile_fn(ctx: JSGlobalContextRef) -> Result<JSObjectRef, GuestLoadError> {
    let script = JsString::from_cstr(COMPILE_MODULE_JS);
    let source_url = JsString::from_cstr(c"nv_jsc_compile.js");
    let mut exc: JSValueRef = ptr::null();
    // SAFETY: `ctx`, `script`, and `source_url` are valid JSC handles.
    let val = unsafe {
        JSEvaluateScript(
            ctx,
            script.as_raw(),
            ptr::null_mut(),
            source_url.as_raw(),
            1,
            &raw mut exc,
        )
    };
    if !exc.is_null() || val.is_null() {
        return Err(GuestLoadError::Instantiate(js_value_to_string(ctx, exc)));
    }
    // SAFETY: `ctx` and `val` are valid JSC handles.
    if !unsafe { JSValueIsObject(ctx, val) } {
        return Err(GuestLoadError::Instantiate(
            "compile script did not evaluate to a function".into(),
        ));
    }
    let obj = unsafe { JSValueToObject(ctx, val, &raw mut exc) };
    if !exc.is_null() || obj.is_null() || !unsafe { JSObjectIsFunction(ctx, obj) } {
        return Err(GuestLoadError::Instantiate(
            "compile script result is not callable".into(),
        ));
    }
    Ok(obj)
}
