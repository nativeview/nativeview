//! Shared-module multi-surface C ABI entry points (`rt_module_load`, `rt_module_from_interface`,
//! `rt_module_destroy`, `rt_attach_module`, `rt_module_reload`).

use std::ffi::c_void;
use std::path::Path;

use nve_abi::{
    NveBufferSlice, NveGetInterfaceFn, NveModuleHandle, NveRuntimeHandle, NveRuntimeStatus,
    NveStrSlice,
};

use super::{host_bytes, runtime_catch_unwind, set_last_error, with_runtime};
use crate::builder::RuntimeError;
use crate::module::RuntimeModule;

unsafe fn borrow_module<'a>(handle: NveModuleHandle) -> Option<&'a RuntimeModule> {
    if handle.is_null() {
        return None;
    }
    // SAFETY: Caller passes a live handle created by `rt_module_load` or `rt_module_from_interface`.
    Some(unsafe { &*(handle.cast::<RuntimeModule>()) })
}

pub(super) unsafe extern "C" fn rt_module_load(utf8_path: NveStrSlice) -> NveModuleHandle {
    runtime_catch_unwind("nve_runtime::module_load", std::ptr::null_mut(), || {
        // SAFETY: Caller guarantees `utf8_path` is readable for `len` bytes when `len > 0`.
        let path = match unsafe { utf8_path.as_str() } {
            Ok(s) if !s.is_empty() => Path::new(s),
            _ => {
                set_last_error("invalid or empty UTF-8 module path");
                return std::ptr::null_mut();
            }
        };
        match RuntimeModule::load(path) {
            Ok(module) => Box::into_raw(Box::new(module)).cast::<c_void>(),
            Err(err) => {
                set_last_error(err.to_string());
                std::ptr::null_mut()
            }
        }
    })
}

pub(super) unsafe extern "C" fn rt_module_from_interface(
    get_iface: Option<NveGetInterfaceFn>,
) -> NveModuleHandle {
    runtime_catch_unwind(
        "nve_runtime::module_from_interface",
        std::ptr::null_mut(),
        || {
            let Some(get_iface) = get_iface else {
                set_last_error("null NveGetInterfaceFn");
                return std::ptr::null_mut();
            };
            let module = RuntimeModule::from_get_interface(get_iface);
            Box::into_raw(Box::new(module)).cast::<c_void>()
        },
    )
}

pub(super) unsafe extern "C" fn rt_module_destroy(module: NveModuleHandle) {
    if module.is_null() {
        return;
    }
    runtime_catch_unwind("nve_runtime::module_destroy", (), || {
        // SAFETY: `module` was allocated by `rt_module_load` / `rt_module_from_interface`.
        drop(unsafe { Box::from_raw(module.cast::<RuntimeModule>()) });
    });
}

pub(super) unsafe extern "C" fn rt_attach_module(
    handle: NveRuntimeHandle,
    module: NveModuleHandle,
    surface_key: NveStrSlice,
    props_bytes: NveBufferSlice,
) -> i32 {
    with_runtime("nve_runtime::attach_module", handle, |rt| {
        // SAFETY: Caller passes a live `NveModuleHandle` or NULL (rejected here).
        let Some(mod_ref) = (unsafe { borrow_module(module) }) else {
            return Err(RuntimeError::InvalidArg("null NveModuleHandle"));
        };
        // SAFETY: Caller guarantees `surface_key` is readable for `len` bytes when `len > 0`.
        let key = unsafe { surface_key.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("surface_key is not valid UTF-8"))?;
        // SAFETY: Caller guarantees `props_bytes` is readable for `len` bytes when `len > 0`.
        let props = unsafe { host_bytes(props_bytes, "invalid props_bytes NveBufferSlice") }?;
        mod_ref.attach_surface(rt, key, props)
    })
}

pub(super) unsafe extern "C" fn rt_module_reload(
    module: NveModuleHandle,
    new_utf8_path: NveStrSlice,
    carry_state: u32,
) -> i32 {
    runtime_catch_unwind(
        "nve_runtime::module_reload",
        NveRuntimeStatus::Panic.as_i32(),
        || {
            // SAFETY: Caller passes a live `NveModuleHandle` or NULL (rejected here).
            let Some(mod_ref) = (unsafe { borrow_module(module) }) else {
                set_last_error("null NveModuleHandle");
                return NveRuntimeStatus::InvalidArg.as_i32();
            };
            // SAFETY: Caller guarantees `new_utf8_path` is readable for `len` bytes when `len > 0`.
            let path = match unsafe { new_utf8_path.as_str() } {
                Ok(s) if !s.is_empty() => Path::new(s),
                _ => {
                    set_last_error("new_utf8_path is not a valid non-empty UTF-8 NveStrSlice");
                    return NveRuntimeStatus::InvalidArg.as_i32();
                }
            };
            match mod_ref.reload(path, carry_state != 0) {
                Ok(_) => NveRuntimeStatus::Ok.as_i32(),
                Err(err) => {
                    set_last_error(err.to_string());
                    err.status().as_i32()
                }
            }
        },
    )
}
