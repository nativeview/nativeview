//! Canonical Windows Media Foundation (`IMFCaptureEngine` + D3D11 shared-texture ring) C11 camera
//! core FFI wrapper.
//!
//! Binds directly to the codegen'd [`NvModCameraHostOps`] vtable exported by
//! `nv_camera_win_core` (compiled via `build.rs` with `NV_CAMERA_WIN_RUST_BUILD=1`; zero
//! `#[link(name = ...)]` attributes in Rust sources per `[INV:os-module-single-source]`).

use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::{Arc, RwLock, Weak};

use nativeview_abi::{NvDirectEventSink, NvModStatus, OwnedHostOps, SurfaceToken};
use nativeview_resources::external_frame::{ExternalFrameLease, NvVideoFrame};

use crate::native::{CameraBarcodeConfigHandler, CameraFrameHandler, CameraSessionClosedHandler};
use crate::{
    CameraMirrorMode, CameraOrientationLock, CameraResizeMode, NvModCameraHostOps,
    NV_MOD_CAMERA_SCHEMA_HASH,
};

type RawWinCore = c_void;
type WinFrameFn =
    unsafe extern "C" fn(ctx: *mut c_void, session_id: u32, frame: *const NvVideoFrame);
type WinSessionClosedFn = unsafe extern "C" fn(ctx: *mut c_void, session_id: u32);
type WinBarcodeConfigFn = unsafe extern "C" fn(
    ctx: *mut c_void,
    session_id: u32,
    surface: SurfaceToken,
    enabled: bool,
    formats_mask: u32,
    throttle_ms: u32,
);

unsafe extern "C" {
    fn nv_camera_win_rs_core_create() -> *mut RawWinCore;
    fn nv_camera_win_rs_core_destroy(core: *mut RawWinCore);
    fn nv_camera_win_rs_core_get_ops(core: *const RawWinCore) -> *const NvModCameraHostOps;
    fn nv_camera_win_rs_core_set_event_sink(core: *mut RawWinCore, sink: NvDirectEventSink);
    fn nv_camera_win_rs_core_set_frame_callback(
        core: *mut RawWinCore,
        cb: Option<WinFrameFn>,
        ctx: *mut c_void,
    );
    fn nv_camera_win_rs_core_set_session_closed_callback(
        core: *mut RawWinCore,
        cb: Option<WinSessionClosedFn>,
        ctx: *mut c_void,
    );
    fn nv_camera_win_rs_core_set_barcode_config_callback(
        core: *mut RawWinCore,
        cb: Option<WinBarcodeConfigFn>,
        ctx: *mut c_void,
    );
    fn nv_camera_win_rs_core_attach_preview(
        core: *mut RawWinCore,
        session_id: u32,
        hwnd: *mut c_void,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    ) -> i32;
    fn nv_camera_win_rs_core_detach_preview(core: *mut RawWinCore, hwnd: *mut c_void);
    fn nv_camera_win_rs_core_update_preview_layout(
        core: *mut RawWinCore,
        hwnd: *mut c_void,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    );
    fn nv_camera_win_rs_core_insert_headless_session(
        core: *mut RawWinCore,
        surface: SurfaceToken,
    ) -> u32;
}

struct WinCameraCoreState {
    raw: NonNull<RawWinCore>,
    frame_cb: RwLock<Option<CameraFrameHandler>>,
    closed_cb: RwLock<Option<CameraSessionClosedHandler>>,
    barcode_cb: RwLock<Option<CameraBarcodeConfigHandler>>,
}

// SAFETY: `NvCameraWinCore` synchronizes all internal state with SRWLOCK/CRITICAL_SECTION.
unsafe impl Send for WinCameraCoreState {}
// SAFETY: Every C11 entrypoint on `NvCameraWinCore` is thread-safe.
unsafe impl Sync for WinCameraCoreState {}

impl Drop for WinCameraCoreState {
    fn drop(&mut self) {
        // SAFETY: Clear callbacks and synchronously close all active sessions before freeing `self`.
        unsafe {
            nv_camera_win_rs_core_set_frame_callback(self.raw.as_ptr(), None, ptr::null_mut());
            nv_camera_win_rs_core_set_session_closed_callback(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            nv_camera_win_rs_core_set_barcode_config_callback(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            nv_camera_win_rs_core_set_event_sink(self.raw.as_ptr(), NvDirectEventSink::EMPTY);
            nv_camera_win_rs_core_destroy(self.raw.as_ptr());
        }
    }
}

unsafe extern "C" fn win_frame_trampoline(
    ctx: *mut c_void,
    session_id: u32,
    raw_frame: *const NvVideoFrame,
) {
    if ctx.is_null() || raw_frame.is_null() {
        return;
    }
    // SAFETY: `raw_frame` points to a valid `NvVideoFrame` whose lease ownership transfers to us.
    let Ok(lease) = (unsafe { ExternalFrameLease::from_raw_owned(ptr::read(raw_frame)) }) else {
        return;
    };
    // SAFETY: `ctx` is the pinned `Arc<WinCameraCoreState>` target, drained before `Drop` completes.
    let state = unsafe { &*(ctx as *const WinCameraCoreState) };
    let cb = state
        .frame_cb
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(handler) = cb {
        handler(session_id, lease);
    }
}

unsafe extern "C" fn win_session_closed_trampoline(ctx: *mut c_void, session_id: u32) {
    if ctx.is_null() || session_id == 0 {
        return;
    }
    // SAFETY: `ctx` is the pinned `Arc<WinCameraCoreState>` target.
    let state = unsafe { &*(ctx as *const WinCameraCoreState) };
    let cb = state
        .closed_cb
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(handler) = cb {
        handler(session_id);
    }
}

unsafe extern "C" fn win_barcode_config_trampoline(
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
    // SAFETY: `ctx` is the pinned `Arc<WinCameraCoreState>` target.
    let state = unsafe { &*(ctx as *const WinCameraCoreState) };
    let cb = state
        .barcode_cb
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(handler) = cb {
        handler(session_id, surface, enabled, formats_mask, throttle_ms);
    }
}

unsafe fn release_win_core_arc(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw` in `WinCameraCore::to_owned_host_ops`.
        unsafe { drop(Arc::from_raw(ctx as *const WinCameraCoreState)) };
    }
}

/// Thread-safe handle to the canonical Windows Media Foundation `NvCameraWinCore`.
#[derive(Clone)]
pub struct WinCameraCore {
    state: Arc<WinCameraCoreState>,
}

impl fmt::Debug for WinCameraCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WinCameraCore").finish()
    }
}

impl Default for WinCameraCore {
    fn default() -> Self {
        Self::new()
    }
}

impl WinCameraCore {
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: Allocates the opaque C11 Windows camera core.
        let raw = NonNull::new(unsafe { nv_camera_win_rs_core_create() })
            .expect("nv_camera_win_rs_core_create returned null");
        Self {
            state: Arc::new(WinCameraCoreState {
                raw,
                frame_cb: RwLock::new(None),
                closed_cb: RwLock::new(None),
                barcode_cb: RwLock::new(None),
            }),
        }
    }

    #[must_use]
    pub fn with_event_sink(sink: NvDirectEventSink) -> Self {
        let core = Self::new();
        core.set_event_sink(Some(sink));
        core
    }

    pub fn set_event_sink(&self, sink: Option<NvDirectEventSink>) {
        // SAFETY: `self.state.raw` is live for `&self`.
        unsafe {
            nv_camera_win_rs_core_set_event_sink(
                self.state.raw.as_ptr(),
                sink.unwrap_or(NvDirectEventSink::EMPTY),
            );
        }
    }

    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        if handler.is_none() {
            // Drain all in-flight C frame callbacks BEFORE dropping the Rust closure.
            // SAFETY: `self.state.raw` is live for `&self` and drains `inflight_frame_cb`.
            unsafe {
                nv_camera_win_rs_core_set_frame_callback(
                    self.state.raw.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
            }
            *self.state.frame_cb.write().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        *self.state.frame_cb.write().unwrap_or_else(|e| e.into_inner()) = handler;
        let ctx_ptr = Arc::as_ptr(&self.state) as *mut c_void;
        // SAFETY: `Arc<WinCameraCoreState>` stays pinned until `Drop` clears and drains callbacks.
        unsafe {
            nv_camera_win_rs_core_set_frame_callback(
                self.state.raw.as_ptr(),
                Some(win_frame_trampoline),
                ctx_ptr,
            );
        }
    }

    pub fn set_session_closed_handler(&self, handler: Option<CameraSessionClosedHandler>) {
        if handler.is_none() {
            // Drain all in-flight C session-closed callbacks BEFORE dropping the Rust closure.
            // SAFETY: `self.state.raw` is live for `&self` and drains `inflight_closed_cb`.
            unsafe {
                nv_camera_win_rs_core_set_session_closed_callback(
                    self.state.raw.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
            }
            *self.state.closed_cb.write().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        *self.state.closed_cb.write().unwrap_or_else(|e| e.into_inner()) = handler;
        let ctx_ptr = Arc::as_ptr(&self.state) as *mut c_void;
        // SAFETY: `Arc<WinCameraCoreState>` stays pinned until `Drop` clears and drains callbacks.
        unsafe {
            nv_camera_win_rs_core_set_session_closed_callback(
                self.state.raw.as_ptr(),
                Some(win_session_closed_trampoline),
                ctx_ptr,
            );
        }
    }

    pub(crate) fn set_barcode_config_handler(&self, handler: Option<CameraBarcodeConfigHandler>) {
        if handler.is_none() {
            // SAFETY: `self.state.raw` is live for `&self` and drains in-flight callbacks.
            unsafe {
                nv_camera_win_rs_core_set_barcode_config_callback(
                    self.state.raw.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
            }
            *self.state.barcode_cb.write().unwrap_or_else(|e| e.into_inner()) = None;
            return;
        }
        *self.state.barcode_cb.write().unwrap_or_else(|e| e.into_inner()) = handler;
        let ctx_ptr = Arc::as_ptr(&self.state) as *mut c_void;
        // SAFETY: `Arc<WinCameraCoreState>` stays pinned until `Drop` clears and drains callbacks.
        unsafe {
            nv_camera_win_rs_core_set_barcode_config_callback(
                self.state.raw.as_ptr(),
                Some(win_barcode_config_trampoline),
                ctx_ptr,
            );
        }
    }

    pub(crate) fn downgrade(&self) -> WeakWinCameraCore {
        WeakWinCameraCore(Arc::downgrade(&self.state))
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NvModCameraHostOps>`] pointing directly at
    /// `NvCameraWinCore`'s codegen'd C ops table (zero Rust per-method thunks).
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NvModCameraHostOps> {
        // SAFETY: `nv_camera_win_rs_core_get_ops` returns a valid immutable `NvModCameraHostOps`.
        let ops_ptr = unsafe { nv_camera_win_rs_core_get_ops(self.state.raw.as_ptr()) };
        assert!(!ops_ptr.is_null(), "nv_camera_win_rs_core_get_ops returned null");
        // SAFETY: `ops_ptr` is non-null, aligned, and points to an initialized `#[repr(C)]` table.
        let ops = unsafe { ptr::read(ops_ptr) };
        let keep_alive = Arc::into_raw(Arc::clone(&self.state)) as *mut c_void;
        // SAFETY: `release_win_core_arc` drops the `Arc` once when `OwnedHostOps` drops.
        unsafe {
            OwnedHostOps::new(
                ops,
                ops.interface_id,
                NV_MOD_CAMERA_SCHEMA_HASH,
                keep_alive,
                release_win_core_arc,
            )
        }
    }

    /// Attaches native preview rendering onto a Win32 `HWND`.
    ///
    /// # Safety
    /// `hwnd` must be a valid Win32 window handle for the duration of preview attachment.
    pub unsafe fn attach_preview(
        &self,
        session_id: u32,
        hwnd: *mut c_void,
        resize_mode: CameraResizeMode,
        mirror_mode: CameraMirrorMode,
        orientation_lock: CameraOrientationLock,
    ) -> NvModStatus {
        // SAFETY: Caller guarantees `hwnd` is a valid Win32 HWND.
        let rc = unsafe {
            nv_camera_win_rs_core_attach_preview(
                self.state.raw.as_ptr(),
                session_id,
                hwnd,
                resize_mode as u8,
                mirror_mode as u8,
                orientation_lock as u8,
            )
        };
        NvModStatus::from_i32(rc)
    }

    /// Detaches preview rendering from `hwnd`.
    ///
    /// # Safety
    /// `hwnd` must be a valid Win32 window handle previously passed to [`Self::attach_preview`].
    pub unsafe fn detach_preview(&self, hwnd: *mut c_void) {
        // SAFETY: Caller guarantees `hwnd` is valid.
        unsafe { nv_camera_win_rs_core_detach_preview(self.state.raw.as_ptr(), hwnd) };
    }

    /// Updates preview layout/mirror/orientation on an attached `hwnd`.
    ///
    /// # Safety
    /// `hwnd` must be a valid Win32 window handle.
    pub unsafe fn update_preview_layout(
        &self,
        hwnd: *mut c_void,
        resize_mode: CameraResizeMode,
        mirror_mode: CameraMirrorMode,
        orientation_lock: CameraOrientationLock,
    ) {
        // SAFETY: Caller guarantees `hwnd` is valid.
        unsafe {
            nv_camera_win_rs_core_update_preview_layout(
                self.state.raw.as_ptr(),
                hwnd,
                resize_mode as u8,
                mirror_mode as u8,
                orientation_lock as u8,
            );
        }
    }

    /// Inserts a lightweight headless session bound to `surface` without opening capture hardware.
    #[doc(hidden)]
    pub fn insert_headless_session(&self, surface: SurfaceToken) -> u32 {
        // SAFETY: `self.state.raw` is live for `&self`.
        unsafe { nv_camera_win_rs_core_insert_headless_session(self.state.raw.as_ptr(), surface) }
    }
}

pub(crate) struct WeakWinCameraCore(Weak<WinCameraCoreState>);

impl WeakWinCameraCore {
    pub(crate) fn upgrade(&self) -> Option<WinCameraCore> {
        self.0.upgrade().map(|state| WinCameraCore { state })
    }
}
