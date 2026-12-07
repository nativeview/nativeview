// JNI entry points exposing `NvRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers plus packed surface tokens for generated Kotlin `*HostBridge` leaves.
#include "Surface.hpp"

#include <cstdint>
#include <limits>
#include <span>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace nv::android {

void JavaHostBridge::release(JNIEnv* env) noexcept {
  if (env != nullptr) {
    if (target != nullptr) env->DeleteGlobalRef(target);
    if (byte_array_cls != nullptr) env->DeleteGlobalRef(byte_array_cls);
  }
  target = nullptr;
  invoke_method = nullptr;
  publish_method = nullptr;
  byte_array_cls = nullptr;
}

}  // namespace nv::android

namespace {

using nv::android::AndroidSurface;
using nv::android::clear_exception;
using nv::android::direct_buffer_span;
using nv::android::owned_surface;
using nv::android::status_of;
using nv::android::surface_of;
using nv::android::with_env;

const NvRuntimeApi* linked_runtime_api() noexcept {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NV_RUNTIME_ABI_VERSION ||
      api->struct_size < sizeof(NvRuntimeApi) || api->schema_hash != NV_RUNTIME_SCHEMA_HASH) {
    return nullptr;
  }
  return api;
}

/// Copies a Java `byte[]` into a small stack buffer (or heap vector above 512 B) and passes its
/// span to `fn`, avoiding off-heap `DirectByteBuffer` allocations on cross-thread host ingress.
template <class Fn>
jint with_byte_array_span(JNIEnv* env, jbyteArray arr, Fn&& fn) {
  if (arr == nullptr) return static_cast<jint>(fn(std::span<const uint8_t>{}));
  const jsize len = env->GetArrayLength(arr);
  if (len <= 0) return static_cast<jint>(fn(std::span<const uint8_t>{}));
  constexpr jsize kStackCap = 512;
  if (len <= kStackCap) {
    uint8_t stack[kStackCap];
    env->GetByteArrayRegion(arr, 0, len, reinterpret_cast<jbyte*>(stack));
    if (clear_exception(env)) return NV_RUNTIME_INVALID_ARG;
    return static_cast<jint>(fn(std::span<const uint8_t>(stack, static_cast<size_t>(len))));
  }
  std::vector<uint8_t> heap(static_cast<size_t>(len));
  env->GetByteArrayRegion(arr, 0, len, reinterpret_cast<jbyte*>(heap.data()));
  if (clear_exception(env)) return NV_RUNTIME_INVALID_ARG;
  return static_cast<jint>(fn(std::span<const uint8_t>(heap.data(), heap.size())));
}

int32_t on_host_invoke(void* host_ctx, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                       NvBufferSlice request, uint8_t* out_buf, size_t out_cap, size_t* out_len) {
  if (out_len != nullptr) *out_len = 0u;
  auto* s = static_cast<AndroidSurface*>(host_ctx);
  if (s == nullptr || s->jvm == nullptr || s->host_bridge.target == nullptr) return NV_HOST_UNSUPPORTED;
  if ((request.len > 0u && request.ptr == nullptr) ||
      request.len > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
    return NV_HOST_INVALID_ARG;
  }
  int32_t rc = NV_HOST_INTERNAL_ERROR;
  with_env(s->jvm, [&](JNIEnv* env) {
    jbyteArray jreq = env->NewByteArray(static_cast<jsize>(request.len));
    if (jreq == nullptr || env->ExceptionCheck()) return;
    if (request.len > 0u) {
      env->SetByteArrayRegion(jreq, 0, static_cast<jsize>(request.len),
                              reinterpret_cast<const jbyte*>(request.ptr));
      if (env->ExceptionCheck()) {
        env->DeleteLocalRef(jreq);
        return;
      }
    }
    jobjectArray out_holder = env->NewObjectArray(1, s->host_bridge.byte_array_cls, nullptr);
    if (out_holder == nullptr || env->ExceptionCheck()) {
      env->DeleteLocalRef(jreq);
      return;
    }
    const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.invoke_method,
                                        static_cast<jint>(service_id), static_cast<jint>(method_id),
                                        static_cast<jlong>(request_id), jreq, out_holder);
    env->DeleteLocalRef(jreq);
    if (env->ExceptionCheck()) {
      env->DeleteLocalRef(out_holder);
      rc = NV_HOST_INTERNAL_ERROR;
      return;
    }
    if (jrc != NV_HOST_OK) {
      env->DeleteLocalRef(out_holder);
      rc = static_cast<int32_t>(jrc);
      return;
    }
    auto reply = static_cast<jbyteArray>(env->GetObjectArrayElement(out_holder, 0));
    env->DeleteLocalRef(out_holder);
    if (env->ExceptionCheck()) {
      rc = NV_HOST_INTERNAL_ERROR;
      return;
    }
    if (reply == nullptr) {
      rc = NV_HOST_OK;
      return;
    }
    const jsize rlen = env->GetArrayLength(reply);
    const size_t reply_len = rlen > 0 ? static_cast<size_t>(rlen) : 0u;
    if (out_len != nullptr) *out_len = reply_len;
    if (reply_len > out_cap) {
      env->DeleteLocalRef(reply);
      rc = NV_HOST_BUFFER_TOO_SMALL;
      return;
    }
    if (reply_len > 0u) {
      if (out_buf == nullptr) {
        env->DeleteLocalRef(reply);
        rc = NV_HOST_INVALID_ARG;
        return;
      }
      env->GetByteArrayRegion(reply, 0, rlen, reinterpret_cast<jbyte*>(out_buf));
    }
    env->DeleteLocalRef(reply);
    rc = env->ExceptionCheck() ? NV_HOST_INTERNAL_ERROR : NV_HOST_OK;
  });
  return rc;
}

int32_t on_host_channel_publish(void* host_ctx, uint32_t channel_id, uint32_t flags, NvBufferSlice payload) {
  auto* s = static_cast<AndroidSurface*>(host_ctx);
  if (s == nullptr || s->jvm == nullptr || s->host_bridge.target == nullptr) return NV_HOST_UNSUPPORTED;
  if ((payload.len > 0u && payload.ptr == nullptr) ||
      payload.len > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
    return NV_HOST_INVALID_ARG;
  }
  int32_t rc = NV_HOST_INTERNAL_ERROR;
  with_env(s->jvm, [&](JNIEnv* env) {
    jbyteArray jpay = env->NewByteArray(static_cast<jsize>(payload.len));
    if (jpay == nullptr || env->ExceptionCheck()) return;
    if (payload.len > 0u) {
      env->SetByteArrayRegion(jpay, 0, static_cast<jsize>(payload.len),
                              reinterpret_cast<const jbyte*>(payload.ptr));
      if (env->ExceptionCheck()) {
        env->DeleteLocalRef(jpay);
        return;
      }
    }
    const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.publish_method,
                                        static_cast<jint>(channel_id), static_cast<jint>(flags), jpay);
    env->DeleteLocalRef(jpay);
    if (!env->ExceptionCheck()) rc = static_cast<int32_t>(jrc);
  });
  return rc;
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_registerHostOpsPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->register_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_unregisterHostOpsPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->unregister_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_registerWireBridgePtr(JNIEnv*, jclass) {
  return linked_runtime_api() != nullptr
      ? reinterpret_cast<jlong>(&nv_runtime_register_wire_bridge)
      : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_directEventEmitPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->direct_event_emit) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_directSurfaceTokenPacked(JNIEnv*, jclass, jlong handle) {
  const nv::android::AndroidSurface* s = nv::android::surface_of(handle);
  if (s == nullptr) return 0;
  NvSurfaceToken tok{0u, 0u};
  if (s->session.direct_surface_token(&tok) != NV_RUNTIME_OK || tok.surface_id == 0u) return 0;
  return static_cast<jlong>(
      static_cast<uint64_t>(tok.surface_id) | (static_cast<uint64_t>(tok.reload_gen) << 32u));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setHostCallbackBridge(JNIEnv* env, jclass, jlong handle,
                                                                             jobject bridge) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  NvRuntimeStatus st = s->session.clear_host_callbacks();
  if (st != NV_RUNTIME_OK) return status_of(*s, st);
  s->host_bridge.release(env);
  if (bridge == nullptr) return status_of(*s, NV_RUNTIME_OK);
  jclass cls = env->GetObjectClass(bridge);
  if (cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (cls != nullptr) env->DeleteLocalRef(cls);
    s->last_error = "failed resolving HostCallbackBridge class";
    return NV_RUNTIME_INVALID_ARG;
  }
  jmethodID invoke_mid = env->GetMethodID(cls, "invoke", "(IIJ[B[[B)I");
  if (invoke_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    invoke_mid = nullptr;
  }
  jmethodID publish_mid = invoke_mid != nullptr ? env->GetMethodID(cls, "publishChannel", "(II[B)I") : nullptr;
  if (publish_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    publish_mid = nullptr;
  }
  env->DeleteLocalRef(cls);
  if (invoke_mid == nullptr || publish_mid == nullptr) {
    s->last_error = "HostCallbackBridge missing invoke(int,int,long,byte[],byte[][]) or publishChannel(int,int,byte[])";
    return NV_RUNTIME_INVALID_ARG;
  }
  jclass local_byte_arr = env->FindClass("[B");
  if (local_byte_arr == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (local_byte_arr != nullptr) env->DeleteLocalRef(local_byte_arr);
    s->last_error = "out of memory resolving byte[] class for HostCallbackBridge";
    return NV_RUNTIME_ERROR;
  }
  jobject global_cls = env->NewGlobalRef(local_byte_arr);
  env->DeleteLocalRef(local_byte_arr);
  if (global_cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global_cls != nullptr) env->DeleteGlobalRef(global_cls);
    s->last_error = "out of memory binding HostCallbackBridge class ref";
    return NV_RUNTIME_ERROR;
  }
  jobject global_target = env->NewGlobalRef(bridge);
  if (global_target == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global_target != nullptr) env->DeleteGlobalRef(global_target);
    env->DeleteGlobalRef(global_cls);
    s->last_error = "out of memory binding HostCallbackBridge";
    return NV_RUNTIME_ERROR;
  }
  s->host_bridge.target = global_target;
  s->host_bridge.invoke_method = invoke_mid;
  s->host_bridge.publish_method = publish_mid;
  s->host_bridge.byte_array_cls = static_cast<jclass>(global_cls);
  const NvHostCallbacks cbs{s, &on_host_invoke, &on_host_channel_publish};
  st = s->session.set_host_callbacks(&cbs);
  if (st != NV_RUNTIME_OK) s->host_bridge.release(env);
  return status_of(*s, st);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_completeHostRequest__JJILjava_nio_ByteBuffer_2I(
    JNIEnv* env, jclass, jlong handle, jlong request_id, jint host_status, jobject payload, jint len) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  std::span<const uint8_t> bytes;
  if (!direct_buffer_span(env, payload, len, &bytes)) return NV_RUNTIME_INVALID_ARG;
  return static_cast<jint>(
      s->session.complete_host_request(static_cast<uint64_t>(request_id), static_cast<int32_t>(host_status), bytes));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_completeHostRequest__JJI_3B(JNIEnv* env, jclass, jlong handle,
                                                                                   jlong request_id, jint host_status,
                                                                                   jbyteArray payload) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  return with_byte_array_span(env, payload, [&](std::span<const uint8_t> bytes) {
    return s->session.complete_host_request(static_cast<uint64_t>(request_id), static_cast<int32_t>(host_status),
                                            bytes);
  });
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_pushHostEvent__JIILjava_nio_ByteBuffer_2I(
    JNIEnv* env, jclass, jlong handle, jint service_id, jint event_id, jobject payload, jint len) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  std::span<const uint8_t> bytes;
  if (!direct_buffer_span(env, payload, len, &bytes)) return NV_RUNTIME_INVALID_ARG;
  return static_cast<jint>(
      s->session.push_host_event(static_cast<uint32_t>(service_id), static_cast<uint32_t>(event_id), bytes));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_pushHostEvent__JII_3B(JNIEnv* env, jclass, jlong handle,
                                                                           jint service_id, jint event_id,
                                                                           jbyteArray payload) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  return with_byte_array_span(env, payload, [&](std::span<const uint8_t> bytes) {
    return s->session.push_host_event(static_cast<uint32_t>(service_id), static_cast<uint32_t>(event_id), bytes);
  });
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_publishHostChannel__JIILjava_nio_ByteBuffer_2I(
    JNIEnv* env, jclass, jlong handle, jint channel_id, jint flags, jobject payload, jint len) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  std::span<const uint8_t> bytes;
  if (!direct_buffer_span(env, payload, len, &bytes)) return NV_RUNTIME_INVALID_ARG;
  return static_cast<jint>(
      s->session.publish_host_channel(static_cast<uint32_t>(channel_id), static_cast<uint32_t>(flags), bytes));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_publishHostChannel__JII_3B(JNIEnv* env, jclass, jlong handle,
                                                                                jint channel_id, jint flags,
                                                                                jbyteArray payload) {
  // Any thread: must not touch owner-thread fields (`scene`, `last_error`).
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  return with_byte_array_span(env, payload, [&](std::span<const uint8_t> bytes) {
    return s->session.publish_host_channel(static_cast<uint32_t>(channel_id), static_cast<uint32_t>(flags), bytes);
  });
}

}  // extern "C"
