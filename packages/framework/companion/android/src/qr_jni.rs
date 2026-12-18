//! Zero-copy pure-Rust `rqrr` Y-plane QR barcode JNI entrypoint for
//! `io.github.nativeview.camera.NativeBarcodeDecoder`.
//!
//! Exports `Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect`
//! directly inside `libnv_companion_android.a` / `libnv_android_shell.so` so Android CameraX
//! `ImageAnalysis` QR scanning reads `ImageProxy.planes[0].buffer` (`DirectByteBuffer`) directly
//! via `GetDirectBufferAddress` and writes wire output directly into a caller-reused
//! `DirectByteBuffer` with zero luma copies and zero JNI array allocations.

use nativeview_camera::barcode::decode_qr_luma_wire_into;

use crate::jni_sys::{direct_buffer_parts, JClass, JInt, JObject, JniEnvPtr};

/// JNI entrypoint for
/// `io.github.nativeview.camera.NativeBarcodeDecoder.nativeDecodeQrLumaDirect(int, ByteBuffer, int, int, int, int, int, int, ByteBuffer)`.
///
/// Return value:
/// - `0`: no QR codes detected
/// - `> 0`: exact number of wire bytes written to `out_wire`
/// - `< 0` (`!= i32::MIN`): `out_wire` capacity is too small; `-ret` is the required byte length
/// - `i32::MIN`: invalid arguments or non-direct buffer
///
/// # Safety
/// Called by the JVM / ART runtime following the JNI calling convention.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect(
    env: JniEnvPtr,
    _cls: JClass,
    session_id: JInt,
    luma_buf: JObject,
    luma_offset: JInt,
    luma_len: JInt,
    width: JInt,
    height: JInt,
    row_stride: JInt,
    pixel_stride: JInt,
    out_wire_buf: JObject,
) -> JInt {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if session_id < 0
            || luma_offset < 0
            || luma_len <= 0
            || width <= 0
            || height <= 0
            || row_stride <= 0
            || pixel_stride <= 0
        {
            return i32::MIN;
        }
        // SAFETY: `env` and `luma_buf` come from JNI.
        let Ok((luma_base, luma_cap)) = (unsafe { direct_buffer_parts(env, luma_buf) }) else {
            return i32::MIN;
        };
        let off = luma_offset as usize;
        let len = luma_len as usize;
        if off.checked_add(len).is_none_or(|end| end > luma_cap) {
            return i32::MIN;
        }
        // SAFETY: `env` and `out_wire_buf` come from JNI.
        let Ok((out_base, out_cap)) = (unsafe { direct_buffer_parts(env, out_wire_buf) }) else {
            return i32::MIN;
        };
        // SAFETY: `off + len <= luma_cap` verified above against `GetDirectBufferCapacity`.
        let luma = unsafe { core::slice::from_raw_parts(luma_base.add(off), len) };
        // SAFETY: `out_base` is writable for `out_cap` bytes per `GetDirectBufferCapacity`.
        let out = unsafe { core::slice::from_raw_parts_mut(out_base, out_cap) };
        match decode_qr_luma_wire_into(
            session_id as u32,
            width as u32,
            height as u32,
            row_stride as u32,
            pixel_stride as u32,
            luma,
            out,
        ) {
            Ok(written) => i32::try_from(written).unwrap_or(i32::MIN),
            Err(required) => i32::try_from(required).map_or(i32::MIN, |n| -n),
        }
    }))
    .unwrap_or(i32::MIN)
}
