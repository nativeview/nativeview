// JNI entry points exposing `NvRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers plus packed surface tokens for generated Kotlin `*HostBridge` leaves.
#include "Surface.hpp"

#include <limits>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace nv::android {

void JavaHostBridge::release(JNIEnv* env) noexcept {
  req_buf.release(env);
  out_buf.release(env);
  pub_buf.release(env);
  if (env != nullptr) {
    if (target != nullptr) env->DeleteGlobalRef(target);
    if (byte_array_cls != nullptr) env->DeleteGlobalRef(byte_array_cls);
    if (empty_direct_buf != nullptr) env->DeleteGlobalRef(empty_direct_buf);
    if (out_len_arr != nullptr) env->DeleteGlobalRef(out_len_arr);
  }
  target = nullptr;
  invoke_method = nullptr;
  publish_method = nullptr;
  byte_array_cls = nullptr;
  is_direct = false;
  buffer_clear_method = nullptr;
  empty_direct_buf = nullptr;
  out_len_arr = nullptr;
  slot_busy.store(false, std::memory_order_relaxed);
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

uint8_t kEmptyDirectByte = 0u;

struct SlotGuard {
  std::atomic<bool>& flag;
  bool owned;
  ~SlotGuard() noexcept {
    if (owned) flag.store(false, std::memory_order_release);
  }
};

bool reset_buffer_pos(JNIEnv* env, jobject buf, jmethodID clear_mid) noexcept {
  if (buf == nullptr || clear_mid == nullptr) return true;
  jobject ignored = env->CallObjectMethod(buf, clear_mid);
  if (ignored != nullptr) env->DeleteLocalRef(ignored);
  return !clear_exception(env);
}

int32_t on_host_invoke_direct(AndroidSurface* s, uint32_t service_id, uint32_t method_id, uint64_t request_id,
                              NvBufferSlice request, uint8_t* out_buf, size_t out_cap, size_t* out_len) {
  const size_t max_jsize = static_cast<size_t>(std::numeric_limits<jsize>::max());
  const size_t capped_out = out_cap > max_jsize ? max_jsize : out_cap;
  int32_t rc = NV_HOST_INTERNAL_ERROR;
  with_env(s->jvm, [&](JNIEnv* env) {
    const bool claimed = !s->host_bridge.slot_busy.exchange(true, std::memory_order_acquire);
    SlotGuard slot_guard{s->host_bridge.slot_busy, claimed};

    jobject jreq = s->host_bridge.empty_direct_buf;
    bool jreq_local = false;
    if (request.len > 0u) {
      if (claimed) {
        if (!s->host_bridge.req_buf.sync(env, request.ptr, request.len, &jreq)) return;
      } else {
        jreq = env->NewDirectByteBuffer(const_cast<uint8_t*>(request.ptr), static_cast<jlong>(request.len));
        if (jreq == nullptr || clear_exception(env)) return;
        jreq_local = true;
      }
    }
    if (!reset_buffer_pos(env, jreq, s->host_bridge.buffer_clear_method)) {
      if (jreq_local) env->DeleteLocalRef(jreq);
      return;
    }

    jobject jout = s->host_bridge.empty_direct_buf;
    bool jout_local = false;
    if (out_buf != nullptr && capped_out > 0u) {
      if (claimed) {
        if (!s->host_bridge.out_buf.sync(env, out_buf, capped_out, &jout)) {
          if (jreq_local) env->DeleteLocalRef(jreq);
          return;
        }
      } else {
        jout = env->NewDirectByteBuffer(out_buf, static_cast<jlong>(capped_out));
        if (jout == nullptr || clear_exception(env)) {
          if (jreq_local) env->DeleteLocalRef(jreq);
          return;
        }
        jout_local = true;
      }
    }
    if (!reset_buffer_pos(env, jout, s->host_bridge.buffer_clear_method)) {
      if (jreq_local) env->DeleteLocalRef(jreq);
      if (jout_local) env->DeleteLocalRef(jout);
      return;
    }

    jintArray len_arr = s->host_bridge.out_len_arr;
    bool len_local = false;
    if (!claimed) {
      len_arr = env->NewIntArray(1);
      if (len_arr == nullptr || clear_exception(env)) {
        if (jreq_local) env->DeleteLocalRef(jreq);
        if (jout_local) env->DeleteLocalRef(jout);
        return;
      }
      len_local = true;
    }
    const jint zero = 0;
    env->SetIntArrayRegion(len_arr, 0, 1, &zero);
    if (!clear_exception(env)) {
      const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.invoke_method,
                                          static_cast<jint>(service_id), static_cast<jint>(method_id),
                                          static_cast<jlong>(request_id), jreq, jout, len_arr);
      if (!clear_exception(env)) {
        jint written = 0;
        env->GetIntArrayRegion(len_arr, 0, 1, &written);
        if (!clear_exception(env)) {
          const size_t reply_len = written > 0 ? static_cast<size_t>(written) : 0u;
          if (out_len != nullptr) *out_len = reply_len;
          if (jrc == NV_HOST_OK && reply_len > out_cap) {
            rc = NV_HOST_BUFFER_TOO_SMALL;
          } else {
            rc = static_cast<int32_t>(jrc);
          }
        }
      }
    }
    if (jreq_local) env->DeleteLocalRef(jreq);
    if (jout_local) env->DeleteLocalRef(jout);
    if (len_local) env->DeleteLocalRef(len_arr);
  });
  return rc;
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
  if (s->host_bridge.is_direct) {
    return on_host_invoke_direct(s, service_id, method_id, request_id, request, out_buf, out_cap, out_len);
  }
  int32_t rc = NV_HOST_INTERNAL_ERROR;
  with_env(s->jvm, [&](JNIEnv* env) {
    jbyteArray jreq = env->NewByteArray(static_cast<jsize>(request.len));
    if (jreq == nullptr || clear_exception(env)) return;
    if (request.len > 0u) {
      env->SetByteArrayRegion(jreq, 0, static_cast<jsize>(request.len),
                              reinterpret_cast<const jbyte*>(request.ptr));
      if (clear_exception(env)) {
        env->DeleteLocalRef(jreq);
        return;
      }
    }
    jobjectArray out_holder = env->NewObjectArray(1, s->host_bridge.byte_array_cls, nullptr);
    if (out_holder == nullptr || clear_exception(env)) {
      env->DeleteLocalRef(jreq);
      return;
    }
    const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.invoke_method,
                                        static_cast<jint>(service_id), static_cast<jint>(method_id),
                                        static_cast<jlong>(request_id), jreq, out_holder);
    env->DeleteLocalRef(jreq);
    if (clear_exception(env)) { env->DeleteLocalRef(out_holder); rc = NV_HOST_INTERNAL_ERROR; return; }
    if (jrc != NV_HOST_OK) { env->DeleteLocalRef(out_holder); rc = static_cast<int32_t>(jrc); return; }
    auto reply = static_cast<jbyteArray>(env->GetObjectArrayElement(out_holder, 0));
    env->DeleteLocalRef(out_holder);
    if (clear_exception(env)) { rc = NV_HOST_INTERNAL_ERROR; return; }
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
    rc = clear_exception(env) ? NV_HOST_INTERNAL_ERROR : NV_HOST_OK;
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
  if (s->host_bridge.is_direct) {
    with_env(s->jvm, [&](JNIEnv* env) {
      const bool claimed = !s->host_bridge.slot_busy.exchange(true, std::memory_order_acquire);
      SlotGuard slot_guard{s->host_bridge.slot_busy, claimed};
      jobject jpay = s->host_bridge.empty_direct_buf;
      bool jpay_local = false;
      if (payload.len > 0u) {
        if (claimed) {
          if (!s->host_bridge.pub_buf.sync(env, payload.ptr, payload.len, &jpay)) return;
        } else {
          jpay = env->NewDirectByteBuffer(const_cast<uint8_t*>(payload.ptr), static_cast<jlong>(payload.len));
          if (jpay == nullptr || clear_exception(env)) return;
          jpay_local = true;
        }
      }
      if (reset_buffer_pos(env, jpay, s->host_bridge.buffer_clear_method)) {
        const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.publish_method,
                                            static_cast<jint>(channel_id), static_cast<jint>(flags), jpay);
        if (!clear_exception(env)) rc = static_cast<int32_t>(jrc);
      }
      if (jpay_local) env->DeleteLocalRef(jpay);
    });
    return rc;
  }
  with_env(s->jvm, [&](JNIEnv* env) {
    jbyteArray jpay = env->NewByteArray(static_cast<jsize>(payload.len));
    if (jpay == nullptr || clear_exception(env)) return;
    if (payload.len > 0u) {
      env->SetByteArrayRegion(jpay, 0, static_cast<jsize>(payload.len),
                              reinterpret_cast<const jbyte*>(payload.ptr));
      if (clear_exception(env)) {
        env->DeleteLocalRef(jpay);
        return;
      }
    }
    const jint jrc = env->CallIntMethod(s->host_bridge.target, s->host_bridge.publish_method,
                                        static_cast<jint>(channel_id), static_cast<jint>(flags), jpay);
    env->DeleteLocalRef(jpay);
    if (!clear_exception(env)) rc = static_cast<int32_t>(jrc);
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

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_directBufferAlignOffset(
    JNIEnv* env, jclass, jobject buf, jint alignment) {
  if (buf == nullptr || alignment <= 0 || (alignment & (alignment - 1)) != 0) return -1;
  const void* ptr = env->GetDirectBufferAddress(buf);
  if (ptr == nullptr) return -1;
  const auto addr = reinterpret_cast<uintptr_t>(ptr);
  const auto mask = static_cast<uintptr_t>(alignment - 1);
  return static_cast<jint>((static_cast<uintptr_t>(alignment) - (addr & mask)) & mask);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setHostCallbackBridge(JNIEnv* env, jclass, jlong handle,
                                                                             jobject bridge) {
  AndroidSurface* s = owned_surface(handle);
  if (s == nullptr) return NV_RUNTIME_INVALID_ARG;
  NvRuntimeStatus st = s->session.clear_host_callbacks();
  if (st != NV_RUNTIME_OK) return status_of(*s, st);
  s->host_bridge.release(env);
  if (bridge == nullptr) return status_of(*s, NV_RUNTIME_OK);
  bool is_direct = false;
  if (jclass direct_cls = env->FindClass("io/github/nativeview/host/NativeRuntime$HostDirectCallbackBridge")) {
    is_direct = env->IsInstanceOf(bridge, direct_cls) == JNI_TRUE;
    env->DeleteLocalRef(direct_cls);
  }
  clear_exception(env);

  jclass cls = env->GetObjectClass(bridge);
  if (cls == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (cls != nullptr) env->DeleteLocalRef(cls);
    s->last_error = "failed resolving HostCallbackBridge class";
    return NV_RUNTIME_INVALID_ARG;
  }
  jmethodID invoke_mid = env->GetMethodID(
      cls, is_direct ? "invokeDirect" : "invoke",
      is_direct ? "(IIJLjava/nio/ByteBuffer;Ljava/nio/ByteBuffer;[I)I" : "(IIJ[B[[B)I");
  if (invoke_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    invoke_mid = nullptr;
  }
  jmethodID publish_mid = invoke_mid != nullptr
      ? env->GetMethodID(cls, is_direct ? "publishChannelDirect" : "publishChannel",
                         is_direct ? "(IILjava/nio/ByteBuffer;)I" : "(II[B)I")
      : nullptr;
  if (publish_mid == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    publish_mid = nullptr;
  }
  env->DeleteLocalRef(cls);
  if (invoke_mid == nullptr || publish_mid == nullptr) {
    s->last_error = is_direct
        ? "HostDirectCallbackBridge missing invokeDirect(...) or publishChannelDirect(...)"
        : "HostCallbackBridge missing invoke(int,int,long,byte[],byte[][]) or publishChannel(int,int,byte[])";
    return NV_RUNTIME_INVALID_ARG;
  }

  jobject global_target = env->NewGlobalRef(bridge);
  if (global_target == nullptr || env->ExceptionCheck()) {
    clear_exception(env);
    if (global_target != nullptr) env->DeleteGlobalRef(global_target);
    s->last_error = "out of memory binding HostCallbackBridge";
    return NV_RUNTIME_ERROR;
  }
  if (is_direct) {
    jclass buf_cls = env->FindClass("java/nio/Buffer");
    jmethodID clear_mid = (buf_cls != nullptr && !env->ExceptionCheck())
        ? env->GetMethodID(buf_cls, "clear", "()Ljava/nio/Buffer;")
        : nullptr;
    if (buf_cls != nullptr) env->DeleteLocalRef(buf_cls);
    if (clear_mid == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      env->DeleteGlobalRef(global_target);
      s->last_error = "failed resolving java.nio.Buffer.clear() for HostDirectCallbackBridge";
      return NV_RUNTIME_ERROR;
    }
    jobject local_empty = env->NewDirectByteBuffer(&kEmptyDirectByte, 0);
    jobject global_empty = (local_empty != nullptr && !env->ExceptionCheck()) ? env->NewGlobalRef(local_empty) : nullptr;
    if (local_empty != nullptr) env->DeleteLocalRef(local_empty);
    jintArray local_len = (global_empty != nullptr && !env->ExceptionCheck()) ? env->NewIntArray(1) : nullptr;
    jobject global_len = (local_len != nullptr && !env->ExceptionCheck()) ? env->NewGlobalRef(local_len) : nullptr;
    if (local_len != nullptr) env->DeleteLocalRef(local_len);
    if (global_empty == nullptr || global_len == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (global_empty != nullptr) env->DeleteGlobalRef(global_empty);
      if (global_len != nullptr) env->DeleteGlobalRef(global_len);
      env->DeleteGlobalRef(global_target);
      s->last_error = "out of memory binding HostDirectCallbackBridge buffers";
      return NV_RUNTIME_ERROR;
    }
    s->host_bridge.is_direct = true;
    s->host_bridge.buffer_clear_method = clear_mid;
    s->host_bridge.empty_direct_buf = global_empty;
    s->host_bridge.out_len_arr = static_cast<jintArray>(global_len);
  } else {
    jclass local_byte_arr = env->FindClass("[B");
    if (local_byte_arr == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (local_byte_arr != nullptr) env->DeleteLocalRef(local_byte_arr);
      env->DeleteGlobalRef(global_target);
      s->last_error = "out of memory resolving byte[] class for HostCallbackBridge";
      return NV_RUNTIME_ERROR;
    }
    jobject global_cls = env->NewGlobalRef(local_byte_arr);
    env->DeleteLocalRef(local_byte_arr);
    if (global_cls == nullptr || env->ExceptionCheck()) {
      clear_exception(env);
      if (global_cls != nullptr) env->DeleteGlobalRef(global_cls);
      env->DeleteGlobalRef(global_target);
      s->last_error = "out of memory binding HostCallbackBridge class ref";
      return NV_RUNTIME_ERROR;
    }
    s->host_bridge.byte_array_cls = static_cast<jclass>(global_cls);
  }
  s->host_bridge.target = global_target;
  s->host_bridge.invoke_method = invoke_mid;
  s->host_bridge.publish_method = publish_mid;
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

}  // namespace nv::android
