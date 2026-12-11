// JNI bridge for `io.github.nativeview.camera.NativeBarcodeDecoder` backed by
// `nv_camera_decode_qr_luma_wire` / `nv_camera_barcode_wire_free` (`packages/modules/camera/src/barcode.rs`).
#include <jni.h>
#include <nv/camera/barcode.h>

#include <cstddef>
#include <cstdint>
#include <limits>

extern "C" {

JNIEXPORT jbyteArray JNICALL
Java_io_github_nativeview_camera_NativeBarcodeDecoder_nativeDecodeQrLumaWire(
    JNIEnv* env,
    jclass /*cls*/,
    jint session_id,
    jbyteArray luma,
    jint width,
    jint height,
    jint row_stride) {
  if (env == nullptr || luma == nullptr || session_id < 0 || width <= 0 || height <= 0 ||
      row_stride < width) {
    return nullptr;
  }

  const jsize luma_len = env->GetArrayLength(luma);
  if (luma_len <= 0 || env->ExceptionCheck()) {
    return nullptr;
  }

  jbyte* elems = env->GetByteArrayElements(luma, nullptr);
  if (elems == nullptr || env->ExceptionCheck()) {
    return nullptr;
  }

  uint8_t* out_ptr = nullptr;
  size_t out_len = 0u;
  const int32_t rc = nv_camera_decode_qr_luma_wire(
      static_cast<uint32_t>(session_id),
      static_cast<uint32_t>(width),
      static_cast<uint32_t>(height),
      static_cast<uint32_t>(row_stride),
      reinterpret_cast<const uint8_t*>(elems),
      static_cast<size_t>(luma_len),
      &out_ptr,
      &out_len);

  env->ReleaseByteArrayElements(luma, elems, JNI_ABORT);

  if (rc != 0 || out_ptr == nullptr || out_len == 0u ||
      out_len > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
    if (out_ptr != nullptr) {
      nv_camera_barcode_wire_free(out_ptr, out_len);
    }
    return nullptr;
  }

  const jsize wire_len = static_cast<jsize>(out_len);
  jbyteArray result = env->NewByteArray(wire_len);
  if (result != nullptr && !env->ExceptionCheck()) {
    env->SetByteArrayRegion(result, 0, wire_len, reinterpret_cast<const jbyte*>(out_ptr));
  }
  nv_camera_barcode_wire_free(out_ptr, out_len);

  if (env->ExceptionCheck()) {
    return nullptr;
  }
  return result;
}

}  // extern "C"
