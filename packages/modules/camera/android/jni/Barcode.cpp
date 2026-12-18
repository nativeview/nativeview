// Zero-copy JNI bridge for `io.github.nativeview.camera.NativeBarcodeDecoder` backed by
// `nv_camera_decode_qr_luma_strided_into` (`packages/modules/camera/src/barcode.rs`).
// Reads `ImageProxy.planes[0].buffer` (`DirectByteBuffer`) directly via `GetDirectBufferAddress`
// and writes wire output directly into a caller-reused `DirectByteBuffer` with zero copies and
// zero JNI array allocations.
#include <jni.h>
#include <nv/camera/barcode.h>

#include <cstddef>
#include <cstdint>
#include <limits>

extern "C" {

JNIEXPORT jint JNICALL
Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaDirect(
    JNIEnv* env,
    jclass /*cls*/,
    jint session_id,
    jobject luma_buf,
    jint luma_offset,
    jint luma_len,
    jint width,
    jint height,
    jint row_stride,
    jint pixel_stride,
    jobject out_wire_buf) {
  constexpr jint kErrInvalid = std::numeric_limits<jint>::min();
  if (env == nullptr || luma_buf == nullptr || out_wire_buf == nullptr || session_id < 0 ||
      luma_offset < 0 || luma_len <= 0 || width <= 0 || height <= 0 || row_stride <= 0 ||
      pixel_stride <= 0) {
    return kErrInvalid;
  }

  const jlong luma_cap = env->GetDirectBufferCapacity(luma_buf);
  const auto* luma_base = static_cast<const uint8_t*>(env->GetDirectBufferAddress(luma_buf));
  if (env->ExceptionCheck() || luma_base == nullptr || luma_cap <= 0) {
    if (env->ExceptionCheck()) env->ExceptionClear();
    return kErrInvalid;
  }
  const uint64_t luma_end =
      static_cast<uint64_t>(luma_offset) + static_cast<uint64_t>(luma_len);
  if (luma_end > static_cast<uint64_t>(luma_cap)) {
    return kErrInvalid;
  }

  const jlong out_cap = env->GetDirectBufferCapacity(out_wire_buf);
  auto* out_base = static_cast<uint8_t*>(env->GetDirectBufferAddress(out_wire_buf));
  if (env->ExceptionCheck() || out_base == nullptr || out_cap < 0) {
    if (env->ExceptionCheck()) env->ExceptionClear();
    return kErrInvalid;
  }

  size_t out_written = 0u;
  const int32_t rc = nv_camera_decode_qr_luma_strided_into(
      static_cast<uint32_t>(session_id),
      static_cast<uint32_t>(width),
      static_cast<uint32_t>(height),
      static_cast<uint32_t>(row_stride),
      static_cast<uint32_t>(pixel_stride),
      luma_base + static_cast<size_t>(luma_offset),
      static_cast<size_t>(luma_len),
      out_base,
      static_cast<size_t>(out_cap),
      &out_written);

  if (rc == 0) {
    if (out_written > static_cast<size_t>(std::numeric_limits<jint>::max())) {
      return kErrInvalid;
    }
    return static_cast<jint>(out_written);
  }
  if (rc == NV_CAMERA_BARCODE_BUFFER_TOO_SMALL && out_written > 0u &&
      out_written <= static_cast<size_t>(std::numeric_limits<jint>::max())) {
    return -static_cast<jint>(out_written);
  }
  return kErrInvalid;
}

}  // extern "C"
