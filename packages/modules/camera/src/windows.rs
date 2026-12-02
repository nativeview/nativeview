//! Canonical Windows Media Foundation (`IMFCaptureEngine` + D3D11 shared-texture ring) C11 camera
//! core FFI wrapper.
//!
//! Binds directly to the codegen'd [`NveModCameraHostOps`] vtable exported by
//! `nve_camera_win_core` (compiled via `build.rs` with `NVE_CAMERA_WIN_RUST_BUILD=1`; zero
//! `#[link(name = ...)]` attributes in Rust sources per `[INV:os-module-single-source]`).

use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::{Arc, RwLock};

use nve_abi::{NveDirectEventSink, NveModStatus, OwnedHostOps, SurfaceToken};
use nve_resources::external_frame::{ExternalFrameLease, NveVideoFrame};

use crate::native::{CameraFrameHandler, CameraSessionClosedHandler};
use crate::{
    CameraMirrorMode, CameraOrientationLock, CameraResizeMode, NveModCameraHostOps,
    NVE_MOD_CAMERA_SCHEMA_HASH,
};

type RawWinCore = c_void;
type WinFrameFn =
    unsafe extern "C" fn(ctx: *mut c_void, session_id: u32, frame: *const NveVideoFrame);
type WinSessionClosedFn = unsafe extern "C" fn(ctx: *mut c_void, session_id: u32);

unsafe extern "C" {
    fn nve_camera_win_rs_core_create() -> *mut RawWinCore;
    fn nve_camera_win_rs_core_destroy(core: *mut RawWinCore);
    fn nve_camera_win_rs_core_get_ops(core: *const RawWinCore) -> *const NveModCameraHostOps;
    fn nve_camera_win_rs_core_set_event_sink(core: *mut RawWinCore, sink: NveDirectEventSink);
    fn nve_camera_win_rs_core_set_frame_callback(
        core: *mut RawWinCore,
        cb: Option<WinFrameFn>,
        ctx: *mut c_void,
    );
    fn nve_camera_win_rs_core_set_session_closed_callback(
        core: *mut RawWinCore,
        cb: Option<WinSessionClosedFn>,
        ctx: *mut c_void,
    );
    fn nve_camera_win_rs_core_attach_preview(
        core: *mut RawWinCore,
        session_id: u32,
        hwnd: *mut c_void,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    ) -> i32;
    fn nve_camera_win_rs_core_detach_preview(core: *mut RawWinCore, hwnd: *mut c_void);
    fn nve_camera_win_rs_core_update_preview_layout(
        core: *mut RawWinCore,
        hwnd: *mut c_void,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    );
    fn nve_camera_win_rs_core_insert_headless_session(
        core: *mut RawWinCore,
        surface: SurfaceToken,
    ) -> u32;
}

struct WinCameraCoreState {
    raw: NonNull<RawWinCore>,
    frame_cb: RwLock<Option<CameraFrameHandler>>,
    closed_cb: RwLock<Option<CameraSessionClosedHandler>>,
}

// SAFETY: `NveCameraWinCore` synchronizes all internal state with SRWLOCK/CRITICAL_SECTION.
unsafe impl Send for WinCameraCoreState {}
// SAFETY: Every C11 entrypoint on `NveCameraWinCore` is thread-safe.
unsafe impl Sync for WinCameraCoreState {}

impl Drop for WinCameraCoreState {
    fn drop(&mut self) {
        // SAFETY: Clear callbacks and synchronously close all active sessions before freeing `self`.
        unsafe {
            nve_camera_win_rs_core_set_frame_callback(self.raw.as_ptr(), None, ptr::null_mut());
            nve_camera_win_rs_core_set_session_closed_callback(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            nve_camera_win_rs_core_set_event_sink(self.raw.as_ptr(), NveDirectEventSink::EMPTY);
            nve_camera_win_rs_core_destroy(self.raw.as_ptr());
        }
    }
}

unsafe extern "C" fn win_frame_trampoline(
    ctx: *mut c_void,
    session_id: u32,
    raw_frame: *const NveVideoFrame,
) {
    if ctx.is_null() || raw_frame.is_null() {
        return;
    }
    // SAFETY: `raw_frame` points to a valid `NveVideoFrame` whose lease ownership transfers to us.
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

unsafe fn release_win_core_arc(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw` in `WinCameraCore::to_owned_host_ops`.
        unsafe { drop(Arc::from_raw(ctx as *const WinCameraCoreState)) };
    }
}

/// Thread-safe handle to the canonical Windows Media Foundation `NveCameraWinCore`.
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
        let raw = NonNull::new(unsafe { nve_camera_win_rs_core_create() })
            .expect("nve_camera_win_rs_core_create returned null");
        Self {
            state: Arc::new(WinCameraCoreState {
                raw,
                frame_cb: RwLock::new(None),
                closed_cb: RwLock::new(None),
            }),
        }
    }

    #[must_use]
    pub fn with_event_sink(sink: NveDirectEventSink) -> Self {
        let core = Self::new();
        core.set_event_sink(Some(sink));
        core
    }

    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        // SAFETY: `self.state.raw` is live for `&self`.
        unsafe {
            nve_camera_win_rs_core_set_event_sink(
                self.state.raw.as_ptr(),
                sink.unwrap_or(NveDirectEventSink::EMPTY),
            );
        }
    }

    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        if handler.is_none() {
            // Drain all in-flight C frame callbacks BEFORE dropping the Rust closure.
            // SAFETY: `self.state.raw` is live for `&self` and drains `inflight_frame_cb`.
            unsafe {
                nve_camera_win_rs_core_set_frame_callback(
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
            nve_camera_win_rs_core_set_frame_callback(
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
                nve_camera_win_rs_core_set_session_closed_callback(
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
            nve_camera_win_rs_core_set_session_closed_callback(
                self.state.raw.as_ptr(),
                Some(win_session_closed_trampoline),
                ctx_ptr,
            );
        }
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NveModCameraHostOps>`] pointing directly at
    /// `NveCameraWinCore`'s codegen'd C ops table (zero Rust per-method thunks).
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NveModCameraHostOps> {
        // SAFETY: `nve_camera_win_rs_core_get_ops` returns a valid immutable `NveModCameraHostOps`.
        let ops_ptr = unsafe { nve_camera_win_rs_core_get_ops(self.state.raw.as_ptr()) };
        assert!(!ops_ptr.is_null(), "nve_camera_win_rs_core_get_ops returned null");
        // SAFETY: `ops_ptr` is non-null, aligned, and points to an initialized `#[repr(C)]` table.
        let ops = unsafe { ptr::read(ops_ptr) };
        let keep_alive = Arc::into_raw(Arc::clone(&self.state)) as *mut c_void;
        // SAFETY: `release_win_core_arc` drops the `Arc` once when `OwnedHostOps` drops.
        unsafe {
            OwnedHostOps::new(
                ops,
                ops.interface_id,
                NVE_MOD_CAMERA_SCHEMA_HASH,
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
    ) -> NveModStatus {
        // SAFETY: Caller guarantees `hwnd` is a valid Win32 HWND.
        let rc = unsafe {
            nve_camera_win_rs_core_attach_preview(
                self.state.raw.as_ptr(),
                session_id,
                hwnd,
                resize_mode as u8,
                mirror_mode as u8,
                orientation_lock as u8,
            )
        };
        NveModStatus::from_i32(rc)
    }

    /// Detaches preview rendering from `hwnd`.
    ///
    /// # Safety
    /// `hwnd` must be a valid Win32 window handle previously passed to [`Self::attach_preview`].
    pub unsafe fn detach_preview(&self, hwnd: *mut c_void) {
        // SAFETY: Caller guarantees `hwnd` is valid.
        unsafe { nve_camera_win_rs_core_detach_preview(self.state.raw.as_ptr(), hwnd) };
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
            nve_camera_win_rs_core_update_preview_layout(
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
        unsafe { nve_camera_win_rs_core_insert_headless_session(self.state.raw.as_ptr(), surface) }
    }
}
