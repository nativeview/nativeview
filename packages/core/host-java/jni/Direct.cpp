// JNI entry points exposing `NvRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers plus packed surface tokens for generated Kotlin `*HostBridge` leaves.
#include "Surface.hpp"

#include <limits>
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

JavaHostEventListener::Target::~Target() noexcept {
  if (global_ref != nullptr && jvm != nullptr) {
    if (JNIEnv* env = nv::host::jni::thread_env(jvm)) {
      env->DeleteGlobalRef(global_ref);
    }
  }
  global_ref = nullptr;
  on_event_method = nullptr;
}

void JavaHostEventListener::release(JNIEnv* env) noexcept {
  std::shared_ptr<Target> old;
  {
    std::unique_lock<std::mutex> lock(mu);
    destroyed = true;
    old = std::exchange(current, nullptr);
    ++gen;
    cv.wait(lock, [this]() {
      return !sync_in_progress || sync_thread == std::this_thread::get_id();
    });
  }
  if (old && env != nullptr && old.use_count() == 1 && old->global_ref != nullptr) {
    env->DeleteGlobalRef(old->global_ref);
    old->global_ref = nullptr;
  }
}

namespace {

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
    if (env->ExceptionCheck()) { env->DeleteLocalRef(out_holder); rc = NV_HOST_INTERNAL_ERROR; return; }
    if (jrc != NV_HOST_OK) { env->DeleteLocalRef(out_holder); rc = static_cast<int32_t>(jrc); return; }
    auto reply = static_cast<jbyteArray>(env->GetObjectArrayElement(out_holder, 0));
    env->DeleteLocalRef(out_holder);
    if (env->ExceptionCheck()) { rc = NV_HOST_INTERNAL_ERROR; return; }
    if (reply == nullptr) { rc = NV_HOST_OK; return; }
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

namespace {

struct JniAsyncInvokeCtx {
  JavaVM* jvm = nullptr;
  jobject completion_ref = nullptr;
  jmethodID on_complete_mid = nullptr;
};

void on_jni_host_invoke_complete(void* raw_ctx, NvHostRequestId req_id, int32_t status, NvBufferSlice payload) {
  auto* ctx = static_cast<JniAsyncInvokeCtx*>(raw_ctx);
  if (ctx == nullptr) return;
  JavaVM* jvm = ctx->jvm;
  jobject target = ctx->completion_ref;
  jmethodID mid = ctx->on_complete_mid;
  delete ctx;
  if (jvm == nullptr || target == nullptr || mid == nullptr) return;
  with_env(jvm, [&](JNIEnv* env) {
    jbyteArray jpay = env->NewByteArray(static_cast<jsize>(payload.len));
    if (jpay != nullptr && !env->ExceptionCheck()) {
      if (payload.len > 0u && payload.ptr != nullptr) {
        env->SetByteArrayRegion(jpay, 0, static_cast<jsize>(payload.len),
                                reinterpret_cast<const jbyte*>(payload.ptr));
      }
      if (!env->ExceptionCheck()) {
        env->CallVoidMethod(target, mid, static_cast<jlong>(req_id), static_cast<jint>(status), jpay);
      }
      env->DeleteLocalRef(jpay);
    }
    env->DeleteGlobalRef(target);
  });
}

void on_jni_host_event(void* raw_ctx, NvHostServiceId service_id, uint32_t event_id, uint32_t flags,
                       NvBufferSlice payload) {
  auto* s = static_cast<AndroidSurface*>(raw_ctx);
  if (s == nullptr || s->jvm == nullptr) return;
  if (payload.len > static_cast<size_t>(std::numeric_limits<jsize>::max())) return;
  std::shared_ptr<JavaHostEventListener::Target> target;
  {
    std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
    target = s->host_event_listener.current;
  }
  if (!target || target->global_ref == nullptr || target->on_event_method == nullptr) return;
  with_env(s->jvm, [&](JNIEnv* env) {
    jbyteArray jpay = env->NewByteArray(static_cast<jsize>(payload.len));
    if (jpay == nullptr || env->ExceptionCheck()) return;
    if (payload.len > 0u && payload.ptr != nullptr) {
      env->SetByteArrayRegion(jpay, 0, static_cast<jsize>(payload.len),
                              reinterpret_cast<const jbyte*>(payload.ptr));
    }
    if (!env->ExceptionCheck()) {
      env->CallVoidMethod(target->global_ref, target->on_event_method,
                          static_cast<jint>(service_id), static_cast<jint>(event_id),
                          static_cast<jint>(flags), jpay);
    }
    env->DeleteLocalRef(jpay);
  });
}

void store_reply_array(JNIEnv* env, jobjectArray out_reply, const uint8_t* ptr, size_t len) {
  if (out_reply == nullptr || env->GetArrayLength(out_reply) < 1) return;
  jbyteArray arr = env->NewByteArray(static_cast<jsize>(len));
  if (arr == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    return;
  }
  if (len > 0u && ptr != nullptr) {
    env->SetByteArrayRegion(arr, 0, static_cast<jsize>(len), reinterpret_cast<const jbyte*>(ptr));
  }
  if (!clear_exception(env)) {
    env->SetObjectArrayElement(out_reply, 0, arr);
    clear_exception(env);
  }
  env->DeleteLocalRef(arr);
}

}  // namespace

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostService(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jbyteArray request, jobjectArray out_reply) {
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_HOST_INVALID_ARG;
  return with_byte_array_span(env, request, [&](std::span<const uint8_t> req_bytes) -> int32_t {
    uint8_t stack_buf[256];
    size_t out_len = 0u;
    int32_t rc = s->session.invoke_host_service(
        static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
        static_cast<uint32_t>(method_id), req_bytes, std::span<uint8_t>(stack_buf, sizeof(stack_buf)),
        &out_len);
    if (rc == NV_HOST_OK) {
      store_reply_array(env, out_reply, stack_buf, out_len);
      return NV_HOST_OK;
    }
    if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      std::vector<uint8_t> heap_buf(out_len);
      size_t retry_len = 0u;
      rc = s->session.invoke_host_service(
          static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
          static_cast<uint32_t>(method_id), req_bytes, heap_buf, &retry_len);
      if (rc == NV_HOST_OK) {
        store_reply_array(env, out_reply, heap_buf.data(), retry_len);
      }
    }
    return rc;
  });
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostServiceDirect(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jobject request_buf, jint req_len, jobject out_buf, jint out_cap, jintArray out_len_arr) {
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr || out_cap < 0) return NV_HOST_INVALID_ARG;
  std::span<const uint8_t> req_span;
  if (!direct_buffer_span(env, request_buf, req_len, &req_span)) return NV_HOST_INVALID_ARG;
  uint8_t* out_ptr = nullptr;
  if (out_cap > 0) {
    if (out_buf == nullptr || env->GetDirectBufferCapacity(out_buf) < static_cast<jlong>(out_cap)) {
      return NV_HOST_INVALID_ARG;
    }
    out_ptr = static_cast<uint8_t*>(env->GetDirectBufferAddress(out_buf));
    if (out_ptr == nullptr) return NV_HOST_INVALID_ARG;
  }
  size_t out_len = 0u;
  const int32_t rc = s->session.invoke_host_service(
      static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
      static_cast<uint32_t>(method_id), req_span,
      std::span<uint8_t>(out_ptr, static_cast<size_t>(out_cap)), &out_len);
  write_out(env, out_len_arr, static_cast<jint>(out_len));
  return static_cast<jint>(rc);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostServiceAsync(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jbyteArray request, jobjectArray out_reply, jlongArray out_req_id, jobject completion) {
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr || s->jvm == nullptr) return NV_HOST_INVALID_ARG;
  JniAsyncInvokeCtx* ctx = nullptr;
  if (completion != nullptr) {
    jclass cls = env->GetObjectClass(completion);
    if (cls == nullptr || clear_exception(env)) return NV_HOST_INVALID_ARG;
    jmethodID mid = env->GetMethodID(cls, "onComplete", "(JI[B)V");
    env->DeleteLocalRef(cls);
    if (mid == nullptr || clear_exception(env)) return NV_HOST_INVALID_ARG;
    jobject gref = env->NewGlobalRef(completion);
    if (gref == nullptr || clear_exception(env)) return NV_HOST_INTERNAL_ERROR;
    ctx = new JniAsyncInvokeCtx{s->jvm, gref, mid};
  }
  return with_byte_array_span(env, request, [&](std::span<const uint8_t> req_bytes) -> int32_t {
    uint8_t stack_buf[256];
    size_t out_len = 0u;
    uint64_t req_id = 0u;
    int32_t rc = s->session.invoke_host_service(
        static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
        static_cast<uint32_t>(method_id), req_bytes, std::span<uint8_t>(stack_buf, sizeof(stack_buf)),
        &out_len, &req_id, ctx != nullptr ? &on_jni_host_invoke_complete : nullptr, ctx);
    if (rc == NV_HOST_PENDING) {
      if (out_req_id != nullptr && env->GetArrayLength(out_req_id) >= 1) {
        const jlong v = static_cast<jlong>(req_id);
        env->SetLongArrayRegion(out_req_id, 0, 1, &v);
      }
      return NV_HOST_PENDING;
    }
    if (ctx != nullptr) {
      env->DeleteGlobalRef(ctx->completion_ref);
      delete ctx;
    }
    if (rc == NV_HOST_OK) {
      store_reply_array(env, out_reply, stack_buf, out_len);
    } else if (rc == NV_HOST_BUFFER_TOO_SMALL) {
      std::vector<uint8_t> heap_buf(out_len);
      size_t retry_len = 0u;
      rc = s->session.invoke_host_service(
          static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
          static_cast<uint32_t>(method_id), req_bytes, heap_buf, &retry_len);
      if (rc == NV_HOST_OK) {
        store_reply_array(env, out_reply, heap_buf.data(), retry_len);
      }
    }
    return rc;
  });
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_cancelHostRequest(
    JNIEnv*, jclass, jlong handle, jlong owner_tag, jlong request_id) {
  const AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return 0;
  return static_cast<jint>(
      s->session.cancel_host_request(static_cast<uint64_t>(owner_tag), static_cast<uint64_t>(request_id)));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setHostEventCallback(
    JNIEnv* env, jclass, jlong handle, jobject listener) {
  AndroidSurface* s = surface_of(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;

  std::shared_ptr<JavaHostEventListener::Target> next;
  if (listener != nullptr) {
    jclass cls = env->GetObjectClass(listener);
    if (cls == nullptr || clear_exception(env)) return NV_RUNTIME_INVALID_ARG;
    jmethodID mid = env->GetMethodID(cls, "onEvent", "(III[B)V");
    env->DeleteLocalRef(cls);
    if (mid == nullptr || clear_exception(env)) return NV_RUNTIME_INVALID_ARG;
    jobject gref = env->NewGlobalRef(listener);
    if (gref == nullptr || clear_exception(env)) return NV_RUNTIME_ERROR;
    next = std::make_shared<JavaHostEventListener::Target>();
    next->jvm = s->jvm;
    next->global_ref = gref;
    next->on_event_method = mid;
  }

  std::shared_ptr<JavaHostEventListener::Target> old;
  {
    std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
    if (s->host_event_listener.destroyed) {
      return NV_RUNTIME_INVALID_ARG;
    }
    old = std::exchange(s->host_event_listener.current, std::move(next));
    ++s->host_event_listener.gen;
  }

  NvRuntimeStatus last_status = NV_RUNTIME_OK;
  for (;;) {
    bool want = false;
    uint64_t target_gen = 0u;
    {
      std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
      if (s->host_event_listener.sync_in_progress) break;
      if (s->host_event_listener.synced_gen == s->host_event_listener.gen) break;
      s->host_event_listener.sync_in_progress = true;
      s->host_event_listener.sync_thread = std::this_thread::get_id();
      target_gen = s->host_event_listener.gen;
      want = (!s->host_event_listener.destroyed && s->host_event_listener.current != nullptr);
    }
    last_status = want ? s->session.set_host_event_callback(&on_jni_host_event, s)
                       : s->session.clear_host_event_callback();
    {
      std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
      s->host_event_listener.synced_gen = target_gen;
      s->host_event_listener.sync_in_progress = false;
      s->host_event_listener.sync_thread = std::thread::id{};
      s->host_event_listener.cv.notify_all();
      if (s->host_event_listener.synced_gen == s->host_event_listener.gen) break;
    }
  }
  return static_cast<jint>(last_status);
}

}  // extern "C"

}  // namespace nv::android
