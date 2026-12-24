//! Live macOS end-to-end verification of `NativeViewCameraAppleCore` instant preview-frame capture
//! (`take_snapshot`): real `420f` NV12 & `BGRA` `CVPixelBuffer` -> `VTCreateCGImageFromCVPixelBuffer`
//! -> `ImageIO` JPEG/HEIF decoding, EXIF orientation tag, quality effect, `NOT_FOUND` before first
//! frame & after `set_active(false)`, `UNSUPPORTED` for RAW, surface isolation, and zero-leak
//! CoreVideo buffer retain counts on teardown.

use std::ffi::c_void;
use std::ptr;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use nativeview_abi::{NvModStatus, SurfaceId, SurfaceToken};
use nativeview_camera::{
    CapturedPhoto, DirectCameraClient, NativeCamera, PhotoCaptureFormat, SnapshotOptions,
    DEFAULT_SNAPSHOT_QUALITY,
};

const PIX_FMT_32_BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const PIX_FMT_420F: u32 = u32::from_be_bytes(*b"420f");

const QUAD_TL: (u8, u8, u8) = (230, 35, 35);
const QUAD_TR: (u8, u8, u8) = (35, 215, 45);
const QUAD_BL: (u8, u8, u8) = (35, 65, 230);
const QUAD_BR: (u8, u8, u8) = (240, 240, 240);

#[repr(C)]
#[derive(Default)]
struct RawApplePhotoExif {
    width: u32,
    height: u32,
    orientation_deg: u16,
    has_orientation: bool,
    iso: f32,
    exposure_duration_ns: u64,
    aperture_f_number: f32,
    focal_length_mm: f32,
}

unsafe extern "C" {
    fn nv_camera_apple_rs_extract_photo_exif(
        data_ptr: *const u8,
        data_len: usize,
        out_exif: *mut RawApplePhotoExif,
    );
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFBooleanTrue: *const c_void;
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *mut c_void;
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

#[link(name = "ImageIO", kind = "framework")]
unsafe extern "C" {
    fn CGImageSourceCreateWithData(data: *const c_void, options: *const c_void) -> *mut c_void;
    fn CGImageSourceCreateImageAtIndex(
        isrc: *const c_void,
        index: usize,
        options: *const c_void,
    ) -> *mut c_void;
}

#[repr(C)]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGColorSpaceCreateDeviceRGB() -> *mut c_void;
    fn CGColorSpaceRelease(space: *mut c_void);
    fn CGImageGetWidth(image: *const c_void) -> usize;
    fn CGImageGetHeight(image: *const c_void) -> usize;
    fn CGImageRelease(image: *mut c_void);
    fn CGBitmapContextCreate(
        data: *mut u8,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: *mut c_void,
        bitmap_info: u32,
    ) -> *mut c_void;
    fn CGContextDrawImage(ctx: *mut c_void, rect: CGRect, image: *const c_void);
    fn CGContextRelease(ctx: *mut c_void);
}

fn decode_image_rgba(bytes: &[u8]) -> (usize, usize, Vec<u8>) {
    // SAFETY: Valid CoreFoundation/ImageIO/CoreGraphics calls decoding in-memory image bytes.
    unsafe {
        let cf_data = CFDataCreate(ptr::null(), bytes.as_ptr(), bytes.len() as isize);
        assert!(!cf_data.is_null());
        let src = CGImageSourceCreateWithData(cf_data, ptr::null());
        assert!(!src.is_null(), "CGImageSourceCreateWithData failed");
        let img = CGImageSourceCreateImageAtIndex(src, 0, ptr::null());
        assert!(!img.is_null(), "CGImageSourceCreateImageAtIndex failed");
        let w = CGImageGetWidth(img);
        let h = CGImageGetHeight(img);
        let mut rgba = vec![0u8; w * h * 4];
        let cs = CGColorSpaceCreateDeviceRGB();
        // kCGImageAlphaPremultipliedLast (1) | kCGBitmapByteOrder32Big (4 << 12)
        let ctx = CGBitmapContextCreate(rgba.as_mut_ptr(), w, h, 8, w * 4, cs, 1u32 | (4u32 << 12));
        assert!(!ctx.is_null());
        CGContextDrawImage(
            ctx,
            CGRect {
                x: 0.0,
                y: 0.0,
                w: w as f64,
                h: h as f64,
            },
            img,
        );
        CGContextRelease(ctx);
        CGColorSpaceRelease(cs);
        CGImageRelease(img);
        CFRelease(src);
        CFRelease(cf_data);
        (w, h, rgba)
    }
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

fn create_quadrant_pb(width: u32, height: u32, cv_fmt: u32) -> *mut c_void {
    // SAFETY: CoreFoundation & CoreVideo FFI creating a valid IOSurface-backed CVPixelBuffer.
    unsafe {
        let empty = CFDictionaryCreate(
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
        let vals = [empty.cast_const(), kCFBooleanTrue];
        let attrs = CFDictionaryCreate(
            ptr::null(),
            keys.as_ptr(),
            vals.as_ptr(),
            2,
            &raw const kCFTypeDictionaryKeyCallBacks,
            &raw const kCFTypeDictionaryValueCallBacks,
        );
        let mut pb = ptr::null_mut();
        let st = CVPixelBufferCreate(
            ptr::null(),
            width as usize,
            height as usize,
            cv_fmt,
            attrs.cast_const(),
            &mut pb,
        );
        CFRelease(attrs.cast());
        CFRelease(empty.cast());
        assert_eq!(st, 0, "CVPixelBufferCreate failed");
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
                    *slot = rgb_to_rec601_full_yuv(r, g, b).0;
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

fn run_snapshot_sync(
    client: &DirectCameraClient,
    sid: u32,
    opts: SnapshotOptions,
) -> Result<CapturedPhoto, NvModStatus> {
    let pair = Arc::new((Mutex::new(None::<Result<CapturedPhoto, NvModStatus>>), Condvar::new()));
    let pair_cb = Arc::clone(&pair);
    let _ = client.take_snapshot(
        sid,
        opts,
        Box::new(move |res| {
            let (lock, cv) = &*pair_cb;
            *lock.lock().unwrap_or_else(|e| e.into_inner()) = Some(res);
            cv.notify_all();
        }),
    );
    let (lock, cv) = &*pair;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    let (g, _) = cv
        .wait_timeout_while(guard, Duration::from_secs(5), |slot| slot.is_none())
        .unwrap_or_else(|e| e.into_inner());
    guard = g;
    guard.take().expect("take_snapshot must complete within 5s")
}

/// What the JPEG encoders of macOS may change in a flat color; without hardware it is up to 27.
const JPEG_TOLERANCE: u8 = 32;

fn assert_rgb_close(actual: (u8, u8, u8), expected: (u8, u8, u8), tol: u8, label: &str) {
    assert!(
        actual.0.abs_diff(expected.0) <= tol
            && actual.1.abs_diff(expected.1) <= tol
            && actual.2.abs_diff(expected.2) <= tol,
        "{label}: actual={actual:?} expected={expected:?} (tol={tol})"
    );
}

#[test]
fn apple_core_take_snapshot_end_to_end_jpeg_heif_quality_orientation_and_pool_cleanup() {
    let cam = NativeCamera::new();
    let owned_ops = cam.to_owned_host_ops();

    let surf_a = SurfaceToken::new(SurfaceId::new(101, 0), 1);
    let surf_b = SurfaceToken::new(SurfaceId::new(202, 0), 1);
    let client_a = DirectCameraClient::from_owned_ops(&owned_ops, surf_a).expect("client_a");
    let client_b = DirectCameraClient::from_owned_ops(&owned_ops, surf_b).expect("client_b");

    let core = cam.apple_core();
    let sid = core.insert_headless_session(surf_a);
    assert_ne!(sid, 0);

    // 1. Before any preview frame arrives -> immediate NOT_FOUND (zero stall).
    let res_empty = run_snapshot_sync(
        &client_a,
        sid,
        SnapshotOptions {
            quality: 0,
            output_path: None,
            format: PhotoCaptureFormat::Jpeg,
        },
    );
    assert_eq!(res_empty, Err(NvModStatus::NotFound));

    // 2. RAW / ProRAW / RAW+JPEG are rejected with UNSUPPORTED.
    for fmt in [
        PhotoCaptureFormat::RawDng,
        PhotoCaptureFormat::AppleProRaw,
        PhotoCaptureFormat::RawPlusJpeg,
    ] {
        let err = run_snapshot_sync(
            &client_a,
            sid,
            SnapshotOptions {
                quality: DEFAULT_SNAPSHOT_QUALITY,
                output_path: None,
                format: fmt,
            },
        )
        .unwrap_err();
        assert_eq!(err, NvModStatus::Unsupported, "must reject {fmt:?}");
    }

    // 3. Emit real 420f NV12 64x64 4-quadrant CVPixelBuffer with rotation 90° & mirrored = true.
    let pb_nv12 = create_quadrant_pb(64, 64, PIX_FMT_420F);
    // SAFETY: `pb_nv12` is a valid CVPixelBuffer with retain count 1.
    assert_eq!(unsafe { CFGetRetainCount(pb_nv12) }, 1);
    assert_eq!(
        // SAFETY: `pb_nv12` is valid for the duration of this call.
        unsafe { core.emit_cv_pixel_buffer(sid, pb_nv12, 42_000_000, 90, true) },
        NvModStatus::Ok
    );
    // Session holds exactly 1 latest-frame retain count (no frame callback attached).
    // SAFETY: `pb_nv12` is still alive.
    assert_eq!(unsafe { CFGetRetainCount(pb_nv12) }, 2);

    // 4. Foreign surface token cannot snapshot surface A's session.
    assert_eq!(
        run_snapshot_sync(
            &client_b,
            sid,
            SnapshotOptions {
                quality: 85,
                output_path: None,
                format: PhotoCaptureFormat::Jpeg,
            },
        ),
        Err(NvModStatus::NotFound)
    );

    // 5. High-quality JPEG (q=95) vs low-quality JPEG (q=15) + decoded pixel & EXIF verification.
    let tmp = std::env::temp_dir().join(format!("nv-cam-snap-e2e-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let q_hi_path = tmp.join("snap_hi.jpg");
    let q_lo_path = tmp.join("snap_lo.jpg");
    let heif_path = tmp.join("snap.heic");

    let snap_hi = run_snapshot_sync(
        &client_a,
        sid,
        SnapshotOptions {
            quality: 95,
            output_path: Some(q_hi_path.to_string_lossy().into_owned()),
            format: PhotoCaptureFormat::Jpeg,
        },
    )
    .expect("q=95 JPEG snapshot must succeed");
    assert_eq!(snap_hi.width, 64);
    assert_eq!(snap_hi.height, 64);
    assert_eq!(snap_hi.orientation_deg, 90);
    assert!(snap_hi.is_mirrored);
    assert_eq!(snap_hi.timestamp_ns, 42_000_000);
    assert!(snap_hi.raw_file_path.is_none());
    assert_eq!(snap_hi.iso, 0.0);
    assert_eq!(snap_hi.exposure_duration_ns, 0);
    assert_eq!(snap_hi.aperture_f_number, 0.0);
    assert_eq!(snap_hi.focal_length_mm, 0.0);

    let hi_bytes = std::fs::read(&q_hi_path).expect("read q=95 jpeg");
    assert_eq!(&hi_bytes[..2], &[0xFF, 0xD8], "must have JPEG SOI header");
    let mut exif = RawApplePhotoExif::default();
    // SAFETY: `hi_bytes` is valid and `exif` is writable.
    unsafe { nv_camera_apple_rs_extract_photo_exif(hi_bytes.as_ptr(), hi_bytes.len(), &mut exif) };
    assert_eq!(exif.width, 64);
    assert_eq!(exif.height, 64);
    assert!(exif.has_orientation);
    assert_eq!(exif.orientation_deg, 90, "EXIF orientation tag must encode 90 deg");
    assert_eq!(exif.iso, 0.0, "snapshot must carry zero EXIF exposure metadata");

    let (dw, dh, rgba) = decode_image_rgba(&hi_bytes);
    assert_eq!((dw, dh), (64, 64));
    let sample = |x: usize, y: usize| -> (u8, u8, u8) {
        let i = (y * 64 + x) * 4;
        (rgba[i], rgba[i + 1], rgba[i + 2])
    };
    assert_rgb_close(sample(16, 16), QUAD_TL, JPEG_TOLERANCE, "JPEG TL quadrant");
    assert_rgb_close(sample(48, 16), QUAD_TR, JPEG_TOLERANCE, "JPEG TR quadrant");
    assert_rgb_close(sample(16, 48), QUAD_BL, JPEG_TOLERANCE, "JPEG BL quadrant");
    assert_rgb_close(sample(48, 48), QUAD_BR, JPEG_TOLERANCE, "JPEG BR quadrant");

    let snap_lo = run_snapshot_sync(
        &client_a,
        sid,
        SnapshotOptions {
            quality: 15,
            output_path: Some(q_lo_path.to_string_lossy().into_owned()),
            format: PhotoCaptureFormat::Jpeg,
        },
    )
    .expect("q=15 JPEG snapshot must succeed");
    assert_eq!(snap_lo.width, 64);
    let lo_bytes = std::fs::read(&q_lo_path).expect("read q=15 jpeg");
    assert!(
        hi_bytes.len() > lo_bytes.len(),
        "quality=95 ({} B) must be larger than quality=15 ({} B)",
        hi_bytes.len(),
        lo_bytes.len()
    );

    // 6. HEIF snapshot on macOS + BGRA buffer swap releases prior NV12 buffer immediately.
    let pb_bgra = create_quadrant_pb(64, 64, PIX_FMT_32_BGRA);
    assert_eq!(
        // SAFETY: `pb_bgra` is valid.
        unsafe { core.emit_cv_pixel_buffer(sid, pb_bgra, 84_000_000, 180, false) },
        NvModStatus::Ok
    );
    // Replacing latest frame released `pb_nv12` back to retain count 1!
    // SAFETY: `pb_nv12` is live.
    assert_eq!(unsafe { CFGetRetainCount(pb_nv12) }, 1);
    // SAFETY: `pb_bgra` is live.
    assert_eq!(unsafe { CFGetRetainCount(pb_bgra) }, 2);

    let snap_heif = run_snapshot_sync(
        &client_a,
        sid,
        SnapshotOptions {
            quality: 0, // default quality from CAMERA_POLICY
            output_path: Some(heif_path.to_string_lossy().into_owned()),
            format: PhotoCaptureFormat::Heif,
        },
    )
    .expect("HEIF snapshot must succeed");
    assert_eq!(snap_heif.orientation_deg, 180);
    assert!(!snap_heif.is_mirrored);
    let heif_bytes = std::fs::read(&heif_path).expect("read HEIC file");
    assert!(heif_bytes.len() > 64, "HEIC file must be non-empty");
    let mut heif_exif = RawApplePhotoExif::default();
    // SAFETY: `heif_bytes` is valid.
    unsafe {
        nv_camera_apple_rs_extract_photo_exif(
            heif_bytes.as_ptr(),
            heif_bytes.len(),
            &mut heif_exif,
        )
    };
    assert_eq!(heif_exif.width, 64);
    assert_eq!(heif_exif.height, 64);
    assert_eq!(heif_exif.orientation_deg, 180);
    let (hw, hh, _) = decode_image_rgba(&heif_bytes);
    assert_eq!((hw, hh), (64, 64));

    // 7. set_active(false) clears latestPixelBuffer immediately so CoreVideo pool never leaks.
    assert_eq!(client_a.set_active(sid, false), Ok(()));
    // SAFETY: `pb_bgra` is live.
    assert_eq!(unsafe { CFGetRetainCount(pb_bgra) }, 1);
    assert_eq!(
        run_snapshot_sync(
            &client_a,
            sid,
            SnapshotOptions {
                quality: 85,
                output_path: None,
                format: PhotoCaptureFormat::Jpeg,
            },
        ),
        Err(NvModStatus::NotFound)
    );

    // 8. Emitting while paused must NOT cache stale frames; resuming + re-emitting caches again,
    // and close_session releases latestPixelBuffer cleanly back to retain count 1.
    assert_eq!(
        // SAFETY: `pb_bgra` is valid.
        unsafe { core.emit_cv_pixel_buffer(sid, pb_bgra, 98_000_000, 270, false) },
        NvModStatus::Ok
    );
    // SAFETY: `pb_bgra` is live; paused session must not retain it.
    assert_eq!(unsafe { CFGetRetainCount(pb_bgra) }, 1);
    assert_eq!(client_a.set_active(sid, true), Ok(()));
    assert_eq!(
        // SAFETY: `pb_bgra` is valid.
        unsafe { core.emit_cv_pixel_buffer(sid, pb_bgra, 99_000_000, 270, false) },
        NvModStatus::Ok
    );
    // SAFETY: `pb_bgra` is live.
    assert_eq!(unsafe { CFGetRetainCount(pb_bgra) }, 2);
    assert_eq!(client_a.close_session(sid), Ok(()));
    // SAFETY: `pb_bgra` is live.
    assert_eq!(unsafe { CFGetRetainCount(pb_bgra) }, 1);

    // SAFETY: Releasing our own test references to both pixel buffers.
    unsafe {
        CFRelease(pb_nv12);
        CFRelease(pb_bgra);
    }
    let _ = std::fs::remove_dir_all(&tmp);
}
