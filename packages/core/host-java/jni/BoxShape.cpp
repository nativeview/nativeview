// JNI bridge for the single-source `nv_box_shape_resolve` / `nv_box_shape_contains_point` C ABI
// exported by `libnv_runtime` (`packages/core/runtime/src/c_api/box_shape.rs`).
#include <jni.h>

#include <nv/host/box_shape.hpp>

#include <algorithm>
#include <climits>
#include <cstdint>
#include <new>
#include <vector>

namespace {

constexpr uint32_t kMaxShapeBytes = 65536u * 4u;
constexpr uint32_t kStackShapeBytes = 256u;
constexpr uint32_t kStackVerbs = 128u;
constexpr uint32_t kStackCoords = 512u;
constexpr uint32_t kMaxOutVerbs = 1u << 20;
constexpr uint32_t kMaxOutCoords = 1u << 22;

bool write_counts(JNIEnv* env, jintArray out_counts, uint32_t verbs, uint32_t coords) noexcept {
  if (out_counts == nullptr || env->GetArrayLength(out_counts) < 2) return false;
  if (verbs > static_cast<uint32_t>(INT_MAX) || coords > static_cast<uint32_t>(INT_MAX)) return false;
  const jint pair[2] = {static_cast<jint>(verbs), static_cast<jint>(coords)};
  env->SetIntArrayRegion(out_counts, 0, 2, pair);
  if (env->ExceptionCheck()) {
    env->ExceptionClear();
    return false;
  }
  return true;
}

bool read_shape_bytes(JNIEnv* env, jbyteArray arr, uint8_t* stack_buf, std::vector<uint8_t>& heap_buf,
                      const uint8_t*& out_ptr, uint32_t& out_len) noexcept {
  if (arr == nullptr) return false;
  const jsize len = env->GetArrayLength(arr);
  if (len <= 0 || static_cast<uint32_t>(len) > kMaxShapeBytes) return false;
  const uint32_t ulen = static_cast<uint32_t>(len);
  uint8_t* dst = stack_buf;
  if (ulen > kStackShapeBytes) {
    // `noexcept` would turn an escaping `std::bad_alloc` into `std::terminate`; report failure.
    try {
      heap_buf.resize(ulen);
    } catch (const std::bad_alloc&) {
      return false;
    }
    dst = heap_buf.data();
  }
  env->GetByteArrayRegion(arr, 0, len, reinterpret_cast<jbyte*>(dst));
  if (env->ExceptionCheck()) {
    env->ExceptionClear();
    return false;
  }
  out_ptr = dst;
  out_len = ulen;
  return true;
}

bool direct_shape_slice(JNIEnv* env, jobject buf, jint offset, jint len,
                        const uint8_t*& out_ptr, uint32_t& out_len) noexcept {
  if (buf == nullptr || offset < 0 || len <= 0 || static_cast<uint32_t>(len) > kMaxShapeBytes) return false;
  const jlong cap = env->GetDirectBufferCapacity(buf);
  if (cap < 0 || static_cast<jlong>(offset) > cap - static_cast<jlong>(len)) return false;
  const auto* base = static_cast<const uint8_t*>(env->GetDirectBufferAddress(buf));
  if (base == nullptr) return false;
  out_ptr = base + static_cast<size_t>(offset);
  out_len = static_cast<uint32_t>(len);
  return true;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_BoxShapeNative_resolveBoxShape(
    JNIEnv* env, jclass, jbyteArray shape_bytes, jfloat x, jfloat y, jfloat w, jfloat h, jfloat inset_px,
    jbyteArray out_verbs, jfloatArray out_coords, jintArray out_counts) {
  if (out_counts == nullptr || env->GetArrayLength(out_counts) < 2) return 0;

  uint8_t stack_shape[kStackShapeBytes];
  std::vector<uint8_t> heap_shape;
  const uint8_t* bytes_ptr = nullptr;
  uint32_t bytes_len = 0u;
  if (!read_shape_bytes(env, shape_bytes, stack_shape, heap_shape, bytes_ptr, bytes_len)) {
    write_counts(env, out_counts, 0u, 0u);
    return 0;
  }

  const jsize verb_cap_raw = out_verbs != nullptr ? env->GetArrayLength(out_verbs) : 0;
  const jsize coord_cap_raw = out_coords != nullptr ? env->GetArrayLength(out_coords) : 0;
  const uint32_t verb_cap = verb_cap_raw > 0 ? static_cast<uint32_t>(verb_cap_raw) : 0u;
  const uint32_t coord_cap = coord_cap_raw > 0 ? static_cast<uint32_t>(coord_cap_raw) : 0u;

  uint8_t stack_verbs[kStackVerbs];
  float stack_coords[kStackCoords];
  const uint32_t first_v_cap = std::min(verb_cap, kStackVerbs);
  const uint32_t first_c_cap = std::min(coord_cap, kStackCoords);
  uint32_t verb_count = 0u;
  uint32_t coord_count = 0u;

  const uint8_t status = nv_box_shape_resolve(
      bytes_ptr, bytes_len, x, y, w, h, inset_px, first_v_cap > 0u ? stack_verbs : nullptr, first_v_cap,
      first_c_cap > 0u ? stack_coords : nullptr, first_c_cap, &verb_count, &coord_count);
  if (status == 0u) {
    write_counts(env, out_counts, 0u, 0u);
    return 0;
  }

  if (status == 1u) {
    if (verb_count > 0u && out_verbs != nullptr) {
      env->SetByteArrayRegion(out_verbs, 0, static_cast<jsize>(verb_count),
                              reinterpret_cast<const jbyte*>(stack_verbs));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        return 0;
      }
    }
    if (coord_count > 0u && out_coords != nullptr) {
      env->SetFloatArrayRegion(out_coords, 0, static_cast<jsize>(coord_count), stack_coords);
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        return 0;
      }
    }
    return write_counts(env, out_counts, verb_count, coord_count) ? 1 : 0;
  }

  // `status == 2`: truncated against stack buffers. If the caller's Java arrays are already large
  // enough, resolve once more into exact-sized heap buffers so the caller avoids an extra JNI hop.
  if (out_verbs != nullptr && out_coords != nullptr && verb_count <= verb_cap && coord_count <= coord_cap &&
      verb_count <= kMaxOutVerbs && coord_count <= kMaxOutCoords) {
    std::vector<uint8_t> verbs;
    std::vector<float> coords;
    try {
      verbs.resize(verb_count);
      coords.resize(coord_count);
    } catch (const std::bad_alloc&) {
      // Exceptions must never unwind through the JNI frame; report the required sizes instead so
      // the Java caller can retry (or give up) without the process aborting.
      return write_counts(env, out_counts, verb_count, coord_count) ? 2 : 0;
    }
    uint32_t final_v = 0u;
    uint32_t final_c = 0u;
    const uint8_t retry = nv_box_shape_resolve(
        bytes_ptr, bytes_len, x, y, w, h, inset_px, verbs.empty() ? nullptr : verbs.data(), verb_count,
        coords.empty() ? nullptr : coords.data(), coord_count, &final_v, &final_c);
    if (retry != 1u) {
      write_counts(env, out_counts, final_v, final_c);
      return static_cast<jint>(retry);
    }
    if (final_v > 0u) {
      env->SetByteArrayRegion(out_verbs, 0, static_cast<jsize>(final_v),
                              reinterpret_cast<const jbyte*>(verbs.data()));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        return 0;
      }
    }
    if (final_c > 0u) {
      env->SetFloatArrayRegion(out_coords, 0, static_cast<jsize>(final_c), coords.data());
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        return 0;
      }
    }
    return write_counts(env, out_counts, final_v, final_c) ? 1 : 0;
  }

  return write_counts(env, out_counts, verb_count, coord_count) ? 2 : 0;
}

JNIEXPORT jboolean JNICALL Java_io_github_nativeview_host_BoxShapeNative_boxShapeContainsPoint(
    JNIEnv* env, jclass, jbyteArray shape_bytes, jfloat px, jfloat py, jfloat w, jfloat h) {
  uint8_t stack_shape[kStackShapeBytes];
  std::vector<uint8_t> heap_shape;
  const uint8_t* bytes_ptr = nullptr;
  uint32_t bytes_len = 0u;
  if (!read_shape_bytes(env, shape_bytes, stack_shape, heap_shape, bytes_ptr, bytes_len)) {
    return JNI_FALSE;
  }
  return nv_box_shape_contains_point(bytes_ptr, bytes_len, px, py, w, h) != 0u ? JNI_TRUE : JNI_FALSE;
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_BoxShapeNative_resolveBoxShapeDirect(
    JNIEnv* env, jclass, jobject shape_buf, jint shape_offset, jint shape_len,
    jfloat x, jfloat y, jfloat w, jfloat h, jfloat inset_px,
    jobject out_verbs, jint verb_cap, jobject out_coords, jint coord_cap, jintArray out_counts) {
  if (out_counts == nullptr || env->GetArrayLength(out_counts) < 2) return 0;

  const uint8_t* bytes_ptr = nullptr;
  uint32_t bytes_len = 0u;
  if (!direct_shape_slice(env, shape_buf, shape_offset, shape_len, bytes_ptr, bytes_len)) {
    write_counts(env, out_counts, 0u, 0u);
    return 0;
  }

  uint8_t* verbs_ptr = nullptr;
  uint32_t v_cap = 0u;
  if (out_verbs != nullptr && verb_cap > 0) {
    const jlong v_buf_cap = env->GetDirectBufferCapacity(out_verbs);
    auto* raw_v = static_cast<uint8_t*>(env->GetDirectBufferAddress(out_verbs));
    if (raw_v == nullptr || v_buf_cap < static_cast<jlong>(verb_cap)) {
      write_counts(env, out_counts, 0u, 0u);
      return 0;
    }
    verbs_ptr = raw_v;
    v_cap = static_cast<uint32_t>(verb_cap);
  }

  float* coords_ptr = nullptr;
  uint32_t c_cap = 0u;
  if (out_coords != nullptr && coord_cap > 0) {
    const jlong c_buf_cap = env->GetDirectBufferCapacity(out_coords);
    void* raw_c = env->GetDirectBufferAddress(out_coords);
    const jlong need_bytes = static_cast<jlong>(coord_cap) * static_cast<jlong>(sizeof(float));
    if (raw_c == nullptr || c_buf_cap < need_bytes ||
        (reinterpret_cast<uintptr_t>(raw_c) % alignof(float)) != 0u) {
      write_counts(env, out_counts, 0u, 0u);
      return 0;
    }
    coords_ptr = static_cast<float*>(raw_c);
    c_cap = static_cast<uint32_t>(coord_cap);
  }

  uint32_t verb_count = 0u;
  uint32_t coord_count = 0u;
  const uint8_t status = nv_box_shape_resolve(
      bytes_ptr, bytes_len, x, y, w, h, inset_px, verbs_ptr, v_cap, coords_ptr, c_cap, &verb_count, &coord_count);
  if (status == 0u) {
    write_counts(env, out_counts, 0u, 0u);
    return 0;
  }
  return write_counts(env, out_counts, verb_count, coord_count) ? static_cast<jint>(status) : 0;
}

JNIEXPORT jboolean JNICALL Java_io_github_nativeview_host_BoxShapeNative_boxShapeContainsPointDirect(
    JNIEnv* env, jclass, jobject shape_buf, jint shape_offset, jint shape_len,
    jfloat px, jfloat py, jfloat w, jfloat h) {
  const uint8_t* bytes_ptr = nullptr;
  uint32_t bytes_len = 0u;
  if (!direct_shape_slice(env, shape_buf, shape_offset, shape_len, bytes_ptr, bytes_len)) {
    return JNI_FALSE;
  }
  return nv_box_shape_contains_point(bytes_ptr, bytes_len, px, py, w, h) != 0u ? JNI_TRUE : JNI_FALSE;
}

}  // extern "C"
