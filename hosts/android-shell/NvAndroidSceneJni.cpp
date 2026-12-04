// Packs an acquired `NvSceneView` into the generated `NvJniFrame` layout read by
// `io.github.nativeview.host.SceneReader` (`long[]` header + `ByteBuffer[]` slabs) with cached zero-copy
// `DirectByteBuffer`s, and serves published resource bytes.
#include "NvAndroidSurface.hpp"

#include <nv/host/jni_frame_packer.hpp>

using nv::android::AndroidSurface;
using nv::android::clear_exception;
using nv::android::status_of;
using nv::android::owned_surface;
namespace frame = nv::jni_frame;

namespace nv::android {

void JavaCallback::release(JNIEnv* env) noexcept {
  if (target != nullptr && env != nullptr) env->DeleteGlobalRef(target);
  target = nullptr;
  method = nullptr;
}

}  // namespace nv::android

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_acquireScene(JNIEnv* env, jclass, jlong handle,
                                                                   jlongArray header, jobjectArray slabs) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr || header == nullptr || slabs == nullptr) return NV_RUNTIME_INVALID_ARG;
  if (static_cast<size_t>(env->GetArrayLength(header)) < frame::H_TABLES ||
      static_cast<size_t>(env->GetArrayLength(slabs)) < frame::S_TABLES) {
    s->last_error = "acquireScene needs at least NvJniFrame.H_TABLES / S_TABLES arrays";
    return NV_RUNTIME_INVALID_ARG;
  }
  s->scene.reset();
  NvRuntimeStatus st = NV_RUNTIME_OK;
  nv::host::SceneError scene_error = nv::host::SceneError::None;
  s->scene = s->session.acquire_scene(&st, &scene_error);
  if (!s->scene) {
    if (st != NV_RUNTIME_OK) return status_of(*s, st);
    s->last_error = "published scene failed validation (SceneError " +
                    std::to_string(static_cast<int>(scene_error)) + ")";
    return NV_RUNTIME_ERROR;
  }
  if (s->scene->raw().table_count > frame::MAX_TABLES) {
    s->scene.reset();
    s->last_error = "scene publishes more than NvJniFrame.MAX_TABLES tables";
    return NV_RUNTIME_ERROR;
  }
  if (!s->frame_packer.pack(env, s->scene->reader(), s->scene->raw(), header, slabs)) {
    s->scene.reset();
    s->last_error = "acquireScene could not fill the packed frame arrays (short arrays, wrong type, or OOM)";
    return NV_RUNTIME_INVALID_ARG;
  }
  s->last_error.clear();
  return NV_RUNTIME_OK;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_host_NativeRuntime_releaseScene(JNIEnv*, jclass, jlong handle) {
  AndroidSurface* s = owned_surface(handle);
  if (s != nullptr) nv::android::release_scene(*s);
}

JNIEXPORT jobject JNICALL Java_io_github_nativeview_host_NativeRuntime_resource(JNIEnv* env, jclass, jlong handle,
                                                                  jint resource_id, jlongArray out_kind) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr || !s->scene || resource_id == 0) return nullptr;
  const std::optional<nv::host::RuntimeResource> res = s->scene->resource(static_cast<uint32_t>(resource_id));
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
