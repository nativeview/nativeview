//! Direct-First C-ABI `NveModDesktopMenuHostOps` boxing for [`DesktopMenuBackend`]
//! forwarding the caller's [`SurfaceToken`] into `show_context_menu_for_surface`.

use std::ffi::c_void;
use std::mem::size_of;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use nve_abi::codec::{ByteReader, CodecError, DEFAULT_MAX_ITEMS};
use nve_abi::{
    direct_bytes_arg, InterfaceId, NveModStatus, OwnedHostOps, SurfaceToken,
    NVE_DIRECT_ABI_VERSION,
};
use nve_host_services::ServiceError;

use crate::generated::{
    ContextMenuRequest, MenuItemPatch, MenuItemSpec, NveHybridRawDesktopMenuCapabilities,
    NveHybridRawTrayAnchorRect, NveModDesktopMenuHostOps, TrayIconPatch, TrayIconSpec,
    NVE_MOD_DESKTOP_MENU_SCHEMA_HASH, NVE_MOD_DESKTOP_MENU_SERVICE_ID,
};
use crate::DesktopMenuBackend;

fn decode_items_wire(bytes: &[u8]) -> Result<Vec<MenuItemSpec>, NveModStatus> {
    let mut r = ByteReader::new(bytes);
    let items = r
        .read_vec(DEFAULT_MAX_ITEMS, 22, MenuItemSpec::decode_wire)
        .map_err(|_| NveModStatus::InvalidArg)?;
    r.finish().map_err(|_| NveModStatus::InvalidArg)?;
    Ok(items)
}

fn decode_exact<T>(
    bytes: &[u8],
    f: impl FnOnce(&mut ByteReader<'_>) -> Result<T, CodecError>,
) -> Result<T, NveModStatus> {
    let mut r = ByteReader::new(bytes);
    let val = f(&mut r).map_err(|_| NveModStatus::InvalidArg)?;
    r.finish().map_err(|_| NveModStatus::InvalidArg)?;
    Ok(val)
}

/// Executes a Direct-FFI callback against a pinned `Arc<B>` context with panic boundary.
///
/// # Safety
/// `ctx` must either be null or point to a live `Box<Arc<B>>` owned by the `OwnedHostOps`.
unsafe fn run_direct_op<B: DesktopMenuBackend + ?Sized + 'static>(
    ctx: *mut c_void,
    f: impl FnOnce(&B) -> i32,
) -> i32 {
    if ctx.is_null() {
        return NveModStatus::NullHandle.as_i32();
    }
    catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: Caller guarantees `ctx` is a live `Box<Arc<B>>` for the duration of the call.
        let b = Arc::clone(unsafe { &*ctx.cast::<Arc<B>>() });
        f(b.as_ref())
    }))
    .unwrap_or(NveModStatus::InternalError.as_i32())
}

/// Decodes a Direct-FFI byte-slice argument and runs `f` against `ctx`.
///
/// # Safety
/// `ctx` must satisfy [`run_direct_op`]; `(ptr, len)` must be valid for reads during this call.
unsafe fn run_direct_bytes_op<B: DesktopMenuBackend + ?Sized + 'static, T>(
    ctx: *mut c_void,
    ptr: *const u8,
    len: usize,
    decode: impl FnOnce(&[u8]) -> Result<T, NveModStatus>,
    call: impl FnOnce(&B, T) -> Result<(), ServiceError>,
) -> i32 {
    // SAFETY: Forwarded from caller's `ctx` guarantee.
    unsafe {
        run_direct_op::<B>(ctx, |b| {
            // SAFETY: Caller guarantees `(ptr, len)` is readable for the duration of the FFI call.
            let Ok(raw) = direct_bytes_arg(ptr, len) else {
                return NveModStatus::InvalidArg.as_i32();
            };
            let decoded = match decode(raw) {
                Ok(v) => v,
                Err(st) => return st.as_i32(),
            };
            match call(b, decoded) {
                Ok(()) => NveModStatus::Ok.as_i32(),
                Err(e) => NveModStatus::from(e).as_i32(),
            }
        })
    }
}

/// Boxes any [`DesktopMenuBackend`] into a Direct-First C-ABI [`NveModDesktopMenuHostOps`] table,
/// forwarding the caller's canonical [`SurfaceToken`] into `show_context_menu_for_surface`.
pub fn box_desktop_menu_backend_host_ops<B: DesktopMenuBackend + ?Sized + 'static>(
    backend: Arc<B>,
) -> OwnedHostOps<NveModDesktopMenuHostOps> {
    unsafe fn drop_ctx<B: DesktopMenuBackend + ?Sized + 'static>(ctx: *mut c_void) {
        // SAFETY: `ctx` was created via `Box::into_raw(Box::new(Arc<B>))`.
        drop(unsafe { Box::from_raw(ctx.cast::<Arc<B>>()) });
    }

    unsafe extern "C" fn op_capabilities<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        out_ok: *mut NveHybridRawDesktopMenuCapabilities,
    ) -> i32 {
        if out_ok.is_null() {
            return NveModStatus::InvalidArg.as_i32();
        }
        // SAFETY: `ctx` is owned by `OwnedHostOps` and `out_ok` is checked non-null above.
        unsafe {
            run_direct_op::<B>(ctx, |b| match b.capabilities() {
                Ok(v) => {
                    *out_ok = NveHybridRawDesktopMenuCapabilities::from(v);
                    NveModStatus::Ok.as_i32()
                }
                Err(e) => NveModStatus::from(e).as_i32(),
            })
        }
    }

    unsafe extern "C" fn op_set_app_menu<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe { run_direct_bytes_op::<B, _>(ctx, ptr, len, decode_items_wire, |b, v| b.set_app_menu(v)) }
    }

    unsafe extern "C" fn op_set_window_menu<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        surface_id: u32,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe {
            run_direct_bytes_op::<B, _>(ctx, ptr, len, decode_items_wire, |b, v| {
                b.set_window_menu(surface_id, v)
            })
        }
    }

    unsafe extern "C" fn op_update_item<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe {
            run_direct_bytes_op::<B, _>(
                ctx,
                ptr,
                len,
                |raw| decode_exact(raw, MenuItemPatch::decode_wire),
                |b, v| b.update_item(v),
            )
        }
    }

    unsafe extern "C" fn op_show_context_menu<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        surface: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe {
            run_direct_bytes_op::<B, _>(
                ctx,
                ptr,
                len,
                |raw| decode_exact(raw, ContextMenuRequest::decode_wire),
                |b, req| b.show_context_menu_for_surface(surface.canonicalize(), req),
            )
        }
    }

    unsafe extern "C" fn op_set_tray_icon<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe {
            run_direct_bytes_op::<B, _>(
                ctx,
                ptr,
                len,
                |raw| decode_exact(raw, TrayIconSpec::decode_wire),
                |b, spec| b.set_tray_icon(spec),
            )
        }
    }

    unsafe extern "C" fn op_update_tray_icon<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        ptr: *const u8,
        len: usize,
    ) -> i32 {
        // SAFETY: `ctx` and `(ptr, len)` are valid for this synchronous FFI call.
        unsafe {
            run_direct_bytes_op::<B, _>(
                ctx,
                ptr,
                len,
                |raw| decode_exact(raw, TrayIconPatch::decode_wire),
                |b, patch| b.update_tray_icon(patch),
            )
        }
    }

    unsafe extern "C" fn op_remove_tray_icon<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        tray_id: u32,
    ) -> i32 {
        // SAFETY: `ctx` is owned by `OwnedHostOps`.
        unsafe {
            run_direct_op::<B>(ctx, |b| match b.remove_tray_icon(tray_id) {
                Ok(()) => NveModStatus::Ok.as_i32(),
                Err(e) => NveModStatus::from(e).as_i32(),
            })
        }
    }

    unsafe extern "C" fn op_get_tray_anchor_rect<B: DesktopMenuBackend + ?Sized + 'static>(
        ctx: *mut c_void,
        _surface: SurfaceToken,
        tray_id: u32,
        out_ok: *mut NveHybridRawTrayAnchorRect,
    ) -> i32 {
        // SAFETY: `ctx` is owned by `OwnedHostOps`; `out_ok` is checked non-null before writing.
        unsafe {
            run_direct_op::<B>(ctx, |b| match b.get_tray_anchor_rect(tray_id) {
                Ok(None) => NveModStatus::OkNone.as_i32(),
                Ok(Some(rect)) => {
                    if out_ok.is_null() {
                        return NveModStatus::InvalidArg.as_i32();
                    }
                    *out_ok = NveHybridRawTrayAnchorRect::from(rect);
                    NveModStatus::Ok.as_i32()
                }
                Err(e) => NveModStatus::from(e).as_i32(),
            })
        }
    }

    let iface_id = InterfaceId(NVE_MOD_DESKTOP_MENU_SERVICE_ID.raw());
    let raw_ctx = Box::into_raw(Box::new(backend)).cast::<c_void>();
    let ops = NveModDesktopMenuHostOps {
        abi_version: NVE_DIRECT_ABI_VERSION,
        struct_size: size_of::<NveModDesktopMenuHostOps>() as u32,
        interface_id: iface_id,
        reserved: 0,
        schema_hash: NVE_MOD_DESKTOP_MENU_SCHEMA_HASH,
        host_ctx: raw_ctx,
        capabilities: Some(op_capabilities::<B>),
        set_app_menu: Some(op_set_app_menu::<B>),
        set_window_menu: Some(op_set_window_menu::<B>),
        update_item: Some(op_update_item::<B>),
        show_context_menu: Some(op_show_context_menu::<B>),
        set_tray_icon: Some(op_set_tray_icon::<B>),
        update_tray_icon: Some(op_update_tray_icon::<B>),
        remove_tray_icon: Some(op_remove_tray_icon::<B>),
        get_tray_anchor_rect: Some(op_get_tray_anchor_rect::<B>),
    };
    // SAFETY: `ops` begins with a valid `DirectOpsHeader` and `drop_ctx` frees `raw_ctx` once.
    unsafe {
        OwnedHostOps::new(
            ops,
            iface_id,
            NVE_MOD_DESKTOP_MENU_SCHEMA_HASH,
            raw_ctx,
            drop_ctx::<B>,
        )
    }
}
