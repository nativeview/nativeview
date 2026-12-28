//! Live macOS end-to-end verification of `NativeViewCameraAppleCore` (`nativeview-camera`) + `CameraFrameHub` +
//! `CameraSkiaSystem` + real `skia-metal` Ganesh rendering + Direct-FFI `NvModCameraHostOps`
//! round-trips + `AVAssetWriter` pause/resume MP4 recording & cancel cleanup.

use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::{
    ColorRgba, DirectHostRegistry, HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId,
    SurfaceToken, NV_DIRECT_OPS_FLAG_SURFACE_SCOPED,
};
use nativeview_backend_skia::{
    CpuSkiaSurface, GpuBackendKind, GpuContextLossReason, GpuSurface, GpuSurfaceBackend,
    GpuSurfaceConfig, PixelBuffer, SkiaBackend,
};
use nativeview_camera::{
    decode_camera_session_state_changed, AppleCameraRecorder, CameraFrameProcessor,
    CameraMirrorMode, CameraOrientationLock, CameraPreviewTable, CameraResizeMode,
    CameraSessionState, CameraTorchMode, CameraWhiteBalanceMode, DirectCameraClient, FrameLease,
    NativeCamera, EVENT_SESSION_STATE_CHANGED, NV_MOD_CAMERA_SERVICE_ID,
};
use nativeview_camera_skia::{register_camera_skia, CameraFrameHub};
use nativeview_engine::{StoreBackend, Viewport};
use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
use nativeview_tables::tables::{Layout, Position, Visual};

const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");

const QUAD_TL: (u8, u8, u8) = (230, 35, 35);
const QUAD_TR: (u8, u8, u8) = (35, 215, 45);
const QUAD_BL: (u8, u8, u8) = (35, 65, 230);
const QUAD_BR: (u8, u8, u8) = (240, 240, 240);

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: *const c_void,
        keys: *const *const c_void,
        values: *const *const c_void,
        num_values: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> *mut c_void;
    fn CFGetRetainCount(cf: *const c_void) -> isize;
    fn CFRelease(cf: *const c_void);
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferIOSurfacePropertiesKey: *const c_void;
    static kCVPixelBufferMetalCompatibilityKey: *const c_void;
    fn CVPixelBufferCreate(
        allocator: *const c_void,
        width: usize,
        height: usize,
        pixel_format_type: u32,
        pixel_buffer_attributes: *const c_void,
        pixel_buffer_out: *mut *mut c_void,
    ) -> i32;
    fn CVPixelBufferLockBaseAddress(pixel_buffer: *mut c_void, lock_flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(pixel_buffer: *mut c_void, unlock_flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(pixel_buffer: *mut c_void) -> *mut u8;
    fn CVPixelBufferGetBytesPerRow(pixel_buffer: *mut c_void) -> usize;
    fn CVPixelBufferGetBaseAddressOfPlane(pixel_buffer: *mut c_void, plane: usize) -> *mut u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(pixel_buffer: *mut c_void, plane: usize) -> usize;
}

fn quadrant_rgb(x: u32, y: u32, w: u32, h: u32) -> (u8, u8, u8) {
    match (x < w / 2, y < h / 2) {
        (true, true) => QUAD_TL,
        (false, true) => QUAD_TR,
        (true, false) => QUAD_BL,
        (false, false) => QUAD_BR,
    }
}

fn rgb_to_rec601_full_yuv(r: u8, g: u8, b: u8) -> (u8, u8, u8) {
    let (rf, gf, bf) = (f32::from(r), f32::from(g), f32::from(b));
    let y = (0.299 * rf + 0.587 * gf + 0.114 * bf).round().clamp(0.0, 255.0) as u8;
    let cb = (128.0 - 0.168_736 * rf - 0.331_264 * gf + 0.5 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    let cr = (128.0 + 0.5 * rf - 0.418_688 * gf - 0.081_312 * bf)
        .round()
        .clamp(0.0, 255.0) as u8;
    (y, cb, cr)
}

fn assert_rgb_close(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: u8, label: &str) {
    let dr = actual.0.abs_diff(expected.0);
    let dg = actual.1.abs_diff(expected.1);
    let db = actual.2.abs_diff(expected.2);
    assert!(
        dr <= tol && dg <= tol && db <= tol,
        "{label}: actual={actual:?} expected={expected:?} (tol={tol})"
    );
}

fn create_quadrant_cv_pixel_buffer(width: u32, height: u32, cv_fmt: u32) -> *mut c_void {
    // SAFETY: CoreFoundation & CoreVideo FFI creating a Metal-compatible IOSurface CVPixelBuffer.
    unsafe {
        let empty_dict = CFDictionaryCreate(
            ptr::null(),
            ptr::null(),
            ptr::null(),
            0,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let keys = [
            kCVPixelBufferIOSurfacePropertiesKey,
            kCVPixelBufferMetalCompatibilityKey,
        ];
        let vals = [empty_dict.cast_const(), kCFBooleanTrue];
        let attrs = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            2,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let mut pb = ptr::null_mut();
        let status = CVPixelBufferCreate(
            ptr::null(),
            width as usize,
            height as usize,
            cv_fmt,
            attrs.cast_const(),
            &mut pb,
        );
        CFRelease(attrs.cast());
        CFRelease(empty_dict.cast());
        assert_eq!(status, 0, "CVPixelBufferCreate failed");
        assert!(!pb.is_null());

        assert_eq!(CVPixelBufferLockBaseAddress(pb, 0), 0);
        if cv_fmt == PIX_FMT_32_BGRA {
            let base = CVPixelBufferGetBaseAddress(pb);
            let stride = CVPixelBufferGetBytesPerRow(pb);
            for y in 0..height as usize {
                let row = std::slice::from_raw_parts_mut(base.add(y * stride), stride);
                for x in 0..width as usize {
                    let (r, g, b) = quadrant_rgb(x as u32, y as u32, width, height);
                    let px = x * 4;
                    row[px] = b;
                    row[px + 1] = g;
                    row[px + 2] = r;
                    row[px + 3] = 255;
                }
            }
        } else {
            let y_base = CVPixelBufferGetBaseAddressOfPlane(pb, 0);
            let y_stride = CVPixelBufferGetBytesPerRowOfPlane(pb, 0);
            let uv_base = CVPixelBufferGetBaseAddressOfPlane(pb, 1);
            let uv_stride = CVPixelBufferGetBytesPerRowOfPlane(pb, 1);
            for y in 0..height as usize {
                let row = std::slice::from_raw_parts_mut(y_base.add(y * y_stride), y_stride);
                for (x, slot) in row.iter_mut().enumerate().take(width as usize) {
                    let (r, g, b) = quadrant_rgb(x as u32, y as u32, width, height);
                    let (luma, _, _) = rgb_to_rec601_full_yuv(r, g, b);
                    *slot = luma;
                }
            }
            for cy in 0..(height as usize / 2) {
                let row = std::slice::from_raw_parts_mut(uv_base.add(cy * uv_stride), uv_stride);
                for cx in 0..(width as usize / 2) {
                    let (r, g, b) = quadrant_rgb((cx * 2) as u32, (cy * 2) as u32, width, height);
                    let (_, cb, cr) = rgb_to_rec601_full_yuv(r, g, b);
                    row[cx * 2] = cb;
                    row[cx * 2 + 1] = cr;
                }
            }
        }
        assert_eq!(CVPixelBufferUnlockBaseAddress(pb, 0), 0);
        pb
    }
}

fn build_scene(session_id: u32) -> (NodeStore, SkiaBackend, Arc<CameraFrameHub>) {
    let mut store = NodeStore::new();
    let mut backend = SkiaBackend::new();
    let hub = Arc::new(CameraFrameHub::new());
    let _handle = register_camera_skia(backend.table_registry_mut(), Arc::clone(&hub));

    let mut tx = store.tx();
    let preview = tx.create();
    let badge = tx.create();
    tx.set_children(NodeId::ROOT, &[preview, badge]);
    tx.edit::<Layout>(NodeId::ROOT)
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Layout>(preview)
        .position(Position::Absolute)
        .inset_left(Length::points(0.0))
        .inset_top(Length::points(0.0))
        .width(Length::points(160.0))
        .height(Length::points(160.0));
    tx.edit::<Visual>(preview).border_radius(24.0);
    tx.edit::<CameraPreviewTable>(preview)
        .session_id(nativeview_camera::CameraSessionId(session_id))
        .fit(CameraResizeMode::Fill)
        .mirror(CameraMirrorMode::Auto)
        .orientation_lock(CameraOrientationLock::Auto);

    tx.edit::<Layout>(badge)
        .position(Position::Absolute)
        .inset_left(Length::points(100.0))
        .inset_top(Length::points(100.0))
        .width(Length::points(40.0))
        .height(Length::points(40.0));
    tx.edit::<Visual>(badge).background(Rgba::new(0, 120, 200, 128));

    let mut changes = ChangeSet::default();
    tx.commit_into(&mut changes);
    backend.set_viewport(
        SurfaceId::ROOT,
        Viewport {
            width: 160.0,
            height: 160.0,
            scale_factor: 1.0,
        },
    );
    backend.commit(&store, &changes).expect("commit");
    (store, backend, hub)
}

fn new_metal_surface() -> GpuSurface {
    let s = GpuSurface::new(GpuSurfaceConfig {
        width: 160,
        height: 160,
        scale_factor: 1.0,
        preferred_backend: GpuBackendKind::Metal,
        allow_cpu_fallback: false,
        ..Default::default()
    })
    .expect("live Metal GpuSurface");
    assert_eq!(s.kind(), GpuBackendKind::Metal);
    s
}

#[test]
fn apple_core_zero_copy_cvpixelbuffer_metal_preview_and_exact_refcount_teardown() {
    let clear = ColorRgba::rgb(12, 16, 24);
    let (store, backend, hub) = build_scene(5);
    let (scene, registry) = backend.scene_paint_parts();

    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    hub.bind_waker(Some(Arc::new(move || {
        wakes_cb.fetch_add(1, Ordering::Relaxed);
    })));

    let native_camera = NativeCamera::new();
    let hub_cb = Arc::clone(&hub);
    native_camera.set_frame_handler(Some(Arc::new(move |session_id, lease| {
        let _ = hub_cb.publish_session(session_id, lease);
    })));

    for (cv_fmt, label) in [
        (PIX_FMT_420F, "AppleCore NV12"),
        (PIX_FMT_32_BGRA, "AppleCore BGRA8"),
    ] {
        let pb = create_quadrant_cv_pixel_buffer(160, 160, cv_fmt);
        // SAFETY: `pb` is a freshly created live `CVPixelBufferRef` with retain count 1.
        assert_eq!(unsafe { CFGetRetainCount(pb.cast()) }, 1, "{label} initial retain count");

        let wakes_before = wakes.load(Ordering::Relaxed);
        // SAFETY: `pb` is a live `CVPixelBufferRef`.
        let rc = unsafe {
            native_camera
                .apple_core()
                .emit_cv_pixel_buffer(5, pb, 16_666_667, 0, false)
        };
        assert_eq!(rc, NvModStatus::Ok, "{label} emit_cv_pixel_buffer");
        assert!(
            wakes.load(Ordering::Relaxed) > wakes_before,
            "{label} FrameWaker must fire on frame publish"
        );
        // SAFETY: `pb` is a live `CVPixelBufferRef`; `CameraFrameHub` holds one retain.
        let hub_refs = unsafe { CFGetRetainCount(pb.cast()) };
        assert_eq!(hub_refs, 2, "{label} hub-held retain count");

        let mut gpu = new_metal_surface();
        let mut cpu = CpuSkiaSurface::new(160, 160).expect("cpu surface");
        gpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
            .expect("Metal render");
        cpu.render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
            .expect("CPU render");

        let mut gpu_buf = PixelBuffer::new(160, 160);
        let mut cpu_buf = PixelBuffer::new(160, 160);
        gpu.copy_to_pixel_buffer(&mut gpu_buf).expect("Metal readback");
        cpu.copy_to_pixel_buffer(&mut cpu_buf).expect("CPU readback");

        assert_rgb_close(gpu_buf.get_rgb(40, 40).expect("TL"), QUAD_TL, 4, &format!("{label} TL"));
        assert_rgb_close(gpu_buf.get_rgb(120, 40).expect("TR"), QUAD_TR, 4, &format!("{label} TR"));
        assert_rgb_close(gpu_buf.get_rgb(40, 120).expect("BL"), QUAD_BL, 4, &format!("{label} BL"));
        assert_rgb_close(gpu_buf.get_rgb(150, 150).expect("BR"), QUAD_BR, 4, &format!("{label} BR"));
        assert_eq!(gpu_buf.get_rgb(2, 2), Some((12, 16, 24)), "{label} rounded corner");
        assert_rgb_close(
            gpu_buf.get_rgb(120, 120).expect("badge"),
            (120, 180, 220),
            6,
            &format!("{label} translucent badge"),
        );

        for (x, y) in [(2, 2), (40, 40), (120, 40), (40, 120), (120, 120), (150, 150)] {
            assert_rgb_close(
                gpu_buf.get_rgb(x, y).expect("gpu"),
                cpu_buf.get_rgb(x, y).expect("cpu"),
                4,
                &format!("{label} CPU↔Metal parity ({x},{y})"),
            );
        }

        // Verify GPU context loss releases cached Metal textures and recovers identically.
        let baseline = gpu_buf.pixels().to_vec();
        gpu.evict_and_abandon_for_loss(GpuContextLossReason::DeviceRemoved);
        assert!(gpu.is_context_lost());
        drop(gpu);
        // SAFETY: `pb` is still held by caller and `hub`.
        let post_gpu_refs = unsafe { CFGetRetainCount(pb.cast()) };
        assert_eq!(
            post_gpu_refs,
            2,
            "{label} GPU teardown must leave only caller + hub refs"
        );

        let mut recovered = new_metal_surface();
        recovered
            .render_scene_cached_with_plugins(scene, 1.0, clear, Some((&store, registry)))
            .expect("recovered Metal render");
        let mut rec_buf = PixelBuffer::new(160, 160);
        recovered.copy_to_pixel_buffer(&mut rec_buf).expect("recovered readback");
        assert_eq!(rec_buf.pixels(), baseline.as_slice(), "{label} post-recovery pixels");

        drop(recovered);
        hub.clear();
        // SAFETY: `pb` is still held by caller (`CVPixelBufferCreate`).
        let final_refs = unsafe { CFGetRetainCount(pb.cast()) };
        assert_eq!(
            final_refs,
            1,
            "{label} zero leaked CVPixelBuffer references after GPU + hub teardown"
        );
        // SAFETY: Paired with `CVPixelBufferCreate`.
        unsafe { CFRelease(pb.cast()) };
    }
}

#[test]
fn apple_core_direct_host_ops_round_trip_without_wrappers() {
    let camera = NativeCamera::new();
    let owned_ops = camera.to_owned_host_ops();
    let client = DirectCameraClient::from_owned_ops(&owned_ops, SurfaceToken::NULL)
        .expect("DirectCameraClient from AppleCameraCore ops");

    let caps = client.capabilities().expect("capabilities");
    assert_eq!(caps.supports_photo, caps.has_camera);
    assert_eq!(caps.supports_video_recording, caps.has_camera);
    assert_eq!(caps.max_concurrent_sessions >= 1, caps.has_camera);

    let _perm = client.check_permission(false).expect("check_permission");

    let devices = client.list_devices().expect("list_devices");
    for dev in &devices {
        let formats = client.list_formats(&dev.id).expect("list_formats for real device");
        assert!(!formats.is_empty(), "real AVFoundation device {} must expose at least one format", dev.id);
    }

    assert_eq!(
        client.list_formats("nonexistent-device-404"),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(client.set_zoom(999_999, 2.0), Err(NvModStatus::NotFound));
    assert_eq!(
        client.set_torch(999_999, CameraTorchMode::On),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(client.focus_point(999_999, 1.5, 0.5), Err(NvModStatus::InvalidArg));
    assert_eq!(client.focus_point(999_999, 0.5, 0.5), Err(NvModStatus::NotFound));
    assert_eq!(client.set_exposure_bias(999_999, 0.5), Err(NvModStatus::NotFound));
    assert_eq!(client.ramp_zoom(999_999, 2.0, 1.5), Err(NvModStatus::NotFound));
    assert_eq!(client.ramp_zoom(999_999, 0.0, 1.5), Err(NvModStatus::InvalidArg));
    assert_eq!(client.cancel_zoom_ramp(999_999), Err(NvModStatus::NotFound));
    assert_eq!(
        client.set_manual_exposure(999_999, 200.0, 10_000_000),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        client.set_manual_exposure(999_999, 0.0, 10_000_000),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_white_balance(999_999, CameraWhiteBalanceMode::Auto, 5500.0, 0.0),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(
        client.set_white_balance(999_999, CameraWhiteBalanceMode::Manual, -1.0, 0.0),
        Err(NvModStatus::InvalidArg)
    );
    assert_eq!(
        client.set_3a_lock(999_999, true, true, false),
        Err(NvModStatus::NotFound)
    );
    assert_eq!(client.pause_recording(999_999), Err(NvModStatus::NotFound));
    assert_eq!(client.resume_recording(999_999), Err(NvModStatus::NotFound));
    assert_eq!(client.close_session(999_999), Err(NvModStatus::NotFound));

    // Verify AppleCameraRecorder checked volume free-space query & NativeCamera FrameProcessor wiring.
    let avail = AppleCameraRecorder::volume_available_bytes(
        std::env::temp_dir().to_str().expect("utf8 temp dir"),
    )
    .expect("temp volume query must succeed");
    assert!(avail > 1024 * 1024, "temp volume must report available bytes");
    assert_eq!(AppleCameraRecorder::volume_available_bytes(""), None);
    assert!(
        AppleCameraRecorder::volume_available_bytes("relative_probe_out.mp4").is_some(),
        "bare relative filename must probe current working directory volume"
    );

    struct CountingProc(Arc<AtomicUsize>);
    impl CameraFrameProcessor for CountingProc {
        fn on_frame(&self, _frame: &FrameLease) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let seen = Arc::new(AtomicUsize::new(0));
    camera.set_frame_processor(Some(Arc::new(CountingProc(Arc::clone(&seen)))));
    let pb = create_quadrant_cv_pixel_buffer(64, 64, PIX_FMT_420F);
    // SAFETY: `pb` is a live `CVPixelBufferRef`.
    let rc = unsafe { camera.apple_core().emit_cv_pixel_buffer(7, pb, 1_000_000, 0, false) };
    assert_eq!(rc, NvModStatus::Ok);
    assert_eq!(seen.load(Ordering::Relaxed), 1);
    assert_eq!(camera.processed_frames(), 1);
    assert_eq!(camera.in_flight_frames(), 0);
    camera.set_frame_processor(None);
    // SAFETY: Paired with `CVPixelBufferCreate`.
    unsafe { CFRelease(pb.cast()) };
}

#[test]
fn apple_core_avassetwriter_pause_resume_pts_offset_and_cancel_cleanup() {
    let tmp = std::env::temp_dir().join(format!("nv-cam-rs-rec-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");
    let out_path = tmp.join("pause_resume.mp4");
    let cancel_path = tmp.join("cancelled.mp4");

    let pb = create_quadrant_cv_pixel_buffer(320, 240, PIX_FMT_420F);
    let rec = AppleCameraRecorder::start(
        out_path.to_str().expect("utf8 path"),
        320,
        240,
        1_500_000,
        false,
    )
    .expect("recorder start");

    let step_ns: i64 = 33_333_333;
    let mut pts_ns: i64 = 0;
    for _ in 0..10 {
        // SAFETY: `pb` is a live `CVPixelBufferRef`.
        unsafe { rec.append_video_pixel_buffer(pb, pts_ns) }.expect("append pre-pause");
        pts_ns += step_ns;
    }
    rec.pause().expect("pause");
    pts_ns += 500_000_000; // 500 ms pause gap excluded from output PTS
    rec.resume().expect("resume");
    for _ in 0..10 {
        // SAFETY: `pb` is a live `CVPixelBufferRef`.
        unsafe { rec.append_video_pixel_buffer(pb, pts_ns) }.expect("append post-resume");
        pts_ns += step_ns;
    }

    let meta = rec.stop().expect("stop");
    assert!(out_path.exists());
    assert!(meta.bytes_written > 0);
    assert_eq!(meta.width, 320);
    assert_eq!(meta.height, 240);
    assert!(
        (500..=850).contains(&meta.duration_ms.0),
        "pause-adjusted duration_ms={} must exclude the 500ms pause gap",
        meta.duration_ms.0
    );

    // Verify cancel removes any partial output file.
    let rec2 = AppleCameraRecorder::start(
        cancel_path.to_str().expect("utf8 path"),
        320,
        240,
        1_000_000,
        false,
    )
    .expect("recorder2 start");
    for i in 0..3 {
        // SAFETY: `pb` is a live `CVPixelBufferRef`.
        unsafe { rec2.append_video_pixel_buffer(pb, i * step_ns) }.expect("append cancel");
    }
    rec2.cancel().expect("cancel");
    assert!(!cancel_path.exists(), "cancel must delete partial MP4 file");

    // SAFETY: Paired with `CVPixelBufferCreate`.
    unsafe { CFRelease(pb.cast()) };
    let _ = std::fs::remove_dir_all(&tmp);
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CapturedCameraEvent {
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    payload: Vec<u8>,
}

unsafe extern "C" fn capture_direct_event(
    ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    _flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    if ctx.is_null() {
        return NvModStatus::InvalidArg.as_i32();
    }
    // SAFETY: `ctx` is a pinned `Mutex<Vec<CapturedCameraEvent>>` live for the test.
    let log = unsafe { &*(ctx as *const Mutex<Vec<CapturedCameraEvent>>) };
    let payload = if len > 0 && !ptr.is_null() {
        // SAFETY: Valid read-only byte slice from `NativeViewCameraAppleCore`.
        unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
    } else {
        Vec::new()
    };
    log.lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(CapturedCameraEvent {
            target,
            service_id,
            event_id,
            payload,
        });
    NvModStatus::Ok.as_i32()
}

#[test]
fn apple_core_surface_scoped_teardown_and_per_surface_event_routing() {
    let events = Box::new(Mutex::new(Vec::<CapturedCameraEvent>::new()));
    let sink = NvDirectEventSink {
        sink_ctx: (&*events as *const Mutex<Vec<CapturedCameraEvent>>)
            .cast_mut()
            .cast(),
        emit_fn: Some(capture_direct_event),
    };

    let camera = NativeCamera::with_event_sink(sink);
    let owned_ops = camera.to_owned_host_ops();
    assert_eq!(owned_ops.ops().reserved, NV_DIRECT_OPS_FLAG_SURFACE_SCOPED);
    assert!(
        owned_ops.ops().on_surface_teardown.is_some(),
        "NativeViewCameraAppleCore must wire on_surface_teardown"
    );

    let surf_a = SurfaceToken::new(SurfaceId::new(101, 0), 1);
    let surf_b = SurfaceToken::new(SurfaceId::new(202, 0), 2);
    let client_a = DirectCameraClient::from_owned_ops(&owned_ops, surf_a).expect("client_a");
    let client_b = DirectCameraClient::from_owned_ops(&owned_ops, surf_b).expect("client_b");

    let sid_a = camera.apple_core().insert_headless_session(surf_a);
    let sid_b = camera.apple_core().insert_headless_session(surf_b);
    assert_ne!(sid_a, 0);
    assert_ne!(sid_b, 0);
    assert_ne!(sid_a, sid_b);

    // Cross-surface isolation: surface B cannot mutate or close surface A's session.
    assert_eq!(client_b.set_active(sid_a, true), Err(NvModStatus::NotFound));
    assert_eq!(client_b.close_session(sid_a), Err(NvModStatus::NotFound));
    assert_eq!(client_a.set_active(sid_b, true), Err(NvModStatus::NotFound));

    // Null surface teardown must be a no-op and leave both sessions alive.
    owned_ops.notify_surface_teardown(SurfaceToken::NULL);
    assert_eq!(client_a.set_active(sid_a, true), Ok(()));
    assert_eq!(client_b.set_active(sid_b, true), Ok(()));

    // Tearing down `surf_a` closes ONLY `sid_a` and leaves `sid_b` untouched.
    owned_ops.notify_surface_teardown(surf_a);
    assert_eq!(client_a.set_active(sid_a, false), Err(NvModStatus::NotFound));
    assert_eq!(client_a.close_session(sid_a), Err(NvModStatus::NotFound));
    assert_eq!(client_b.set_active(sid_b, false), Ok(()));

    // Verify global `DirectHostRegistry::notify_surface_teardown(surf_b)` tears down `sid_b`.
    let reg_status = owned_ops.register_global();
    assert_eq!(reg_status, NvModStatus::Ok);
    DirectHostRegistry::global().notify_surface_teardown(surf_b);
    owned_ops.unregister_global();
    assert_eq!(client_b.close_session(sid_b), Err(NvModStatus::NotFound));

    // Clear sink before dropping `events` so core teardown never touches freed test state.
    camera.set_event_sink(None);

    let captured = events.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let state_events: Vec<(SurfaceToken, u32, CameraSessionState)> = captured
        .iter()
        .filter(|e| {
            e.service_id == NV_MOD_CAMERA_SERVICE_ID && e.event_id == EVENT_SESSION_STATE_CHANGED
        })
        .map(|e| {
            let ev = decode_camera_session_state_changed(&e.payload).expect("decode state");
            (e.target, ev.session_id, ev.state)
        })
        .collect();

    assert!(
        state_events
            .iter()
            .all(|(target, sid, _)| (*sid == sid_a && *target == surf_a)
                || (*sid == sid_b && *target == surf_b)),
        "every per-session event must target its exact owning SurfaceToken (never NULL): {state_events:?}"
    );
    assert!(
        state_events.contains(&(surf_a, sid_a, CameraSessionState::Ready)),
        "expected Ready event routed to surf_a: {state_events:?}"
    );
    assert!(
        state_events.contains(&(surf_a, sid_a, CameraSessionState::Closed)),
        "expected Closed event routed to surf_a on teardown: {state_events:?}"
    );
    assert!(
        state_events.contains(&(surf_b, sid_b, CameraSessionState::Ready)),
        "expected Ready event routed to surf_b: {state_events:?}"
    );
    assert!(
        state_events.contains(&(surf_b, sid_b, CameraSessionState::Closed)),
        "expected Closed event routed to surf_b on teardown: {state_events:?}"
    );
}
