//! Canonical Apple (`macOS` / `iOS`) AVFoundation camera core FFI wrapper.
//!
//! Binds directly to the codegen'd [`NveModCameraHostOps`] vtable exported by
//! `NveCameraAppleCore` with zero hand-written per-method marshalling wrappers and zero raw
//! `objc_msgSend` calls.

use std::ffi::{c_char, c_void, CString};
use std::fmt;
use std::ptr::{self, NonNull};
use std::sync::{Arc, RwLock};

use nve_abi::{NveDirectEventSink, NveModStatus, OwnedHostOps, SurfaceToken};
use nve_resources::external_frame::{ExternalFrameLease, NveVideoFrame};

use crate::{
    CameraMirrorMode, CameraOrientationLock, CameraResizeMode, NveModCameraHostOps,
    NVE_MOD_CAMERA_SCHEMA_HASH,
};

/// Callback receiving ownership of every zero-copy `CVPixelBuffer`-backed [`ExternalFrameLease`]
/// emitted by a live Apple camera session (or deterministic test emitter).
pub type CameraFrameHandler = Arc<dyn Fn(u32, ExternalFrameLease) + Send + Sync>;

/// Callback invoked whenever a camera session closes (`close_session` or `on_surface_teardown`)
/// so consumers such as `CameraFrameHub` can evict stale retained frames.
pub type CameraSessionClosedHandler = Arc<dyn Fn(u32) + Send + Sync>;

type RawCore = c_void;
type RawRecorder = c_void;

type RawFrameCallback =
    unsafe extern "C" fn(ctx: *mut c_void, session_id: u32, frame: *const NveVideoFrame);
type RawSessionClosedCallback = unsafe extern "C" fn(ctx: *mut c_void, session_id: u32);

unsafe extern "C" {
    fn nve_camera_apple_rs_core_create() -> *mut RawCore;
    fn nve_camera_apple_rs_core_destroy(core: *mut RawCore);
    fn nve_camera_apple_rs_core_host_ops(core: *const RawCore) -> *const NveModCameraHostOps;
    fn nve_camera_apple_rs_core_set_event_sink(core: *mut RawCore, sink: NveDirectEventSink);
    fn nve_camera_apple_rs_core_set_frame_callback(
        core: *mut RawCore,
        cb: Option<RawFrameCallback>,
        ctx: *mut c_void,
    );
    fn nve_camera_apple_rs_core_set_session_closed_callback(
        core: *mut RawCore,
        cb: Option<RawSessionClosedCallback>,
        ctx: *mut c_void,
    );
    fn nve_camera_apple_rs_core_attach_preview(
        core: *mut RawCore,
        session_id: u32,
        target_view_or_layer: *mut c_void,
        is_layer: bool,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    ) -> i32;
    fn nve_camera_apple_rs_core_detach_preview(
        core: *mut RawCore,
        target_view_or_layer: *mut c_void,
        is_layer: bool,
    );
    fn nve_camera_apple_rs_core_update_preview_layout(
        core: *mut RawCore,
        target_view_or_layer: *mut c_void,
        is_layer: bool,
        resize_mode: u8,
        mirror_mode: u8,
        orientation_lock: u8,
    );
    fn nve_camera_apple_rs_core_emit_pixel_buffer(
        core: *mut RawCore,
        session_id: u32,
        cv_pixel_buffer: *mut c_void,
        timestamp_ns: u64,
        rotation_deg: u16,
        mirrored: bool,
    ) -> i32;
    fn nve_camera_apple_rs_core_insert_headless_session(
        core: *mut RawCore,
        surface: SurfaceToken,
    ) -> u32;

    fn nve_camera_apple_rs_recorder_start(
        output_path_utf8: *const c_char,
        width: u32,
        height: u32,
        bitrate_bps: u32,
        enable_audio: bool,
        out_status: *mut i32,
    ) -> *mut RawRecorder;
    fn nve_camera_apple_rs_recorder_start_ex(
        output_path_utf8: *const c_char,
        width: u32,
        height: u32,
        bitrate_bps: u32,
        enable_audio: bool,
        enable_hdr: bool,
        out_status: *mut i32,
    ) -> *mut RawRecorder;
    fn nve_camera_apple_rs_recorder_set_min_disk_bytes(rec: *mut RawRecorder, min_stop_bytes: u64);
    fn nve_camera_apple_rs_volume_available_bytes_checked(
        path_utf8: *const c_char,
        out_bytes: *mut u64,
    ) -> bool;
    fn nve_camera_apple_rs_recorder_append_video_pb(
        rec: *mut RawRecorder,
        cv_pixel_buffer: *mut c_void,
        pts_ns: i64,
    ) -> i32;
    fn nve_camera_apple_rs_recorder_pause(rec: *mut RawRecorder) -> i32;
    fn nve_camera_apple_rs_recorder_resume(rec: *mut RawRecorder) -> i32;
    fn nve_camera_apple_rs_recorder_stop(
        rec: *mut RawRecorder,
        out_duration_ms: *mut u64,
        out_bytes_written: *mut u64,
        out_width: *mut u32,
        out_height: *mut u32,
    ) -> i32;
    fn nve_camera_apple_rs_recorder_cancel(rec: *mut RawRecorder) -> i32;
    fn nve_camera_apple_rs_recorder_destroy(rec: *mut RawRecorder);
}

struct FrameBridge {
    handler: RwLock<Option<CameraFrameHandler>>,
    session_closed_handler: RwLock<Option<CameraSessionClosedHandler>>,
}

unsafe extern "C" fn on_apple_video_frame(
    ctx: *mut c_void,
    session_id: u32,
    raw_frame: *const NveVideoFrame,
) {
    if ctx.is_null() || raw_frame.is_null() {
        return;
    }
    // SAFETY: `raw_frame` is a non-null pointer to a valid `NveVideoFrame` from C FFI.
    let frame = unsafe { ptr::read(raw_frame) };
    // SAFETY: `NveCameraAppleCore` transferred one `CVPixelBufferRetain` ownership count to us.
    let lease = unsafe { ExternalFrameLease::from_raw_owned(frame) };
    let Ok(lease) = lease else {
        return;
    };
    // SAFETY: `ctx` is a heap-pinned `FrameBridge` freed strictly after `core_destroy` drains
    // every capture queue.
    let bridge = unsafe { &*(ctx as *const FrameBridge) };
    let handler = bridge
        .handler
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = handler {
        cb(session_id, lease);
    }
}

unsafe extern "C" fn on_apple_session_closed(ctx: *mut c_void, session_id: u32) {
    if ctx.is_null() || session_id == 0 {
        return;
    }
    // SAFETY: `ctx` is a heap-pinned `FrameBridge` freed strictly after `core_destroy`.
    let bridge = unsafe { &*(ctx as *const FrameBridge) };
    let handler = bridge
        .session_closed_handler
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    if let Some(cb) = handler {
        cb(session_id);
    }
}

struct AppleCameraInner {
    raw: NonNull<RawCore>,
    frame_bridge: *mut FrameBridge,
}

// SAFETY: `NveCameraAppleCore` synchronizes all internal state behind its own locks and serial
// dispatch queues; `FrameBridge` is `Send + Sync`.
unsafe impl Send for AppleCameraInner {}
// SAFETY: All FFI entry points on `NveCameraAppleCore` are thread-safe.
unsafe impl Sync for AppleCameraInner {}

impl Drop for AppleCameraInner {
    fn drop(&mut self) {
        // SAFETY: Unregister callbacks, synchronously tear down every AVCaptureSession and
        // drain capture queues in `core_destroy`, and only then reclaim `frame_bridge`.
        unsafe {
            nve_camera_apple_rs_core_set_frame_callback(self.raw.as_ptr(), None, ptr::null_mut());
            nve_camera_apple_rs_core_set_session_closed_callback(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            nve_camera_apple_rs_core_set_event_sink(self.raw.as_ptr(), NveDirectEventSink::EMPTY);
            nve_camera_apple_rs_core_destroy(self.raw.as_ptr());
            if !self.frame_bridge.is_null() {
                drop(Box::from_raw(self.frame_bridge));
                self.frame_bridge = ptr::null_mut();
            }
        }
    }
}

unsafe fn drop_apple_inner(ctx: *mut c_void) {
    if !ctx.is_null() {
        // SAFETY: `ctx` came from `Arc::into_raw` in `AppleCameraCore::to_owned_host_ops`.
        unsafe { drop(Arc::from_raw(ctx as *const AppleCameraInner)) };
    }
}

/// Thread-safe handle to the canonical Apple AVFoundation `NveCameraAppleCore` instance.
#[derive(Clone)]
pub struct AppleCameraCore {
    inner: Arc<AppleCameraInner>,
}

impl fmt::Debug for AppleCameraCore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleCameraCore").finish()
    }
}

impl Default for AppleCameraCore {
    fn default() -> Self {
        Self::new()
    }
}

impl AppleCameraCore {
    /// Creates a new `NveCameraAppleCore` instance.
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: Allocates the opaque C/ObjC core.
        let raw = unsafe { nve_camera_apple_rs_core_create() };
        let raw = NonNull::new(raw).expect("nve_camera_apple_rs_core_create returned null");
        let frame_bridge = Box::into_raw(Box::new(FrameBridge {
            handler: RwLock::new(None),
            session_closed_handler: RwLock::new(None),
        }));
        Self {
            inner: Arc::new(AppleCameraInner { raw, frame_bridge }),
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
        unsafe { nve_camera_apple_rs_core_set_event_sink(self.inner.raw.as_ptr(), raw_sink) };
    }

    /// Installs or clears the zero-copy `CVPixelBuffer` -> [`ExternalFrameLease`] frame handler.
    pub fn set_frame_handler(&self, handler: Option<CameraFrameHandler>) {
        let has_handler = handler.is_some();
        // SAFETY: `frame_bridge` stays pinned until `AppleCameraInner::drop` after `core_destroy`.
        let bridge = unsafe { &*self.inner.frame_bridge };
        *bridge.handler.write().unwrap_or_else(|e| e.into_inner()) = handler;
        if has_handler {
            // SAFETY: `frame_bridge` outlives any callback invocation.
            unsafe {
                nve_camera_apple_rs_core_set_frame_callback(
                    self.inner.raw.as_ptr(),
                    Some(on_apple_video_frame),
                    self.inner.frame_bridge.cast(),
                );
            }
        } else {
            // SAFETY: Clearing the C callback stops further `CVPixelBufferRetain` emissions.
            unsafe {
                nve_camera_apple_rs_core_set_frame_callback(
                    self.inner.raw.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
            }
        }
    }

    /// Installs or clears the callback invoked whenever a camera session closes so consumers can
    /// evict retained frames for that session without disturbing sibling sessions.
    pub fn set_session_closed_handler(&self, handler: Option<CameraSessionClosedHandler>) {
        let has_handler = handler.is_some();
        // SAFETY: `frame_bridge` stays pinned until `AppleCameraInner::drop` after `core_destroy`.
        let bridge = unsafe { &*self.inner.frame_bridge };
        *bridge
            .session_closed_handler
            .write()
            .unwrap_or_else(|e| e.into_inner()) = handler;
        if has_handler {
            // SAFETY: `frame_bridge` outlives any callback invocation.
            unsafe {
                nve_camera_apple_rs_core_set_session_closed_callback(
                    self.inner.raw.as_ptr(),
                    Some(on_apple_session_closed),
                    self.inner.frame_bridge.cast(),
                );
            }
        } else {
            // SAFETY: Clearing the C callback stops further notifications.
            unsafe {
                nve_camera_apple_rs_core_set_session_closed_callback(
                    self.inner.raw.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
            }
        }
    }

    /// Returns a lifetime-safe [`OwnedHostOps<NveModCameraHostOps>`] pointing directly at
    /// `NveCameraAppleCore`'s codegen'd C ops table (zero Rust per-method thunks).
    #[must_use]
    pub fn to_owned_host_ops(&self) -> OwnedHostOps<NveModCameraHostOps> {
        // SAFETY: `nve_camera_apple_rs_core_host_ops` returns an immutable `NveModCameraHostOps`
        // whose `host_ctx` is `self.inner.raw`, kept alive by the cloned `Arc<AppleCameraInner>`
        // stored inside `OwnedHostOps` until the final lease drops.
        let ops_ptr = unsafe { nve_camera_apple_rs_core_host_ops(self.inner.raw.as_ptr()) };
        assert!(
            !ops_ptr.is_null(),
            "nve_camera_apple_rs_core_host_ops returned null"
        );
        // SAFETY: `ops_ptr` is non-null, aligned, and points to an immutable `#[repr(C)]` vtable.
        let ops = unsafe { ptr::read(ops_ptr) };
        let keep_alive = Arc::into_raw(Arc::clone(&self.inner)) as *mut c_void;
        // SAFETY: `ops` begins with `DirectOpsHeader` and `drop_apple_inner` releases `keep_alive` once.
        unsafe {
            OwnedHostOps::new(
                ops,
                ops.interface_id,
                NVE_MOD_CAMERA_SCHEMA_HASH,
                keep_alive,
                drop_apple_inner,
            )
        }
    }

    /// Attaches a native `AVCaptureVideoPreviewLayer` onto an `NSView`/`UIView` (`is_layer = false`)
    /// or `CALayer` (`is_layer = true`).
    ///
    /// # Safety
    /// `target_view_or_layer` must be a valid `NSView*`/`UIView*` or `CALayer*` matching `is_layer`.
    pub unsafe fn attach_preview(
        &self,
        session_id: u32,
        target_view_or_layer: *mut c_void,
        is_layer: bool,
        resize_mode: CameraResizeMode,
        mirror_mode: CameraMirrorMode,
        orientation_lock: CameraOrientationLock,
    ) -> NveModStatus {
        // SAFETY: Caller guarantees `target_view_or_layer` is valid and matches `is_layer`.
        let rc = unsafe {
            nve_camera_apple_rs_core_attach_preview(
                self.inner.raw.as_ptr(),
                session_id,
                target_view_or_layer,
                is_layer,
                resize_mode as u8,
                mirror_mode as u8,
                orientation_lock as u8,
            )
        };
        NveModStatus::from_i32(rc)
    }

    /// Detaches any preview layer previously attached to `target_view_or_layer`.
    ///
    /// # Safety
    /// `target_view_or_layer` must be a valid view or layer pointer matching `is_layer`.
    pub unsafe fn detach_preview(&self, target_view_or_layer: *mut c_void, is_layer: bool) {
        // SAFETY: Caller guarantees `target_view_or_layer` is valid and matches `is_layer`.
        unsafe {
            nve_camera_apple_rs_core_detach_preview(
                self.inner.raw.as_ptr(),
                target_view_or_layer,
                is_layer,
            );
        }
    }

    /// Updates gravity/mirror/orientation on an attached preview layer.
    ///
    /// # Safety
    /// `target_view_or_layer` must be a valid view or layer pointer matching `is_layer`.
    pub unsafe fn update_preview_layout(
        &self,
        target_view_or_layer: *mut c_void,
        is_layer: bool,
        resize_mode: CameraResizeMode,
        mirror_mode: CameraMirrorMode,
        orientation_lock: CameraOrientationLock,
    ) {
        // SAFETY: Caller guarantees `target_view_or_layer` is valid and matches `is_layer`.
        unsafe {
            nve_camera_apple_rs_core_update_preview_layout(
                self.inner.raw.as_ptr(),
                target_view_or_layer,
                is_layer,
                resize_mode as u8,
                mirror_mode as u8,
                orientation_lock as u8,
            );
        }
    }

    /// Production `CVPixelBuffer` -> `NveVideoFrame` emitter entry point.
    ///
    /// # Safety
    /// `cv_pixel_buffer` must be a live `CVPixelBufferRef`.
    pub unsafe fn emit_cv_pixel_buffer(
        &self,
        session_id: u32,
        cv_pixel_buffer: *mut c_void,
        timestamp_ns: u64,
        rotation_deg: u16,
        mirrored: bool,
    ) -> NveModStatus {
        // SAFETY: Caller guarantees `cv_pixel_buffer` is a live `CVPixelBufferRef`.
        let rc = unsafe {
            nve_camera_apple_rs_core_emit_pixel_buffer(
                self.inner.raw.as_ptr(),
                session_id,
                cv_pixel_buffer,
                timestamp_ns,
                rotation_deg,
                mirrored,
            )
        };
        NveModStatus::from_i32(rc)
    }

    /// Registers a lightweight headless session bound to `surface` without opening hardware, for
    /// deterministic `on_surface_teardown` and per-surface event routing tests.
    #[doc(hidden)]
    pub fn insert_headless_session(&self, surface: SurfaceToken) -> u32 {
        // SAFETY: `self.inner.raw` is live for `&self`.
        unsafe { nve_camera_apple_rs_core_insert_headless_session(self.inner.raw.as_ptr(), surface) }
    }
}

/// Summary returned when [`AppleCameraRecorder::stop`] finalizes an MP4 file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppleRecordedMeta {
    pub duration_ms: u64,
    pub bytes_written: u64,
    pub width: u32,
    pub height: u32,
}

/// RAII wrapper around the production `AVAssetWriter` pause/resume PTS-offset recorder.
pub struct AppleCameraRecorder {
    raw: NonNull<RawRecorder>,
}

// SAFETY: `NveCameraAppleRecorder` synchronizes access on its own lock and writer state.
unsafe impl Send for AppleCameraRecorder {}

impl AppleCameraRecorder {
    pub fn start(
        output_path: &str,
        width: u32,
        height: u32,
        bitrate_bps: u32,
        enable_audio: bool,
    ) -> Result<Self, NveModStatus> {
        Self::start_with_hdr(output_path, width, height, bitrate_bps, enable_audio, false)
    }

    pub fn start_with_hdr(
        output_path: &str,
        width: u32,
        height: u32,
        bitrate_bps: u32,
        enable_audio: bool,
        enable_hdr: bool,
    ) -> Result<Self, NveModStatus> {
        let c_path = CString::new(output_path).map_err(|_| NveModStatus::InvalidArg)?;
        let mut status: i32 = 0;
        // SAFETY: `c_path` is NUL-terminated UTF-8 and `&mut status` is valid.
        let raw = unsafe {
            if enable_hdr {
                nve_camera_apple_rs_recorder_start_ex(
                    c_path.as_ptr(),
                    width,
                    height,
                    bitrate_bps,
                    enable_audio,
                    true,
                    &mut status,
                )
            } else {
                nve_camera_apple_rs_recorder_start(
                    c_path.as_ptr(),
                    width,
                    height,
                    bitrate_bps,
                    enable_audio,
                    &mut status,
                )
            }
        };
        match NonNull::new(raw) {
            Some(ptr) => Ok(Self { raw: ptr }),
            None => Err(NveModStatus::from_i32(status)),
        }
    }

    pub fn set_min_disk_bytes(&self, min_stop_bytes: u64) {
        // SAFETY: `self.raw` is live.
        unsafe { nve_camera_apple_rs_recorder_set_min_disk_bytes(self.raw.as_ptr(), min_stop_bytes) };
    }

    pub fn volume_available_bytes(path: &str) -> Option<u64> {
        let c_path = CString::new(path).ok()?;
        let mut bytes = 0u64;
        // SAFETY: `c_path` is NUL-terminated UTF-8 and `&mut bytes` is valid.
        let ok = unsafe {
            nve_camera_apple_rs_volume_available_bytes_checked(c_path.as_ptr(), &mut bytes)
        };
        ok.then_some(bytes)
    }

    /// Appends a `CVPixelBufferRef` at `pts_ns` (applying accumulated pause-offset adjustment).
    ///
    /// # Safety
    /// `cv_pixel_buffer` must be a valid `CVPixelBufferRef`.
    pub unsafe fn append_video_pixel_buffer(
        &self,
        cv_pixel_buffer: *mut c_void,
        pts_ns: i64,
    ) -> Result<(), NveModStatus> {
        // SAFETY: Caller guarantees `cv_pixel_buffer` is a live `CVPixelBufferRef`.
        let rc = unsafe {
            nve_camera_apple_rs_recorder_append_video_pb(self.raw.as_ptr(), cv_pixel_buffer, pts_ns)
        };
        let status = NveModStatus::from_i32(rc);
        if status.is_ok() { Ok(()) } else { Err(status) }
    }

    pub fn pause(&self) -> Result<(), NveModStatus> {
        // SAFETY: `self.raw` is live.
        let status = NveModStatus::from_i32(unsafe {
            nve_camera_apple_rs_recorder_pause(self.raw.as_ptr())
        });
        if status.is_ok() { Ok(()) } else { Err(status) }
    }

    pub fn resume(&self) -> Result<(), NveModStatus> {
        // SAFETY: `self.raw` is live.
        let status = NveModStatus::from_i32(unsafe {
            nve_camera_apple_rs_recorder_resume(self.raw.as_ptr())
        });
        if status.is_ok() { Ok(()) } else { Err(status) }
    }

    pub fn stop(&self) -> Result<AppleRecordedMeta, NveModStatus> {
        let mut duration_ms = 0u64;
        let mut bytes_written = 0u64;
        let mut width = 0u32;
        let mut height = 0u32;
        // SAFETY: `self.raw` and all output pointers are valid.
        let rc = unsafe {
            nve_camera_apple_rs_recorder_stop(
                self.raw.as_ptr(),
                &mut duration_ms,
                &mut bytes_written,
                &mut width,
                &mut height,
            )
        };
        let status = NveModStatus::from_i32(rc);
        if status.is_ok() {
            Ok(AppleRecordedMeta {
                duration_ms,
                bytes_written,
                width,
                height,
            })
        } else {
            Err(status)
        }
    }

    pub fn cancel(&self) -> Result<(), NveModStatus> {
        // SAFETY: `self.raw` is live.
        let status = NveModStatus::from_i32(unsafe {
            nve_camera_apple_rs_recorder_cancel(self.raw.as_ptr())
        });
        if status.is_ok() { Ok(()) } else { Err(status) }
    }
}

impl Drop for AppleCameraRecorder {
    fn drop(&mut self) {
        // SAFETY: Destroys the recorder once on drop.
        unsafe { nve_camera_apple_rs_recorder_destroy(self.raw.as_ptr()) };
    }
}
