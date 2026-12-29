//! Integration, negotiation matrix, orientation round-trip, and Direct-FFI tests for `nativeview-camera`.

use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};
use nativeview_camera::{
    box_camera_host_ops, clamp_controls_for_device, clamp_exposure_bias, clamp_fps,
    clamp_zoom, emit_camera_device_list_changed, emit_camera_error, emit_camera_interrupted,
    emit_camera_recording_progress, emit_camera_session_state_changed,
    emit_camera_thermal_state_changed, map_sensor_point_to_view, map_sensor_rect_to_view,
    map_view_point_to_sensor, negotiate_format, resolve_max_photo_dimensions,
    resolve_preview_transform, select_device, CameraBackend, CameraCapabilities, CameraConstraint,
    CameraConstraintKind, CameraDeviceInfo, CameraDimensions, CameraEvent, CameraFlashMode,
    CameraFormatInfo, CameraInterruptionReason, CameraLensKind, CameraMirrorMode,
    CameraPermissionState, CameraPhotoQualityPrioritization, CameraPixelFormatKind, CameraPosition,
    CameraResizeMode, CameraSessionConfig, CameraSessionState, CameraStabilizationMode,
    CameraThermalState, CameraTorchMode, CameraWhiteBalanceMode, DirectCameraClient,
    FramePixelFormat, MemoryCameraBackend, NormalizedRect, PhotoCaptureFormat, PhotoCaptureOptions,
    RecordingOptions, ResolvedPreviewTransform, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_host_services::ServiceError;

fn fmt(
    id: u32,
    photo: (u32, u32),
    video: (u32, u32),
    fps: (f32, f32),
    pf: CameraPixelFormatKind,
) -> CameraFormatInfo {
    CameraFormatInfo {
        format_id: id,
        photo_width: photo.0,
        photo_height: photo.1,
        supported_photo_dimensions: vec![CameraDimensions {
            width: photo.0,
            height: photo.1,
        }],
        video_width: video.0,
        video_height: video.1,
        min_fps: fps.0,
        max_fps: fps.1,
        supports_video_hdr: false,
        supports_photo_hdr: false,
        supports_low_light_boost: false,
        pixel_format: pf,
        supported_stabilization: vec![CameraStabilizationMode::Off],
    }
}

fn c_video(w: u32, h: u32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::VideoResolution,
        target_width: w,
        target_height: h,
        target_fps: 0.0,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_photo(w: u32, h: u32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::PhotoResolution,
        target_width: w,
        target_height: h,
        target_fps: 0.0,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_fps(fps: f32) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::Fps,
        target_width: 0,
        target_height: 0,
        target_fps: fps,
        target_bool: false,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_bool(kind: CameraConstraintKind, v: bool) -> CameraConstraint {
    CameraConstraint {
        kind,
        target_width: 0,
        target_height: 0,
        target_fps: 0.0,
        target_bool: v,
        stabilization: CameraStabilizationMode::Off,
    }
}

fn c_stab(mode: CameraStabilizationMode) -> CameraConstraint {
    CameraConstraint {
        kind: CameraConstraintKind::Stabilization,
        target_width: 0,
        target_height: 0,
        target_fps: 0.0,
        target_bool: false,
        stabilization: mode,
    }
}


fn call_async<T: Send + 'static>(
    invoke: impl FnOnce(Box<dyn FnOnce(Result<T, NvModStatus>) + Send>) -> Option<u64>,
) -> Result<T, NvModStatus> {
    let slot: Arc<Mutex<Option<Result<T, NvModStatus>>>> = Arc::new(Mutex::new(None));
    let slot_c = Arc::clone(&slot);
    let _ = invoke(Box::new(move |res| {
        *slot_c.lock().expect("async callback mutex") = Some(res);
    }));
    slot.lock()
        .expect("async result mutex")
        .take()
        .expect("inline DirectCameraClient async callback must complete")
}


fn make_qr_nv12_frame(payload: &str, source_id: u32, frame_seq: u64) -> nativeview_camera::FrameLease {
    use nativeview_camera::{
        CpuFrameDesc, FrameColorRange, FrameColorSpace, FrameLease, FrameSourceId, FrameTransfer,
        NvFramePlane,
        NV_VIDEO_FRAME_MAX_PLANES,
    };
    let qr = qrcodegen::QrCode::encode_text(payload, qrcodegen::QrCodeEcc::Medium)
        .expect("encode test QR payload");
    let modules = qr.size() as usize;
    let quiet = 4usize;
    let scale = 4usize;
    let dim = (modules + quiet * 2) * scale;
    let mut y_plane = vec![255u8; dim * dim];
    for my in 0..modules {
        for mx in 0..modules {
            if qr.get_module(mx as i32, my as i32) {
                for dy in 0..scale {
                    let row = ((my + quiet) * scale + dy) * dim + (mx + quiet) * scale;
                    y_plane[row..row + scale].fill(0u8);
                }
            }
        }
    }
    let y_len = dim * dim;
    let uv_len = dim * dim.div_ceil(2);
    let mut nv12_buf = vec![128u8; y_len + uv_len];
    nv12_buf[..y_len].copy_from_slice(&y_plane);
    let mut nv12_planes = [NvFramePlane::default(); NV_VIDEO_FRAME_MAX_PLANES];
    nv12_planes[0] = NvFramePlane { offset: 0, stride_bytes: dim as u32, pixel_stride: 1, _pad: 0 };
    nv12_planes[1] = NvFramePlane { offset: y_len as u32, stride_bytes: dim as u32, pixel_stride: 2, _pad: 0 };
    FrameLease::from_cpu_buffer(
        CpuFrameDesc {
            width: dim as u32,
            height: dim as u32,
            pixel_format: FramePixelFormat::Nv12,
            color_space: FrameColorSpace::Rec709,
            color_range: FrameColorRange::Full,
            transfer: FrameTransfer::Srgb,
            timestamp_ns: frame_seq,
            rotation_deg: 0,
            mirrored: false,
            source_id: FrameSourceId(source_id),
            frame_seq,
            planes: nv12_planes,
        },
        nv12_buf.into_boxed_slice(),
    )
    .expect("valid test NV12 cpu frame")
}

pub(crate) struct BarcodeGateInner {
    pub(crate) values: Vec<String>,
    pub(crate) entered_first: bool,
    pub(crate) release_first: bool,
}

pub(crate) struct BarcodeGateSink {
    pub(crate) inner: Mutex<BarcodeGateInner>,
    pub(crate) cv: std::sync::Condvar,
    pub(crate) block_first: std::sync::atomic::AtomicBool,
    pub(crate) clear_reentrantly: std::sync::atomic::AtomicBool,
    pub(crate) native_slot: Mutex<Option<nativeview_camera::NativeCamera>>,
}

impl BarcodeGateSink {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(BarcodeGateInner {
                values: Vec::new(),
                entered_first: false,
                release_first: false,
            }),
            cv: std::sync::Condvar::new(),
            block_first: std::sync::atomic::AtomicBool::new(false),
            clear_reentrantly: std::sync::atomic::AtomicBool::new(false),
            native_slot: Mutex::new(None),
        })
    }

    pub(crate) fn as_sink(self: &Arc<Self>) -> NvDirectEventSink {
        unsafe extern "C" fn emit(
            ctx: *mut std::ffi::c_void,
            _target: SurfaceToken,
            service_id: HostServiceId,
            event_id: u32,
            _flags: u32,
            ptr: *const u8,
            len: usize,
        ) -> i32 {
            use std::sync::atomic::Ordering;
            // SAFETY: `ctx` points to the live `Arc<BarcodeGateSink>` kept alive for the test.
            let state = unsafe { &*(ctx as *const BarcodeGateSink) };
            if service_id == NV_MOD_CAMERA_SERVICE_ID
                && event_id == nativeview_camera::EVENT_BARCODE_DETECTED
            {
                let bytes = if ptr.is_null() || len == 0 {
                    &[][..]
                } else {
                    // SAFETY: `ptr..ptr+len` is valid for this synchronous direct-event callback.
                    unsafe { std::slice::from_raw_parts(ptr, len) }
                };
                if let Some(CameraEvent::BarcodeDetected(b)) =
                    CameraEvent::read_direct(event_id, bytes)
                {
                    let mut g = state.inner.lock().unwrap_or_else(|e| e.into_inner());
                    g.values.push(b.value);
                    state.cv.notify_all();
                    if state.block_first.swap(false, Ordering::AcqRel) {
                        g.entered_first = true;
                        state.cv.notify_all();
                        while !g.release_first {
                            g = state.cv.wait(g).unwrap_or_else(|e| e.into_inner());
                        }
                    }
                    drop(g);
                    if state.clear_reentrantly.swap(false, Ordering::AcqRel)
                        && let Some(cam) = state
                            .native_slot
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .clone()
                    {
                        cam.set_event_sink(None);
                    }
                }
            }
            NvModStatus::Ok.as_i32()
        }
        NvDirectEventSink {
            sink_ctx: Arc::as_ptr(self) as *mut std::ffi::c_void,
            emit_fn: Some(emit),
        }
    }
}

mod capture_and_effects;
mod direct_and_session;
mod negotiation_and_orientation;
