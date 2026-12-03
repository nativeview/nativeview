// Packs an acquired `NveSceneView` into the generated `NveJniFrame` layout read by
// `dev.nve.host.SceneReader` (`long[]` header + `ByteBuffer[]` slabs) with cached zero-copy
// `DirectByteBuffer`s, and serves published resource bytes.
#include "NveAndroidSurface.hpp"

#include <nve/host/jni_frame_packer.hpp>

using nve::android::AndroidSurface;
using nve::android::clear_exception;
using nve::android::status_of;
using nve::android::owned_surface;
namespace frame = nve::jni_frame;

namespace nve::android {

void JavaCallback::release(JNIEnv* env) noexcept {
  if (target != nullptr && env != nullptr) env->DeleteGlobalRef(target);
  target = nullptr;
  method = nullptr;
}

}  // namespace nve::android

extern "C" {

JNIEXPORT jint JNICALL Java_dev_nve_host_NativeRuntime_acquireScene(JNIEnv* env, jclass, jlong handle,
                                                                   jlongArray header, jobjectArray slabs) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr || header == nullptr || slabs == nullptr) return NVE_RUNTIME_INVALID_ARG;
  if (static_cast<size_t>(env->GetArrayLength(header)) < frame::HEADER_LEN ||
      static_cast<size_t>(env->GetArrayLength(slabs)) < frame::SLABS_LEN) {
    s->last_error = "acquireScene needs NveJniFrame.HEADER_LEN / SLABS_LEN arrays";
    return NVE_RUNTIME_INVALID_ARG;
  }
  s->scene.reset();
  NveRuntimeStatus st = NVE_RUNTIME_OK;
  nve::host::SceneError scene_error = nve::host::SceneError::None;
  s->scene = s->session.acquire_scene(&st, &scene_error);
  if (!s->scene) {
    if (st != NVE_RUNTIME_OK) return status_of(*s, st);
    s->last_error = "published scene failed validation (SceneError " +
                    std::to_string(static_cast<int>(scene_error)) + ")";
    return NVE_RUNTIME_ERROR;
  }
  if (s->scene->raw().table_count > frame::MAX_TABLES) {
    s->scene.reset();
    s->last_error = "scene publishes more than NveJniFrame.MAX_TABLES tables";
    return NVE_RUNTIME_ERROR;
  }
  if (!s->frame_packer.pack(env, s->scene->reader(), s->scene->raw(), header, slabs)) {
    // A partially filled `slabs` array may reference buffers of the cache: drop them all so the
    // next acquire re-fills every slot from scratch.
    s->scene.reset();
    s->frame_packer.reset_after_failure(env);
    s->last_error = "acquireScene could not fill the packed frame arrays (wrong array type or out of memory)";
    return NVE_RUNTIME_INVALID_ARG;
  }
  s->last_error.clear();
  return NVE_RUNTIME_OK;
}

JNIEXPORT void JNICALL Java_dev_nve_host_NativeRuntime_releaseScene(JNIEnv*, jclass, jlong handle) {
  AndroidSurface* s = owned_surface(handle);
  if (s != nullptr) nve::android::release_scene(*s);
}

JNIEXPORT jobject JNICALL Java_dev_nve_host_NativeRuntime_resource(JNIEnv* env, jclass, jlong handle,
                                                                  jint resource_id, jlongArray out_kind) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr || !s->scene || resource_id == 0) return nullptr;
  const std::optional<nve::host::RuntimeResource> res = s->scene->resource(static_cast<uint32_t>(resource_id));
  if (!res) return nullptr;
  if (out_kind != nullptr && env->GetArrayLength(out_kind) >= 1) {
    const jlong kind = static_cast<jlong>(res->kind.value);
    env->SetLongArrayRegion(out_kind, 0, 1, &kind);
  }
  // A fresh local view per call: nothing outlives the scene guard on the native side, and the
  // Java side never keeps it past `releaseScene` (RuntimeSurface copies or decodes in-frame).
  static uint8_t empty = 0u;  // non-null address: some JVMs reject `NewDirectByteBuffer(NULL, 0)`
  void* data = res->bytes.empty() ? &empty : const_cast<uint8_t*>(res->bytes.data());
  jobject buf = env->NewDirectByteBuffer(data, static_cast<jlong>(res->bytes.size()));
  if (buf == nullptr) clear_exception(env);
  return buf;
}

}  // extern "C"
