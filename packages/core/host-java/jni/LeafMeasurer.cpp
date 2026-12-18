// Per-table intrinsic leaf-measurement JNI bridge (`NativeRuntime.setLeafMeasurer` ->
// `NvRuntimeApi::set_leaf_measurer`, ABI v19).
#include "Surface.hpp"

#include <cmath>
#include <limits>

using nv::android::AndroidSurface;
using nv::android::JavaLeafMeasurer;
using nv::android::clear_exception;
using nv::android::owned_surface;
using nv::android::release_scene;
using nv::android::status_of;
using nv::android::with_env;

namespace nv::android {

void JavaLeafMeasurer::release_buffers(JNIEnv* env) noexcept {
  slab_buf.release(env);
  if (row_arr_cache != nullptr && env != nullptr) env->DeleteGlobalRef(row_arr_cache);
  row_arr_cache = nullptr;
  row_arr_cap = 0;
}

void JavaLeafMeasurer::release(JNIEnv* env) noexcept {
  release_buffers(env);
  if (target != nullptr && env != nullptr) env->DeleteGlobalRef(target);
  target = nullptr;
  measure_method = nullptr;
}

}  // namespace nv::android

namespace {

constexpr const char* kLeafMeasureSig = "(IIFFFFIIFFFFFI[ILjava/nio/ByteBuffer;[F)Z";

uint32_t on_leaf_measure(void* ctx, const NvLeafMeasureInput* input, float* out_w, float* out_h) {
  if (ctx == nullptr || input == nullptr || out_w == nullptr || out_h == nullptr) return 0u;
  if ((input->flags & NV_LEAF_MEASURE_HAS_VISUAL_CHILDREN) != 0u) return 0u;
  auto* entry = static_cast<JavaLeafMeasurer*>(ctx);
  AndroidSurface* s = entry->surface;
  if (s == nullptr || s->jvm == nullptr || entry->target == nullptr || entry->measure_method == nullptr ||
      s->leaf_measure_out == nullptr) {
    return 0u;
  }
  uint32_t handled = 0u;
  with_env(s->jvm, [&](JNIEnv* env) {
    if (env->PushLocalFrame(16) != JNI_OK) {
      clear_exception(env);
      return;
    }
    jintArray row_arr = nullptr;
    if (input->row_words != nullptr && input->row_word_count > 0u &&
        input->row_word_count <= static_cast<uint32_t>(std::numeric_limits<jsize>::max())) {
      static_assert(sizeof(jint) == sizeof(uint32_t), "jint must match uint32_t");
      const auto count = static_cast<jsize>(input->row_word_count);
      if (entry->row_arr_cache == nullptr || entry->row_arr_cap != count) {
        if (entry->row_arr_cache != nullptr) {
          env->DeleteGlobalRef(entry->row_arr_cache);
          entry->row_arr_cache = nullptr;
          entry->row_arr_cap = 0;
        }
        jintArray local = env->NewIntArray(count);
        if (local != nullptr && !env->ExceptionCheck()) {
          entry->row_arr_cache = static_cast<jintArray>(env->NewGlobalRef(local));
          env->DeleteLocalRef(local);
          if (entry->row_arr_cache != nullptr && !env->ExceptionCheck()) {
            entry->row_arr_cap = count;
          }
        }
      }
      row_arr = entry->row_arr_cache;
      if (row_arr != nullptr && !env->ExceptionCheck()) {
        env->SetIntArrayRegion(row_arr, 0, count, reinterpret_cast<const jint*>(input->row_words));
      }
    }
    jobject slab_buf = nullptr;
    if (!env->ExceptionCheck()) {
      (void)entry->slab_buf.sync(env, input->text_slab.ptr, input->text_slab.len, &slab_buf);
    }
    const float nan_out[2] = {NAN, NAN};
    if (!env->ExceptionCheck()) env->SetFloatArrayRegion(s->leaf_measure_out, 0, 2, nan_out);
    if (!env->ExceptionCheck()) {
      const jboolean ok = env->CallBooleanMethod(
          entry->target, entry->measure_method, static_cast<jint>(input->node_id), static_cast<jint>(input->flags),
          input->known_width, input->known_height, input->avail_width, input->avail_height,
          static_cast<jint>(input->avail_width_kind), static_cast<jint>(input->avail_height_kind), input->padding_x,
          input->padding_y, input->border_width, input->aspect_ratio, input->font_size,
          static_cast<jint>(input->font_weight), row_arr, slab_buf, s->leaf_measure_out);
      if (!env->ExceptionCheck() && ok == JNI_TRUE) {
        float wh[2] = {0.0f, 0.0f};
        env->GetFloatArrayRegion(s->leaf_measure_out, 0, 2, wh);
        if (!env->ExceptionCheck()) {
          *out_w = (std::isfinite(wh[0]) && wh[0] >= 0.0f) ? wh[0] : 0.0f;
          *out_h = (std::isfinite(wh[1]) && wh[1] >= 0.0f) ? wh[1] : 0.0f;
          handled = 1u;
        }
      }
    }
    clear_exception(env);
    env->PopLocalFrame(nullptr);
  });
  return handled;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setLeafMeasurer(
    JNIEnv* env, jclass, jlong handle, jlong table_key_raw, jobject measurer) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  const auto table_key = static_cast<uint64_t>(table_key_raw);
  release_scene(*s);
  if (measurer == nullptr) {
    const NvRuntimeStatus st = s->session.clear_leaf_measurer(table_key);
    if (st == NV_RUNTIME_OK) {
      auto it = s->leaf_measurers.find(table_key);
      if (it != s->leaf_measurers.end()) {
        it->second->release(env);
        s->leaf_measurers.erase(it);
      }
    }
    return status_of(*s, st);
  }
  jclass cls = env->GetObjectClass(measurer);
  if (cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (cls != nullptr) env->DeleteLocalRef(cls);
    s->last_error = "failed resolving LeafMeasurer class";
    return NV_RUNTIME_INVALID_ARG;
  }
  jmethodID measure_mid = env->GetMethodID(cls, "measure", kLeafMeasureSig);
  if (measure_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    measure_mid = nullptr;
  }
  env->DeleteLocalRef(cls);
  if (measure_mid == nullptr) {
    s->last_error = "LeafMeasurer missing measure(...) method";
    return NV_RUNTIME_INVALID_ARG;
  }
  jobject global = env->NewGlobalRef(measurer);
  if (global == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global != nullptr) env->DeleteGlobalRef(global);
    s->last_error = "out of memory binding LeafMeasurer";
    return NV_RUNTIME_ERROR;
  }
  if (s->leaf_measure_out == nullptr) {
    jfloatArray local = env->NewFloatArray(2);
    if (local == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (local != nullptr) env->DeleteLocalRef(local);
      env->DeleteGlobalRef(global);
      s->last_error = "out of memory allocating leaf measurer out array";
      return NV_RUNTIME_ERROR;
    }
    auto global_out = static_cast<jfloatArray>(env->NewGlobalRef(local));
    env->DeleteLocalRef(local);
    if (global_out == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (global_out != nullptr) env->DeleteGlobalRef(global_out);
      env->DeleteGlobalRef(global);
      s->last_error = "out of memory allocating leaf measurer out array";
      return NV_RUNTIME_ERROR;
    }
    s->leaf_measure_out = global_out;
  }
  auto next = std::make_unique<JavaLeafMeasurer>();
  next->surface = s;
  next->table_key = table_key;
  next->target = global;
  next->measure_method = measure_mid;
  const NvRuntimeStatus st = s->session.set_leaf_measurer(table_key, &on_leaf_measure, next.get());
  if (st != NV_RUNTIME_OK) {
    next->release(env);
    return status_of(*s, st);
  }
  auto it = s->leaf_measurers.find(table_key);
  if (it != s->leaf_measurers.end()) {
    it->second->release(env);
    it->second = std::move(next);
  } else {
    s->leaf_measurers.emplace(table_key, std::move(next));
  }
  return status_of(*s, st);
}

}  // extern "C"
