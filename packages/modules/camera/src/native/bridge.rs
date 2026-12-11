//! Shared FFI callback bridge used by canonical native camera cores (`AppleCameraCore`,
//! `LinuxCameraCore`) to avoid duplicating frame/lifecycle trampolines across OS wrappers.

use std::ffi::c_void;
use std::ptr;
use std::sync::RwLock;

#[cfg(target_os = "linux")]
use nativeview_abi::SurfaceToken;
use nativeview_resources::external_frame::{ExternalFrameLease, NvVideoFrame};

#[cfg(target_os = "linux")]
use crate::native::CameraBarcodeConfigHandler;
use crate::native::{CameraFrameHandler, CameraSessionClosedHandler};

/// Raw C frame callback signature shared by canonical OS cores.
pub type RawFrameCallback =
    unsafe extern "C" fn(ctx: *mut c_void, session_id: u32, frame: *const NvVideoFrame);

/// Raw C session-closed callback signature shared by canonical OS cores.
pub type RawSessionClosedCallback = unsafe extern "C" fn(ctx: *mut c_void, session_id: u32);

/// Raw C barcode-config callback signature shared by canonical OS cores.
#[cfg(target_os = "linux")]
pub type RawBarcodeConfigCallback = unsafe extern "C" fn(
    ctx: *mut c_void,
    session_id: u32,
    surface: SurfaceToken,
    enabled: bool,
    formats_mask: u32,
    throttle_ms: u32,
);

/// Heap-pinned callback bridge whose lifetime ends strictly after native `core_destroy`.
pub(crate) struct NativeFrameBridge {
    handler: RwLock<Option<CameraFrameHandler>>,
    session_closed_handler: RwLock<Option<CameraSessionClosedHandler>>,
    #[cfg(target_os = "linux")]
    barcode_config_handler: RwLock<Option<CameraBarcodeConfigHandler>>,
}

impl NativeFrameBridge {
    #[must_use]
    pub(crate) fn alloc_raw() -> *mut Self {
        Box::into_raw(Box::new(Self {
            handler: RwLock::new(None),
            session_closed_handler: RwLock::new(None),
            #[cfg(target_os = "linux")]
            barcode_config_handler: RwLock::new(None),
        }))
    }

    /// Updates the frame handler and returns `(callback, ctx)` for the C setter.
    ///
    /// # Safety
    /// `raw` must point to a live `NativeFrameBridge` allocated by [`Self::alloc_raw`].
    pub(crate) unsafe fn set_frame_handler(
        raw: *mut Self,
        handler: Option<CameraFrameHandler>,
    ) -> (Option<RawFrameCallback>, *mut c_void) {
        let has_handler = handler.is_some();
        // SAFETY: `raw` remains pinned until `core_destroy` completes.
        let bridge = unsafe { &*raw };
        *bridge.handler.write().unwrap_or_else(|e| e.into_inner()) = handler;
        if has_handler {
            (Some(on_native_video_frame), raw.cast())
        } else {
            (None, ptr::null_mut())
        }
    }

    /// Updates the session-closed handler and returns `(callback, ctx)` for the C setter.
    ///
    /// # Safety
    /// `raw` must point to a live `NativeFrameBridge` allocated by [`Self::alloc_raw`].
    pub(crate) unsafe fn set_session_closed_handler(
        raw: *mut Self,
        handler: Option<CameraSessionClosedHandler>,
    ) -> (Option<RawSessionClosedCallback>, *mut c_void) {
        let has_handler = handler.is_some();
        // SAFETY: `raw` remains pinned until `core_destroy` completes.
        let bridge = unsafe { &*raw };
        *bridge
            .session_closed_handler
            .write()
            .unwrap_or_else(|e| e.into_inner()) = handler;
        if has_handler {
            (Some(on_native_session_closed), raw.cast())
        } else {
            (None, ptr::null_mut())
        }
    }

    /// Updates the barcode-config handler and returns `(callback, ctx)` for the C setter.
    ///
    /// # Safety
    /// `raw` must point to a live `NativeFrameBridge` allocated by [`Self::alloc_raw`].
    #[cfg(target_os = "linux")]
    pub(crate) unsafe fn set_barcode_config_handler(
        raw: *mut Self,
        handler: Option<CameraBarcodeConfigHandler>,
    ) -> (Option<RawBarcodeConfigCallback>, *mut c_void) {
        let has_handler = handler.is_some();
        // SAFETY: `raw` remains pinned until `core_destroy` completes.
        let bridge = unsafe { &*raw };
        *bridge
            .barcode_config_handler
            .write()
            .unwrap_or_else(|e| e.into_inner()) = handler;
        if has_handler {
            (Some(on_native_barcode_config), raw.cast())
        } else {
            (None, ptr::null_mut())
        }
    }
}

/// C trampoline adopting an owned `NvVideoFrame` into [`ExternalFrameLease`].
///
/// # Safety
/// `ctx` must be a live [`NativeFrameBridge`] pointer and `raw_frame` a valid owned frame.
pub(crate) unsafe extern "C" fn on_native_video_frame(
    ctx: *mut c_void,
    session_id: u32,
    raw_frame: *const NvVideoFrame,
) {
    if ctx.is_null() || raw_frame.is_null() {
        return;
    }
    // SAFETY: `raw_frame` is a non-null pointer to a valid `NvVideoFrame` from C FFI.
    let frame = unsafe { ptr::read(raw_frame) };
    // SAFETY: The canonical C core transferred one lease ownership count to us.
    let Ok(lease) = (unsafe { ExternalFrameLease::from_raw_owned(frame) }) else {
        return;
    };
    // SAFETY: `ctx` is a heap-pinned `NativeFrameBridge` freed strictly after `core_destroy`.
    let bridge = unsafe { &*(ctx as *const NativeFrameBridge) };
    let handler = bridge
        .handler
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = handler {
        cb(session_id, lease);
    }
}

/// C trampoline notifying consumers when a session closes.
///
/// # Safety
/// `ctx` must be a live [`NativeFrameBridge`] pointer.
pub(crate) unsafe extern "C" fn on_native_session_closed(ctx: *mut c_void, session_id: u32) {
    if ctx.is_null() || session_id == 0 {
        return;
    }
    // SAFETY: `ctx` is a heap-pinned `NativeFrameBridge` freed strictly after `core_destroy`.
    let bridge = unsafe { &*(ctx as *const NativeFrameBridge) };
    let handler = bridge
        .session_closed_handler
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = handler {
        cb(session_id);
    }
}

/// C trampoline notifying consumers when a session updates its barcode scan configuration.
///
/// # Safety
/// `ctx` must be a live [`NativeFrameBridge`] pointer.
#[cfg(target_os = "linux")]
pub(crate) unsafe extern "C" fn on_native_barcode_config(
    ctx: *mut c_void,
    session_id: u32,
    surface: SurfaceToken,
    enabled: bool,
    formats_mask: u32,
    throttle_ms: u32,
) {
    if ctx.is_null() || session_id == 0 {
        return;
    }
    // SAFETY: `ctx` is a heap-pinned `NativeFrameBridge` freed strictly after `core_destroy`.
    let bridge = unsafe { &*(ctx as *const NativeFrameBridge) };
    let handler = bridge
        .barcode_config_handler
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = handler {
        cb(session_id, surface, enabled, formats_mask, throttle_ms);
    }
}
