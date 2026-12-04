//! Focused macOS lifecycle, recorder edge-state, and `CameraFrameHub` eviction regression tests
//! for `NativeViewCameraAppleCore` + `CameraFrameHub` + `CameraSkiaSystem`.

#![cfg(target_os = "macos")]

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_backend_skia::SkiaTableSystem;
use nativeview_camera::{
    AppleCameraRecorder, DirectCameraClient, NativeCamera, RecordingOptions,
};
use nativeview_camera_skia::{camera_session_texture_id, CameraFrameHub, CameraSkiaSystem};
use nativeview_resources::external_frame::ExternalFrameSource;

const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");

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
}

fn create_nv12_pixel_buffer(width: usize, height: usize) -> *mut c_void {
    // SAFETY: CoreFoundation & CoreVideo FFI allocating a Metal-compatible NV12 CVPixelBuffer.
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
            width,
            height,
            PIX_FMT_420F,
            attrs.cast_const(),
            &mut pb,
        );
        CFRelease(attrs.cast());
        CFRelease(empty_dict.cast());
        assert_eq!(status, 0, "CVPixelBufferCreate failed");
        assert!(!pb.is_null());
        pb
    }
}

fn wait_slot<T: Send + 'static>(slot: &Arc<(Mutex<Option<T>>, Condvar)>, label: &str) -> T {
    let (lock, cvar) = &**slot;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (mut g, timeout) = cvar
        .wait_timeout_while(guard, Duration::from_secs(5), |v| v.is_none())
        .unwrap_or_else(|e| e.into_inner());
    assert!(!timeout.timed_out(), "{label}: timed out waiting for async callback");
    g.take().expect("result populated")
}

#[test]
fn stop_recording_before_first_frame_does_not_deadlock() {
    let tmp = std::env::temp_dir().join(format!("nv-cam-zero-frame-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");

    // 1. Standalone AppleCameraRecorder: start -> stop with 0 appended frames.
    let direct_path = tmp.join("direct_zero.mp4");
    let rec = AppleCameraRecorder::start(
        direct_path.to_str().expect("utf8"),
        320,
        240,
        1_000_000,
        false,
    )
    .expect("start standalone recorder");
    let meta = rec.stop().expect("stop with 0 frames must succeed cleanly");
    assert_eq!(meta.duration_ms.0, 0);
    assert_eq!(meta.bytes_written, 0);
    assert!(!direct_path.exists(), "0-frame stop must not leave an empty corrupt file");

    // 2. Through DirectCameraClient / NvModCameraHostOps on a headless session:
    // previously deadlocked (SIGILL) by calling recorder destroy inside obj.queue!
    let ops_path = tmp.join("ops_zero.mp4");
    let camera = NativeCamera::new();
    let owned_ops = camera.to_owned_host_ops();
    let surf = SurfaceToken::new(SurfaceId::new(301, 0), 1);
    let client = DirectCameraClient::from_owned_ops(&owned_ops, surf).expect("client");
    let sid = camera.apple_core().insert_headless_session(surf);
    assert_ne!(sid, 0);

    let start_slot = Arc::new((Mutex::new(None), Condvar::new()));
    let start_cb = Arc::clone(&start_slot);
    client
        .start_recording(
            sid,
            RecordingOptions {
                output_path: ops_path.to_string_lossy().into_owned(),
                enable_audio: false,
                max_duration_ms: 0,
                max_file_size_bytes: 0,
                video_bitrate_bps: 1_000_000,
            },
            Box::new(move |res| {
                let (lock, cvar) = &*start_cb;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
                cvar.notify_all();
            }),
        )
        .expect("start_recording call");
    assert_eq!(wait_slot(&start_slot, "start_recording"), Ok(()));

    let stop_slot = Arc::new((Mutex::new(None), Condvar::new()));
    let stop_cb = Arc::clone(&stop_slot);
    client
        .stop_recording(
            sid,
            Box::new(move |res| {
                let (lock, cvar) = &*stop_cb;
                *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
                cvar.notify_all();
            }),
        )
        .expect("stop_recording call");
    let recorded = wait_slot(&stop_slot, "stop_recording before first frame")
        .expect("stop_recording with 0 frames must complete without deadlock");
    assert_eq!(recorded.duration_ms, 0);
    assert_eq!(recorded.bytes_written, 0);

    assert_eq!(client.close_session(sid), Ok(()));
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn recorder_pause_before_first_frame_double_pause_resume_and_cancel_while_paused() {
    let tmp = std::env::temp_dir().join(format!("nv-cam-edge-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).expect("mkdir");

    let pb = create_nv12_pixel_buffer(320, 240);
    let out_path = tmp.join("paused_first.mp4");
    let rec = AppleCameraRecorder::start(
        out_path.to_str().expect("utf8"),
        320,
        240,
        1_000_000,
        false,
    )
    .expect("start");

    // Pause before first frame, idempotent double pause/resume, then normal recording after resume.
    assert_eq!(rec.pause(), Ok(()));
    assert_eq!(rec.pause(), Ok(()));
    // Frames appended while paused before first frame are cleanly ignored.
    // SAFETY: `pb` is a live `CVPixelBufferRef`.
    assert_eq!(unsafe { rec.append_video_pixel_buffer(pb, 0) }, Ok(()));
    assert_eq!(rec.resume(), Ok(()));
    assert_eq!(rec.resume(), Ok(()));
    // Subsequent frames start cleanly after resume.
    for i in 0..4i64 {
        assert_eq!(
            // SAFETY: `pb` is a live `CVPixelBufferRef`.
            unsafe { rec.append_video_pixel_buffer(pb, 500_000_000 + i * 33_333_333) },
            Ok(())
        );
    }
    let meta = rec.stop().expect("stop after pre-first-frame pause");
    assert_eq!(rec.pause(), Err(NvModStatus::InvalidArg));
    assert_eq!(rec.resume(), Err(NvModStatus::InvalidArg));
    assert!(out_path.exists());
    assert!(meta.bytes_written > 0);
    assert!(meta.duration_ms.0 < 400, "duration_ms={} must not include pre-start gap", meta.duration_ms.0);

    // Cancel while paused deletes the partial file cleanly.
    let cancel_path = tmp.join("cancel_paused.mp4");
    let rec2 = AppleCameraRecorder::start(
        cancel_path.to_str().expect("utf8"),
        320,
        240,
        1_000_000,
        false,
    )
    .expect("start rec2");
    // SAFETY: `pb` is a live `CVPixelBufferRef`.
    assert_eq!(unsafe { rec2.append_video_pixel_buffer(pb, 0) }, Ok(()));
    assert_eq!(rec2.pause(), Ok(()));
    assert_eq!(rec2.cancel(), Ok(()));
    assert_eq!(rec2.pause(), Err(NvModStatus::InvalidArg));
    assert_eq!(rec2.resume(), Err(NvModStatus::InvalidArg));
    assert!(!cancel_path.exists(), "cancel while paused must remove partial file");

    // SAFETY: Paired with `CVPixelBufferCreate`.
    unsafe { CFRelease(pb.cast()) };
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn session_close_evicts_frame_hub_and_skia_reset_preserves_sibling_sessions() {
    let hub = Arc::new(CameraFrameHub::new());
    let camera = NativeCamera::new();
    let owned_ops = camera.to_owned_host_ops();

    let hub_frames = Arc::clone(&hub);
    camera.set_frame_handler(Some(Arc::new(move |sid, lease| {
        let _ = hub_frames.publish_session(sid, lease);
    })));
    let hub_close = Arc::clone(&hub);
    camera.set_session_closed_handler(Some(Arc::new(move |sid| {
        let _ = hub_close.remove_session(sid);
    })));

    let surf_a = SurfaceToken::new(SurfaceId::new(401, 0), 1);
    let surf_b = SurfaceToken::new(SurfaceId::new(402, 0), 1);
    let client_a = DirectCameraClient::from_owned_ops(&owned_ops, surf_a).expect("client_a");
    let client_b = DirectCameraClient::from_owned_ops(&owned_ops, surf_b).expect("client_b");

    let sid_a = camera.apple_core().insert_headless_session(surf_a);
    let sid_b = camera.apple_core().insert_headless_session(surf_b);

    let pb_a = create_nv12_pixel_buffer(64, 64);
    let pb_b = create_nv12_pixel_buffer(64, 64);
    // SAFETY: `pb_a` is freshly created with retain count 1.
    assert_eq!(unsafe { CFGetRetainCount(pb_a.cast()) }, 1);
    // SAFETY: `pb_b` is freshly created with retain count 1.
    assert_eq!(unsafe { CFGetRetainCount(pb_b.cast()) }, 1);

    // SAFETY: Both pixel buffers are valid live `CVPixelBufferRef`s.
    unsafe {
        assert_eq!(
            camera.apple_core().emit_cv_pixel_buffer(sid_a, pb_a, 1_000, 0, false),
            NvModStatus::Ok
        );
        assert_eq!(
            camera.apple_core().emit_cv_pixel_buffer(sid_b, pb_b, 2_000, 0, false),
            NvModStatus::Ok
        );
    }
    // SAFETY: `CameraFrameHub` + `NvCameraAppleSessionObj._latestPixelBuffer` hold 2 retains on `pb_a`.
    assert_eq!(unsafe { CFGetRetainCount(pb_a.cast()) }, 3);
    // SAFETY: `CameraFrameHub` + `NvCameraAppleSessionObj._latestPixelBuffer` hold 2 retains on `pb_b`.
    assert_eq!(unsafe { CFGetRetainCount(pb_b.cast()) }, 3);

    // Resetting a window's `CameraSkiaSystem` MUST NOT wipe live frames in the shared hub!
    let sys = CameraSkiaSystem::with_hub(Arc::clone(&hub));
    sys.reset();
    assert!(hub.acquire_latest(camera_session_texture_id(sid_a)).is_some());
    assert!(hub.acquire_latest(camera_session_texture_id(sid_b)).is_some());

    // Closing `sid_a` evicts ONLY `sid_a`'s frame from `CameraFrameHub`, dropping `pb_a` back to 1
    // while keeping `sid_b`'s frame alive.
    assert_eq!(client_a.close_session(sid_a), Ok(()));
    assert!(hub.acquire_latest(camera_session_texture_id(sid_a)).is_none());
    // SAFETY: `pb_a` is held only by this test now.
    assert_eq!(unsafe { CFGetRetainCount(pb_a.cast()) }, 1);
    assert!(hub.acquire_latest(camera_session_texture_id(sid_b)).is_some());
    // SAFETY: `pb_b` is still held by `hub` + session `_latestPixelBuffer` + test.
    assert_eq!(unsafe { CFGetRetainCount(pb_b.cast()) }, 3);

    // Surface teardown on `surf_b` evicts `sid_b` as well.
    owned_ops.notify_surface_teardown(surf_b);
    assert!(hub.acquire_latest(camera_session_texture_id(sid_b)).is_none());
    assert_eq!(client_b.close_session(sid_b), Err(NvModStatus::NotFound));
    // SAFETY: `pb_b` is held only by this test now.
    assert_eq!(unsafe { CFGetRetainCount(pb_b.cast()) }, 1);

    // SAFETY: Paired with `CVPixelBufferCreate`.
    unsafe {
        CFRelease(pb_a.cast());
        CFRelease(pb_b.cast());
    }
}
