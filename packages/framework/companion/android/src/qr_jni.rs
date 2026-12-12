//! Pure-Rust `rqrr` Y-plane QR barcode JNI entrypoint for
//! `io.github.nativeview.camera.NativeBarcodeDecoder`.
//!
//! Exports `Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire` directly
//! inside `libnv_companion_android.a` / `libnv_android_shell.so` so Android CameraX `ImageAnalysis`
//! QR scanning runs with zero Google Play Services dependency and zero extra shared library packaging.

use nativeview_camera::barcode::decode_qr_luma_wire;

use crate::jni_sys::{new_jbyte_array, read_jbyte_array, JByteArray, JClass, JInt, JniEnvPtr};

/// JNI entrypoint for
/// `io.github.nativeview.camera.NativeBarcodeDecoder.nativeDecodeQrLumaWire(int, byte[], int, int, int)`.
///
/// Decodes QR codes directly from the 8-bit grayscale Y-plane bytes and returns a wire-encoded
/// `Vec<BarcodeDetected>` byte array (or `null` when nothing is decoded or inputs are invalid).
///
/// # Safety
/// Called by the JVM / ART runtime following the JNI calling convention.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire(
    env: JniEnvPtr,
    _cls: JClass,
    session_id: JInt,
    luma: JByteArray,
    width: JInt,
    height: JInt,
    row_stride: JInt,
) -> JByteArray {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if width <= 0 || height <= 0 || row_stride < width {
            return core::ptr::null_mut();
        }
        // SAFETY: `env` and `luma` come from JNI.
        let Ok(Some(bytes)) = (unsafe { read_jbyte_array(env, luma) }) else {
            return core::ptr::null_mut();
        };
        let wire = decode_qr_luma_wire(
            session_id as u32,
            width as u32,
            height as u32,
            row_stride as u32,
            &bytes,
        );
        if wire.is_empty() {
            return core::ptr::null_mut();
        }
        // SAFETY: `env` is a valid `JNIEnv*` for the calling thread.
        unsafe { new_jbyte_array(env, &wire) }
    }))
    .unwrap_or(core::ptr::null_mut())
}
