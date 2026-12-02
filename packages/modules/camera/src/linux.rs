//! Canonical Linux (PipeWire / XDG Portal / V4L2) pure-C11 camera core FFI wrapper.
//!
//! Binds directly to the codegen'd [`NveModCameraHostOps`] vtable exported by
//! `NveCameraLinuxCore` with zero hand-written per-method marshalling wrappers.

use std::ffi::c_void;
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::Arc;

use nve_abi::{NveDirectEventSink, NveModStatus, OwnedHostOps, SurfaceToken};

use crate::native_bridge::{
    NativeFrameBridge, RawFrameCallback, RawSessionClosedCallback,
};
pub use crate::native_bridge::{CameraFrameHandler, CameraSessionClosedHandler};
use crate::{NveModCameraHostOps, NVE_MOD_CAMERA_SCHEMA_HASH};

type RawCore = c_void;

unsafe extern "C" {
    fn nve_camera_linux_rs_core_create() -> *mut RawCore;
    fn nve_camera_linux_rs_core_destroy(core: *mut RawCore);
    fn nve_camera_linux_rs_core_get_ops(core: *const RawCore) -> *const NveModCameraHostOps;
    fn nve_camera_linux_rs_core_set_event_sink(core: *mut RawCore, sink: NveDirectEventSink);
    fn nve_camera_linux_rs_core_set_frame_callback(
        core: *mut RawCore,
        cb: Option<RawFrameCallback>,
        ctx: *mut c_void,
    );
    fn nve_camera_linux_rs_core_set_session_closed_callback(
        core: *mut RawCore,
        cb: Option<RawSessionClosedCallback>,
        ctx: *mut c_void,
    );
    fn nve_camera_linux_rs_core_cancel_recording(
        core: *mut RawCore,
        surface: SurfaceToken,
        session_id: u32,
    ) -> i32;
    fn nve_camera_linux_rs_core_set_min_disk_bytes(
        core: *mut RawCore,
        min_start_bytes: u64,
        min_stop_bytes: u64,
    );
    fn nve_camera_linux_rs_core_insert_headless_session(
        core: *mut RawCore,
        surface: SurfaceToken,
    ) -> u32;
    fn nve_camera_linux_rs_core_submit_synthetic_frame(
        core: *mut RawCore,
        session_id: u32,
        width: u32,
        height: u32,
        pixel_format: u8,
        data_ptr: *const u8,
        data_len: usize,
        stride_bytes: u32,
        pts_ns: i64,
        is_mjpeg: bool,
    ) -> i32;
}

struct LinuxCameraInner {
    raw: NonNull<RawCore>,
    frame_bridge: *mut NativeFrameBridge,
}

// SAFETY: `NveCameraLinuxCore` synchronizes all internal state behind pthread mutexes and
// atomics; `NativeFrameBridge` is `Send + Sync`.
unsafe impl Send for LinuxCameraInner {}
// SAFETY: All FFI entry points on `NveCameraLinuxCore` are thread-safe.
unsafe impl Sync for LinuxCameraInner {}

impl Drop for LinuxCameraInner {
    fn drop(&mut self) {
        // SAFETY: Clear callbacks, synchronously stop capture/ramp threads inside `core_destroy`,
        // and only then free `frame_bridge`.
        unsafe {
            nve_camera_linux_rs_core_set_frame_callback(self.raw.as_ptr(), None, ptr::null_mut());
            nve_camera_linux_rs_core_set_session_closed_callback(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            nve_camera_linux_rs_core_set_event_sink(self.raw.as_ptr(), NveDirectEventSink::EMPTY);
            nve_camera_linux_rs_core_destroy(self.raw.as_ptr());
            if !self.frame_bridge.is_null() {
                drop(Box::from_raw(self.frame_bridge));
                self.frame_bridge = ptr::null_mut();
            }
        }
    }
}

unsafe fn drop_linux_inner(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw` in `LinuxCameraCore::to_owned_host_ops`.
        unsafe { drop(Arc::from_raw(ctx as *const LinuxCameraInner)) };
    }
}

/// Thread-safe handle to the canonical Linux PipeWire/Portal/V4L2 `NveCameraLinuxCore` instance.
#[derive(Clone)]
pub struct LinuxCameraCore {
    inner: Arc<LinuxCameraInner>,
}

impl fmt::Debug for LinuxCameraCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinuxCameraCore").finish()
    }
}

impl Default for LinuxCameraCore {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxCameraCore {
    /// Creates a new `NveCameraLinuxCore` instance.
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: Allocates the opaque C11 core.
        let raw = unsafe { nve_camera_linux_rs_core_create() };
        let raw = NonNull::new(raw).expect("nve_camera_linux_rs_core_create returned null");
        Self {
            inner: Arc::new(LinuxCameraInner {
                raw,
                frame_bridge: NativeFrameBridge::alloc_raw(),
            }),
        }
    }

    /// Creates a new core pre-wired with `sink` for Direct-FFI push events.
    #[must_use]
    pub fn with_event_sink(sink: NveDirectEventSink) -> Self {
        let this = Self::new();
        this.set_event_sink(Some(sink));
        this
    }

    /// Installs or clears the Direct-FFI push event sink.
    pub fn set_event_sink(&self, sink: Option<NveDirectEventSink>) {
        let raw_sink = sink.unwrap_or(NveDirectEventSink::EMPTY);
        // SAFETY: `self.inner.raw` is live for `&self`.
        unsafe { nve_camera_linux_rs_core_set_event_sink(self.inner.raw.as_ptr(), raw_sink) };
    }

    /// Installs or clears the zero-copy `DMA-BUF` / `CPU_BUFFER` -> `ExternalFrameLease` handler.
    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        // SAFETY: `frame_bridge` stays pinned until `LinuxCameraInner::drop` after `core_destroy`.
        let (cb, ctx) = unsafe {
            NativeFrameBridge::set_frame_handler(self.inner.frame_bridge, handler)
        };
        // SAFETY: `self.inner.raw` is live and `ctx` outlives callbacks.
        unsafe { nve_camera_linux_rs_core_set_frame_callback(self.inner.raw.as_ptr(), cb, ctx) };
    }

    /// Installs or clears the callback invoked whenever a camera session closes.
    pub fn set_session_closed_handler(&self, handler: Option<CameraSessionClosedHandler>) {
        // SAFETY: `frame_bridge` stays pinned until `LinuxCameraInner::drop` after `core_destroy`.
        let (cb, ctx) = unsafe {
            NativeFrameBridge::set_session_closed_handler(self.inner.frame_bridge, handler)
        };
        // SAFETY: `self.inner.raw` is live and `ctx` outlives callbacks.
        unsafe {
            nve_camera_linux_rs_core_set_session_closed_callback(
                self.inner.raw.as_ptr(),
                cb,
                ctx,
            );
        }
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NveModCameraHostOps>`] pointing directly at
    /// `NveCameraLinuxCore`'s codegen'd C ops table.
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NveModCameraHostOps> {
        // SAFETY: `nve_camera_linux_rs_core_get_ops` returns an immutable `NveModCameraHostOps`
        // kept alive by the cloned `Arc<LinuxCameraInner>`.
        let ops_ptr = unsafe { nve_camera_linux_rs_core_get_ops(self.inner.raw.as_ptr()) };
        assert!(
            !ops_ptr.is_null(),
            "nve_camera_linux_rs_core_get_ops returned null"
        );
        // SAFETY: `ops_ptr` is non-null, aligned, and points to an immutable `#[repr(C)]` vtable.
        let ops = unsafe { ptr::read(ops_ptr) };
        let keep_alive = Arc::into_raw(Arc::clone(&self.inner)) as *mut c_void;
        // SAFETY: `ops` begins with `DirectOpsHeader` and `drop_linux_inner` releases `keep_alive`.
        unsafe {
            OwnedHostOps::new(
                ops,
                ops.interface_id,
                NVE_MOD_CAMERA_SCHEMA_HASH,
                keep_alive,
                drop_linux_inner,
            )
        }
    }

    /// Cancels an active recording on `session_id` and deletes its partial output file.
    pub fn cancel_recording(&self, surface: SurfaceToken, session_id: u32) -> NveModStatus {
        // SAFETY: `self.inner.raw` is live.
        let rc = unsafe {
            nve_camera_linux_rs_core_cancel_recording(self.inner.raw.as_ptr(), surface, session_id)
        };
        NveModStatus::from_i32(rc)
    }

    /// Overrides the start/stop disk-space thresholds (`0` restores policy defaults).
    pub fn set_min_disk_bytes(&self, min_start_bytes: u64, min_stop_bytes: u64) {
        // SAFETY: `self.inner.raw` is live.
        unsafe {
            nve_camera_linux_rs_core_set_min_disk_bytes(
                self.inner.raw.as_ptr(),
                min_start_bytes,
                min_stop_bytes,
            );
        }
    }

    /// Registers a headless session bound to `surface` without opening capture hardware.
    #[doc(hidden)]
    pub fn insert_headless_session(&self, surface: SurfaceToken) -> u32 {
        // SAFETY: `self.inner.raw` is live.
        unsafe { nve_camera_linux_rs_core_insert_headless_session(self.inner.raw.as_ptr(), surface) }
    }

    /// Submits a synthetic CPU frame into a headless/live session for deterministic tests.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn submit_synthetic_frame(
        &self,
        session_id: u32,
        width: u32,
        height: u32,
        pixel_format: u8,
        data: &[u8],
        stride_bytes: u32,
        pts_ns: i64,
        is_mjpeg: bool,
    ) -> NveModStatus {
        // SAFETY: `data` slice pointer and length are valid for the duration of the call.
        let rc = unsafe {
            nve_camera_linux_rs_core_submit_synthetic_frame(
                self.inner.raw.as_ptr(),
                session_id,
                width,
                height,
                pixel_format,
                data.as_ptr(),
                data.len(),
                stride_bytes,
                pts_ns,
                is_mjpeg,
            )
        };
        NveModStatus::from_i32(rc)
    }
}
