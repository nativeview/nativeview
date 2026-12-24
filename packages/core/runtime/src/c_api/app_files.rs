//! App-file & Frame-0 C ABI entry points: staged `cdylib` app modules, `StateFile` persistence,
//! and `Frame0File` save/boot with its cache key (`boot_frame0_bytes` also works on `wasm32`).

use std::path::Path;

use nativeview_abi::runtime::{NvFrame0Environment, NvFrame0Key, NV_LAYOUT_DIR_LTR, NV_LAYOUT_DIR_RTL};
use nativeview_abi::{ColorScheme, NvBufferSlice, NvPropsRef, NvRuntimeHandle, NvStrSlice};
use nativeview_engine::{AppBuildId, Frame0Environment, Viewport, launch_props_hash};

use super::{host_bytes, required, status_of, with_runtime};
use crate::builder::RuntimeError;
use crate::surface::SurfaceRuntime;

/// Runs `f` with the UTF-8 path in `path` (`InvalidArg` when not valid UTF-8).
///
/// # Safety
/// `path` is readable for `path.len` bytes when `path.len > 0`.
unsafe fn with_path(
    op: &'static str,
    handle: NvRuntimeHandle,
    path: NvStrSlice,
    f: impl FnOnce(&SurfaceRuntime, &Path) -> Result<(), RuntimeError>,
) -> i32 {
    with_runtime(op, handle, |rt| {
        // SAFETY: Forwarded caller contract (`as_str` validates UTF-8).
        let path = unsafe { path.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("path is not a valid UTF-8 NvStrSlice"))?;
        f(rt, Path::new(path))
    })
}

pub(super) unsafe extern "C" fn rt_load_app_module(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    carry_state: u32,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::load_app_module", handle, utf8_path, |rt, path| {
            rt.load_app_module_shared(path, carry_state != 0)
        })
    }
}

pub(super) unsafe extern "C" fn rt_load_app_module_symbol(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    symbol_name: NvStrSlice,
    carry_state: u32,
) -> i32 {
    with_runtime("nv_runtime::load_app_module_symbol", handle, |rt| {
        // SAFETY: Forwarded caller contract (`as_str` validates UTF-8).
        let path = unsafe { utf8_path.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("path is not a valid UTF-8 NvStrSlice"))?;
        // SAFETY: Forwarded caller contract (`as_str` validates UTF-8).
        let symbol = unsafe { symbol_name.as_str() }
            .map_err(|_| RuntimeError::InvalidArg("symbol is not a valid UTF-8 NvStrSlice"))?;
        rt.load_app_module_symbol_shared(Path::new(path), symbol, carry_state != 0)
    })
}

pub(super) unsafe extern "C" fn rt_save_state_file(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    schema_version: u32,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::save_state_file", handle, utf8_path, |rt, path| {
            rt.save_state_file_shared(path, schema_version)
        })
    }
}

pub(super) unsafe extern "C" fn rt_restore_state_file(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    schema_version: u32,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::restore_state_file", handle, utf8_path, |rt, path| {
            rt.restore_state_file_shared(path, schema_version)
        })
    }
}

pub(super) unsafe extern "C" fn rt_clear_state_file(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::clear_state_file", handle, utf8_path, |rt, path| {
            rt.clear_state_file_shared(path)
        })
    }
}

pub(super) unsafe extern "C" fn rt_save_frame0_file(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    app_build_id: u64,
    env_hash: u64,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::save_frame0_file", handle, utf8_path, |rt, path| {
            rt.save_frame0_file_shared(path, app_build_id, env_hash)
        })
    }
}

pub(super) unsafe extern "C" fn rt_boot_frame0_file(
    handle: NvRuntimeHandle,
    utf8_path: NvStrSlice,
    app_build_id: u64,
    env_hash: u64,
) -> i32 {
    // SAFETY: Forwarded caller contract for `utf8_path`.
    unsafe {
        with_path("nv_runtime::boot_frame0_file", handle, utf8_path, |rt, path| {
            rt.boot_frame0_file_shared(path, app_build_id, env_hash)
        })
    }
}

pub(super) unsafe extern "C" fn rt_boot_frame0_bytes(
    handle: NvRuntimeHandle,
    envelope: NvBufferSlice,
    app_build_id: u64,
    env_hash: u64,
) -> i32 {
    with_runtime("nv_runtime::boot_frame0_bytes", handle, |rt| {
        // SAFETY: Caller guarantees `envelope` is readable for `envelope.len` bytes when valid.
        let bytes = unsafe { host_bytes(envelope, "invalid frame0 envelope NvBufferSlice") }?;
        rt.boot_frame0_bytes_shared(bytes, app_build_id, env_hash)
    })
}

/// The key of a first frame rendered in `env` ([`Frame0Environment`] decides what counts).
///
/// # Safety
/// The slices and props of `env` are readable for this call.
unsafe fn frame0_key(env: &NvFrame0Environment) -> Result<NvFrame0Key, RuntimeError> {
    let text = |s: NvStrSlice| {
        // SAFETY: Forwarded caller contract (`as_str` validates UTF-8).
        unsafe { s.as_str() }.map_err(|_| RuntimeError::InvalidArg("frame0 environment text is not valid UTF-8"))
    };
    // SAFETY: Forwarded caller contract.
    let props = unsafe { NvPropsRef::try_from_raw_parts(env.launch_props, env.launch_prop_count) }
        .ok_or(RuntimeError::InvalidArg("invalid frame0 launch props"))?;
    if env.reserved != 0 {
        return Err(RuntimeError::InvalidArg("frame0 environment reserved bits must be zero"));
    }
    let right_to_left = match env.layout_direction {
        NV_LAYOUT_DIR_LTR => false,
        NV_LAYOUT_DIR_RTL => true,
        _ => return Err(RuntimeError::InvalidArg("frame0 layout_direction is no NV_LAYOUT_DIR_*")),
    };
    let app_build_id = AppBuildId::of_binary(Path::new(text(env.binary_path)?), text(env.app_version)?)
        .map_err(|_| RuntimeError::NotFound("frame0 key: the app binary cannot be read"))?;
    let environment = Frame0Environment {
        app_build_id,
        viewport: Viewport {
            width: env.viewport_width,
            height: env.viewport_height,
            scale_factor: env.scale_factor,
        },
        text_scale: env.text_scale,
        color_scheme: ColorScheme::opt_from_u8(env.color_scheme)
            .map_err(|_| RuntimeError::InvalidArg("frame0 color_scheme is no NV_COLOR_SCHEME_*"))?,
        right_to_left,
        locale: text(env.locale)?.to_owned(),
        launch_props_hash: launch_props_hash(props.iter())
            .map_err(|_| RuntimeError::InvalidArg("malformed frame0 launch prop"))?,
    };
    Ok(NvFrame0Key { app_build_id: app_build_id.0, env_hash: environment.env_hash() })
}

pub(super) unsafe extern "C" fn rt_frame0_key(
    env: *const NvFrame0Environment,
    out_key: *mut NvFrame0Key,
) -> i32 {
    status_of("nv_runtime::frame0_key", || {
        if !env.is_aligned() || !out_key.is_aligned() {
            return Err(RuntimeError::InvalidArg("misaligned frame0 environment or out_key"));
        }
        let out = required(out_key, "null out_key")?;
        // SAFETY: `env` is null or points to an aligned, readable `NvFrame0Environment`.
        let env = unsafe { env.as_ref() }.ok_or(RuntimeError::InvalidArg("null frame0 environment"))?;
        // SAFETY: Forwarded caller contract for the slices and props of `env`.
        let key = unsafe { frame0_key(env) }?;
        // SAFETY: `out` is a non-null aligned caller out slot.
        unsafe { out.write(key) };
        Ok(())
    })
}
