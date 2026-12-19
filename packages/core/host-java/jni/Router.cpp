// Host-side JNI invoke, cancellation, and event-observer bridge over `NvRuntimeApi` v8.
#include "Surface.hpp"

#include <limits>
#include <mutex>
#include <unordered_map>
#include <vector>

namespace nv::android {

namespace {

struct JniAsyncEntry {
  JavaVM* jvm = nullptr;
  jobject completion_ref = nullptr;
  jmethodID on_complete_mid = nullptr;
  bool is_direct = false;
};

jmethodID cached_interface_mid(JNIEnv* env, std::atomic<jmethodID>& cache, const char* class_name,
                               const char* method_name, const char* sig, jobject fallback_obj) noexcept {
  jmethodID mid = cache.load(std::memory_order_acquire);
  if (mid != nullptr) return mid;
  jclass cls = env->FindClass(class_name);
  if (cls == nullptr || clear_exception(env)) {
    if (cls != nullptr) env->DeleteLocalRef(cls);
    cls = fallback_obj != nullptr ? env->GetObjectClass(fallback_obj) : nullptr;
    if (cls == nullptr || clear_exception(env)) return nullptr;
    mid = env->GetMethodID(cls, method_name, sig);
    env->DeleteLocalRef(cls);
    return clear_exception(env) ? nullptr : mid;
  }
  mid = env->GetMethodID(cls, method_name, sig);
  env->DeleteLocalRef(cls);
  if (mid == nullptr || clear_exception(env)) return nullptr;
  cache.store(mid, std::memory_order_release);
  return mid;
}

std::atomic<jmethodID> g_complete_bytes_mid{nullptr};
std::atomic<jmethodID> g_complete_direct_mid{nullptr};
std::atomic<jmethodID> g_event_bytes_mid{nullptr};
std::atomic<jmethodID> g_event_direct_mid{nullptr};

/// Process-wide mutex-guarded integer-token table for in-flight JNI async calls.
/// Passing opaque monotonic `uintptr_t` handles (never raw heap pointers) eliminates double-free
/// and UAF races between `on_jni_host_invoke_complete`, sync returns, and error paths.
class JniAsyncTable final {
 public:
  static JniAsyncTable& global() noexcept {
    static auto* const kInstance = new JniAsyncTable();
    return *kInstance;
  }

  void* insert(JniAsyncEntry entry) {
    std::lock_guard<std::mutex> lock(mu_);
    uintptr_t id = next_id_++;
    if (id == 0u) id = next_id_++;
    while (entries_.find(id) != entries_.end()) {
      id = next_id_++;
      if (id == 0u) id = next_id_++;
    }
    entries_.emplace(id, entry);
    return reinterpret_cast<void*>(id);
  }

  bool take(void* raw_token, JniAsyncEntry& out) noexcept {
    if (raw_token == nullptr) return false;
    const uintptr_t id = reinterpret_cast<uintptr_t>(raw_token);
    std::lock_guard<std::mutex> lock(mu_);
    auto it = entries_.find(id);
    if (it == entries_.end()) return false;
    out = it->second;
    entries_.erase(it);
    return true;
  }

 private:
  std::mutex mu_;
  uintptr_t next_id_ = 1u;
  std::unordered_map<uintptr_t, JniAsyncEntry> entries_;
};

/// RAII cleanup guard ensuring a pre-registered `JniAsyncTable` entry and its `GlobalRef` are
/// released if `invokeHostServiceAsync` exits early (e.g., `with_byte_array_span` failure).
struct JniAsyncGuard {
  JNIEnv* env;
  void* token;
  bool armed;

  void release() noexcept {
    if (!armed || token == nullptr) return;
    armed = false;
    JniAsyncEntry entry{};
    if (JniAsyncTable::global().take(token, entry) && entry.completion_ref != nullptr &&
        env != nullptr) {
      env->DeleteGlobalRef(entry.completion_ref);
    }
  }

  ~JniAsyncGuard() noexcept { release(); }
};

struct OwnedBufGuard {
  NvOwnedBuf buf;
  ~OwnedBufGuard() noexcept {
    if (buf.release != nullptr) buf.release(buf.release_ctx);
  }
};

void on_jni_host_invoke_complete(void* raw_ctx, NvHostRequestId req_id, int32_t status,
                                 NvOwnedBuf payload) noexcept {
  OwnedBufGuard buf_guard{payload};
  JniAsyncEntry entry{};
  if (!JniAsyncTable::global().take(raw_ctx, entry)) return;
  if (entry.jvm == nullptr || entry.completion_ref == nullptr || entry.on_complete_mid == nullptr) {
    return;
  }
  const bool oversized = payload.len > static_cast<size_t>(std::numeric_limits<jsize>::max());
  const jsize jlen = oversized ? 0 : static_cast<jsize>(payload.len);
  const int32_t final_status = oversized ? NV_HOST_INTERNAL_ERROR : status;
  try {
    with_env(entry.jvm, [&](JNIEnv* env) {
      if (entry.is_direct) {
        jobject jbuf = nullptr;
        bool buf_ok = true;
        if (jlen > 0 && payload.ptr != nullptr) {
          jbuf = env->NewDirectByteBuffer(const_cast<uint8_t*>(payload.ptr), jlen);
          if (jbuf == nullptr || clear_exception(env)) {
            buf_ok = false;
          }
        }
        if (buf_ok) {
          env->CallVoidMethod(entry.completion_ref, entry.on_complete_mid,
                              static_cast<jlong>(req_id), static_cast<jint>(final_status), jbuf);
          clear_exception(env);
        } else {
          env->CallVoidMethod(entry.completion_ref, entry.on_complete_mid,
                              static_cast<jlong>(req_id), static_cast<jint>(NV_HOST_INTERNAL_ERROR),
                              nullptr);
          clear_exception(env);
        }
        if (jbuf != nullptr) env->DeleteLocalRef(jbuf);
        env->DeleteGlobalRef(entry.completion_ref);
        return;
      }
      jbyteArray jpay = env->NewByteArray(jlen);
      if (jpay != nullptr && !clear_exception(env)) {
        if (jlen > 0 && payload.ptr != nullptr) {
          env->SetByteArrayRegion(jpay, 0, jlen, reinterpret_cast<const jbyte*>(payload.ptr));
        }
        if (!clear_exception(env)) {
          env->CallVoidMethod(entry.completion_ref, entry.on_complete_mid,
                              static_cast<jlong>(req_id), static_cast<jint>(final_status), jpay);
          clear_exception(env);
        } else {
          env->CallVoidMethod(entry.completion_ref, entry.on_complete_mid,
                              static_cast<jlong>(req_id), static_cast<jint>(NV_HOST_INTERNAL_ERROR),
                              nullptr);
          clear_exception(env);
        }
        env->DeleteLocalRef(jpay);
      } else {
        clear_exception(env);
        env->CallVoidMethod(entry.completion_ref, entry.on_complete_mid,
                            static_cast<jlong>(req_id), static_cast<jint>(NV_HOST_INTERNAL_ERROR),
                            nullptr);
        clear_exception(env);
      }
      env->DeleteGlobalRef(entry.completion_ref);
    });
  } catch (...) {
  }
}

void on_jni_host_event(void* raw_ctx, NvHostServiceId service_id, uint32_t event_id, uint32_t flags,
                       NvOwnedBuf payload) noexcept {
  OwnedBufGuard buf_guard{payload};
  auto* s = static_cast<AndroidSurface*>(raw_ctx);
  if (s == nullptr || s->jvm == nullptr) return;
  if (payload.len > static_cast<size_t>(std::numeric_limits<jsize>::max())) return;
  std::shared_ptr<JavaHostEventListener::Target> target;
  {
    std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
    target = s->host_event_listener.current;
  }
  if (!target || target->global_ref == nullptr || target->on_event_method == nullptr) return;
  const jsize jlen = static_cast<jsize>(payload.len);
  try {
    with_env(s->jvm, [&](JNIEnv* env) {
      if (target->is_direct) {
        jobject jbuf = nullptr;
        if (jlen > 0 && payload.ptr != nullptr) {
          jbuf = env->NewDirectByteBuffer(const_cast<uint8_t*>(payload.ptr), jlen);
          if (jbuf == nullptr || clear_exception(env)) return;
        }
        env->CallVoidMethod(target->global_ref, target->on_event_method,
                            static_cast<jint>(service_id), static_cast<jint>(event_id),
                            static_cast<jint>(flags), jbuf);
        clear_exception(env);
        if (jbuf != nullptr) env->DeleteLocalRef(jbuf);
        return;
      }
      jbyteArray jpay = env->NewByteArray(jlen);
      if (jpay == nullptr || clear_exception(env)) return;
      if (jlen > 0 && payload.ptr != nullptr) {
        env->SetByteArrayRegion(jpay, 0, jlen, reinterpret_cast<const jbyte*>(payload.ptr));
      }
      if (!clear_exception(env)) {
        env->CallVoidMethod(target->global_ref, target->on_event_method,
                            static_cast<jint>(service_id), static_cast<jint>(event_id),
                            static_cast<jint>(flags), jpay);
        clear_exception(env);
      }
      env->DeleteLocalRef(jpay);
    });
  } catch (...) {
  }
}

bool store_reply_array(JNIEnv* env, jobjectArray out_reply, const uint8_t* ptr, size_t len) {
  if (len > static_cast<size_t>(std::numeric_limits<jsize>::max())) return false;
  if (out_reply == nullptr || env->GetArrayLength(out_reply) < 1) return true;
  jbyteArray arr = env->NewByteArray(static_cast<jsize>(len));
  if (arr == nullptr || clear_exception(env)) return false;
  if (len > 0u && ptr != nullptr) {
    env->SetByteArrayRegion(arr, 0, static_cast<jsize>(len), reinterpret_cast<const jbyte*>(ptr));
  }
  bool ok = !clear_exception(env);
  if (ok) {
    env->SetObjectArrayElement(out_reply, 0, arr);
    ok = !clear_exception(env);
  }
  env->DeleteLocalRef(arr);
  return ok;
}

constexpr size_t kJniHostStackCap = 4096u;
constexpr int kJniMaxBufferRetries = 3;

int32_t retry_host_buffer_too_small(JNIEnv* env, const AndroidSurface* s, uint64_t owner_tag,
                                    uint32_t service_id, uint32_t method_id,
                                    std::span<const uint8_t> req_bytes, size_t initial_need,
                                    jobjectArray out_reply) {
  size_t need = initial_need;
  for (int attempt = 0; attempt < kJniMaxBufferRetries; ++attempt) {
    if (need == 0u || need > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
      return NV_HOST_INTERNAL_ERROR;
    }
    std::vector<uint8_t> heap_buf(need);
    size_t retry_len = 0u;
    const int32_t rc = s->session.invoke_host_service(
        owner_tag, service_id, method_id, req_bytes, heap_buf, &retry_len);
    if (rc == NV_HOST_OK) {
      return store_reply_array(env, out_reply, heap_buf.data(), retry_len) ? NV_HOST_OK
                                                                           : NV_HOST_INTERNAL_ERROR;
    }
    if (rc != NV_HOST_BUFFER_TOO_SMALL) {
      return rc;
    }
    need = retry_len;
  }
  return NV_HOST_INTERNAL_ERROR;
}

jint install_host_event_listener(JNIEnv* env, jlong handle, jobject listener, bool is_direct) noexcept {
  try {
    AndroidSurface* s = surface_of(handle);
    if (s == nullptr) return NV_RUNTIME_INVALID_ARG;

    std::shared_ptr<JavaHostEventListener::Target> next;
    if (listener != nullptr) {
      jmethodID mid = is_direct
                          ? cached_interface_mid(
                                env, g_event_direct_mid,
                                "io/github/nativeview/host/NativeRuntime$HostDirectEventListener",
                                "onEvent", "(IIILjava/nio/ByteBuffer;)V", listener)
                          : cached_interface_mid(
                                env, g_event_bytes_mid,
                                "io/github/nativeview/host/NativeRuntime$HostEventListener",
                                "onEvent", "(III[B)V", listener);
      if (mid == nullptr) return NV_RUNTIME_INVALID_ARG;
      jobject gref = env->NewGlobalRef(listener);
      if (gref == nullptr || clear_exception(env)) return NV_RUNTIME_ERROR;
      next = std::make_shared<JavaHostEventListener::Target>();
      next->jvm = s->jvm;
      next->global_ref = gref;
      next->on_event_method = mid;
      next->is_direct = is_direct;
    }

    std::shared_ptr<JavaHostEventListener::Target> old;
    {
      std::lock_guard<std::mutex> lock(s->host_event_listener.mu);
      if (s->host_event_listener.destroyed) return NV_RUNTIME_INVALID_ARG;
      old = std::exchange(s->host_event_listener.current, std::move(next));
      ++s->host_event_listener.gen;
    }

    const auto me = std::this_thread::get_id();
    NvRuntimeStatus last_status = NV_RUNTIME_OK;
    for (;;) {
      bool want = false;
      uint64_t target_gen = 0u;
      {
        std::unique_lock<std::mutex> lock(s->host_event_listener.mu);
        while (s->host_event_listener.sync_in_progress) {
          if (s->host_event_listener.sync_thread == me) return static_cast<jint>(last_status);
          s->host_event_listener.cv.wait(lock);
        }
        if (s->host_event_listener.synced_gen == s->host_event_listener.gen) break;
        s->host_event_listener.sync_in_progress = true;
        s->host_event_listener.sync_thread = me;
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
  } catch (...) {
    return NV_RUNTIME_ERROR;
  }
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostService(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jbyteArray request, jobjectArray out_reply) {
  try {
    const AndroidSurface* s = surface_of(handle);
    if (s == nullptr) return NV_HOST_INVALID_ARG;
    return with_byte_array_span(
        env, request,
        [&](std::span<const uint8_t> req_bytes) -> int32_t {
          uint8_t stack_buf[kJniHostStackCap];
          size_t out_len = 0u;
          const int32_t rc = s->session.invoke_host_service(
              static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
              static_cast<uint32_t>(method_id), req_bytes,
              std::span<uint8_t>(stack_buf, sizeof(stack_buf)), &out_len);
          if (rc == NV_HOST_OK) {
            return store_reply_array(env, out_reply, stack_buf, out_len) ? NV_HOST_OK
                                                                         : NV_HOST_INTERNAL_ERROR;
          }
          if (rc == NV_HOST_BUFFER_TOO_SMALL) {
            return retry_host_buffer_too_small(
                env, s, static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
                static_cast<uint32_t>(method_id), req_bytes, out_len, out_reply);
          }
          if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
            (void)store_reply_array(env, out_reply, stack_buf, out_len);
          }
          return rc;
        },
        NV_HOST_INVALID_ARG);
  } catch (...) {
    return NV_HOST_INTERNAL_ERROR;
  }
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostServiceDirect(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jobject request_buf, jint req_len, jobject out_buf, jint out_cap, jintArray out_len_arr) {
  try {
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
    if (out_len > static_cast<size_t>(std::numeric_limits<jint>::max())) {
      write_out(env, out_len_arr, 0);
      return NV_HOST_INTERNAL_ERROR;
    }
    write_out(env, out_len_arr, static_cast<jint>(out_len));
    return static_cast<jint>(rc);
  } catch (...) {
    return NV_HOST_INTERNAL_ERROR;
  }
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostServiceAsyncDirect(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jobject request_buf, jint req_len, jobject out_buf, jint out_cap, jintArray out_len_arr,
    jlongArray out_req_id, jobject completion) {
  try {
    const AndroidSurface* s = surface_of(handle);
    if (s == nullptr || s->jvm == nullptr || out_cap < 0) return NV_HOST_INVALID_ARG;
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
    void* ctx_token = nullptr;
    if (completion != nullptr) {
      jmethodID mid = cached_interface_mid(
          env, g_complete_direct_mid,
          "io/github/nativeview/host/NativeRuntime$HostInvokeDirectCompletion", "onComplete",
          "(JILjava/nio/ByteBuffer;)V", completion);
      if (mid == nullptr) return NV_HOST_INVALID_ARG;
      jobject gref = env->NewGlobalRef(completion);
      if (gref == nullptr || clear_exception(env)) return NV_HOST_INTERNAL_ERROR;
      ctx_token = JniAsyncTable::global().insert(JniAsyncEntry{s->jvm, gref, mid, true});
    }
    JniAsyncGuard guard{env, ctx_token, ctx_token != nullptr};
    size_t out_len = 0u;
    uint64_t req_id = 0u;
    const int32_t rc = s->session.invoke_host_service(
        static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
        static_cast<uint32_t>(method_id), req_span,
        std::span<uint8_t>(out_ptr, static_cast<size_t>(out_cap)), &out_len, &req_id,
        ctx_token != nullptr ? &on_jni_host_invoke_complete : nullptr, ctx_token);
    if (rc == NV_HOST_PENDING) {
      guard.armed = false;
      if (out_req_id != nullptr && env->GetArrayLength(out_req_id) >= 1) {
        const jlong v = static_cast<jlong>(req_id);
        env->SetLongArrayRegion(out_req_id, 0, 1, &v);
        clear_exception(env);
      }
      return NV_HOST_PENDING;
    }
    guard.release();
    if (out_len > static_cast<size_t>(std::numeric_limits<jint>::max())) {
      write_out(env, out_len_arr, 0);
      return NV_HOST_INTERNAL_ERROR;
    }
    write_out(env, out_len_arr, static_cast<jint>(out_len));
    return static_cast<jint>(rc);
  } catch (...) {
    return NV_HOST_INTERNAL_ERROR;
  }
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_invokeHostServiceAsync(
    JNIEnv* env, jclass, jlong handle, jlong owner_tag, jint service_id, jint method_id,
    jbyteArray request, jobjectArray out_reply, jlongArray out_req_id, jobject completion) {
  try {
    const AndroidSurface* s = surface_of(handle);
    if (s == nullptr || s->jvm == nullptr) return NV_HOST_INVALID_ARG;
    void* ctx_token = nullptr;
    if (completion != nullptr) {
      jmethodID mid = cached_interface_mid(
          env, g_complete_bytes_mid, "io/github/nativeview/host/NativeRuntime$HostInvokeCompletion",
          "onComplete", "(JI[B)V", completion);
      if (mid == nullptr) return NV_HOST_INVALID_ARG;
      jobject gref = env->NewGlobalRef(completion);
      if (gref == nullptr || clear_exception(env)) return NV_HOST_INTERNAL_ERROR;
      ctx_token = JniAsyncTable::global().insert(JniAsyncEntry{s->jvm, gref, mid, false});
    }
    JniAsyncGuard guard{env, ctx_token, ctx_token != nullptr};
    const jint result = with_byte_array_span(
        env, request,
        [&](std::span<const uint8_t> req_bytes) -> int32_t {
          uint8_t stack_buf[kJniHostStackCap];
          size_t out_len = 0u;
          uint64_t req_id = 0u;
          const int32_t rc = s->session.invoke_host_service(
              static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
              static_cast<uint32_t>(method_id), req_bytes,
              std::span<uint8_t>(stack_buf, sizeof(stack_buf)), &out_len, &req_id,
              ctx_token != nullptr ? &on_jni_host_invoke_complete : nullptr, ctx_token);
          if (rc == NV_HOST_PENDING) {
            guard.armed = false;
            if (out_req_id != nullptr && env->GetArrayLength(out_req_id) >= 1) {
              const jlong v = static_cast<jlong>(req_id);
              env->SetLongArrayRegion(out_req_id, 0, 1, &v);
              clear_exception(env);
            }
            return NV_HOST_PENDING;
          }
          guard.release();
          if (rc == NV_HOST_OK) {
            return store_reply_array(env, out_reply, stack_buf, out_len) ? NV_HOST_OK
                                                                         : NV_HOST_INTERNAL_ERROR;
          }
          if (rc == NV_HOST_BUFFER_TOO_SMALL) {
            return retry_host_buffer_too_small(
                env, s, static_cast<uint64_t>(owner_tag), static_cast<uint32_t>(service_id),
                static_cast<uint32_t>(method_id), req_bytes, out_len, out_reply);
          }
          if (rc == NV_HOST_SCHEMA_MISMATCH && out_len > 0u) {
            (void)store_reply_array(env, out_reply, stack_buf, out_len);
          }
          return rc;
        },
        NV_HOST_INVALID_ARG);
    return result;
  } catch (...) {
    return NV_HOST_INTERNAL_ERROR;
  }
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
  return install_host_event_listener(env, handle, listener, false);
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_host_NativeRuntime_setHostDirectEventCallback(
    JNIEnv* env, jclass, jlong handle, jobject listener) {
  return install_host_event_listener(env, handle, listener, true);
}

}  // extern "C"

}  // namespace nv::android
