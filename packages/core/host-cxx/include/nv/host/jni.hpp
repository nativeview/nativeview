// NV host runtime: JNI helpers of the generated Android hybrid glue (`nv codegen hybrid`). Only
// JNI code includes this header (it needs `<jni.h>`); every helper is CheckJNI-clean.
#pragma once

#include <jni.h>

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <limits>
#include <memory>
#include <mutex>
#include <optional>
#include <span>
#include <stdexcept>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>

#include <nv/generated/nv_runtime_abi.generated.h>

#include "utf16.hpp"

namespace nv::host::jni {

/// Resolves the active `NvRuntimeApi` vtable and verifies `register_host_ops`/`unregister_host_ops`.
[[nodiscard]] inline const NvRuntimeApi* runtime_api_for_host_ops() noexcept {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NV_RUNTIME_ABI_VERSION || api->struct_size < sizeof(NvRuntimeApi) ||
      api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return nullptr;
  }
  return api;
}

/// Move-only RAII wrapper around a JNI local reference (`jobject`, `jclass`, `jstring`,
/// `jbyteArray`, ...) ensuring zero local-ref leaks on early returns or thrown exceptions.
template <typename T>
class JniLocalRef final {
 public:
  JniLocalRef() noexcept = default;
  JniLocalRef(JNIEnv* env, T ref) noexcept : env_(env), ref_(ref) {}
  ~JniLocalRef() noexcept { reset(); }

  JniLocalRef(const JniLocalRef&) = delete;
  JniLocalRef& operator=(const JniLocalRef&) = delete;

  JniLocalRef(JniLocalRef&& other) noexcept : env_(other.env_), ref_(other.ref_) {
    other.env_ = nullptr;
    other.ref_ = nullptr;
  }
  JniLocalRef& operator=(JniLocalRef&& other) noexcept {
    if (this != &other) {
      reset();
      env_ = other.env_;
      ref_ = other.ref_;
      other.env_ = nullptr;
      other.ref_ = nullptr;
    }
    return *this;
  }

  void reset(T next = nullptr) noexcept {
    if (env_ != nullptr && ref_ != nullptr) {
      env_->DeleteLocalRef(ref_);
    }
    ref_ = next;
  }

  [[nodiscard]] T get() const noexcept { return ref_; }
  [[nodiscard]] explicit operator bool() const noexcept { return ref_ != nullptr; }

 private:
  JNIEnv* env_ = nullptr;
  T ref_ = nullptr;
};

/// The bytes of a direct `ByteBuffer`, borrowed for the call. Throws for a null or non-direct
/// buffer (only a valid empty buffer is empty).
inline std::span<const uint8_t> direct_buffer_span(JNIEnv* env, jobject buffer) {
  if (buffer == nullptr) throw std::invalid_argument("null ByteBuffer");
  void* ptr = env->GetDirectBufferAddress(buffer);
  const jlong capacity = env->GetDirectBufferCapacity(buffer);
  if (capacity < 0 || (capacity > 0 && ptr == nullptr)) throw std::invalid_argument("ByteBuffer is not direct");
  if (static_cast<unsigned long long>(capacity) > std::numeric_limits<size_t>::max()) {
    throw std::length_error("ByteBuffer exceeds the address space");
  }
  return {static_cast<const uint8_t*>(ptr), static_cast<size_t>(capacity)};
}

/// The first `len` bytes of a reusable direct `ByteBuffer`, borrowed for the call. Throws if `len`
/// is negative, exceeds capacity, or `buffer` is non-direct (or null when `len > 0`).
inline std::span<const uint8_t> direct_buffer_span(JNIEnv* env, jobject buffer, jint len) {
  if (len < 0) throw std::invalid_argument("negative ByteBuffer length");
  if (len == 0) {
    if (buffer != nullptr && env->GetDirectBufferCapacity(buffer) < 0) {
      throw std::invalid_argument("ByteBuffer is not direct");
    }
    return {};
  }
  if (buffer == nullptr) throw std::invalid_argument("null ByteBuffer");
  void* ptr = env->GetDirectBufferAddress(buffer);
  const jlong capacity = env->GetDirectBufferCapacity(buffer);
  if (capacity < 0 || ptr == nullptr || static_cast<jlong>(len) > capacity) {
    throw std::invalid_argument("ByteBuffer is not direct or length exceeds capacity");
  }
  return {static_cast<const uint8_t*>(ptr), static_cast<size_t>(len)};
}

/// A new `byte[]` holding `data`, or `nullptr` with a pending Java exception.
inline jbyteArray to_jbyte_array(JNIEnv* env, std::span<const uint8_t> data) {
  if (data.size() > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
    throw std::length_error("result exceeds a Java array");
  }
  const auto len = static_cast<jsize>(data.size());
  jbyteArray array = env->NewByteArray(len);
  if (array == nullptr || env->ExceptionCheck()) {
    if (array != nullptr) env->DeleteLocalRef(array);
    return nullptr;
  }
  if (len > 0) {
    env->SetByteArrayRegion(array, 0, len, reinterpret_cast<const jbyte*>(data.data()));
    if (env->ExceptionCheck()) {
      env->DeleteLocalRef(array);
      return nullptr;
    }
  }
  return array;
}

/// A Java string as UTF-8, read as UTF-16 code units (never Modified UTF-8, so NUL and
/// supplementary characters survive). Throws for null and for a lone surrogate.
inline std::string utf8_of(JNIEnv* env, jstring s) {
  if (s == nullptr) throw std::invalid_argument("null String");
  const jsize len = env->GetStringLength(s);
  if (len <= 0) return {};
  std::u16string units(static_cast<size_t>(len), u'\0');
  env->GetStringRegion(s, 0, len, reinterpret_cast<jchar*>(units.data()));
  if (env->ExceptionCheck()) throw std::runtime_error("GetStringRegion failed");
  std::optional<std::string> utf8 = utf16_to_utf8(units);
  if (!utf8) throw std::invalid_argument("String holds a lone surrogate");
  return std::move(*utf8);
}

/// A new Java string of UTF-8 `s` (through UTF-16, never Modified UTF-8), or `nullptr` with a
/// pending Java exception. Throws when `s` is not UTF-8.
inline jstring java_string(JNIEnv* env, std::string_view s) {
  const std::optional<std::u16string> units = utf8_to_utf16(s);
  if (!units) throw std::runtime_error("result is not valid UTF-8");
  if (units->size() > static_cast<size_t>(std::numeric_limits<jsize>::max())) {
    throw std::length_error("result exceeds a Java string");
  }
  jstring out = env->NewString(reinterpret_cast<const jchar*>(units->data()), static_cast<jsize>(units->size()));
  if (out == nullptr || env->ExceptionCheck()) {
    if (out != nullptr) env->DeleteLocalRef(out);
    return nullptr;
  }
  return out;
}

/// Raises `IllegalStateException(msg)` unless a Java exception is already pending (it wins).
/// Constructs the exception with a UTF-16 `jstring` (`NewString` + `<init>(String)`) so
/// supplementary characters never reach `ThrowNew`'s Modified UTF-8 parser (ART CheckJNI rejects
/// 4-byte sequences there; `msg` is NUL-terminated, so it holds no NUL). A message that is not
/// UTF-8 keeps its valid text, with U+FFFD for each ill-formed sequence. If building the message or
/// exception fails, a JVM-raised error (`OutOfMemoryError`) stays pending; only a silent failure
/// falls back to an ASCII `ThrowNew`.
inline void throw_java_exception(JNIEnv* env, const char* msg) noexcept {
  if (env->ExceptionCheck()) return;
  jclass cls = env->FindClass("java/lang/IllegalStateException");
  if (cls == nullptr) return;  // `FindClass` raised (e.g. `OutOfMemoryError`)
  const char* text = msg != nullptr ? msg : "NV hybrid call failed";
  bool thrown = false;
  try {
    const std::u16string units = utf8_to_utf16_lossy(text);
    jstring jmsg = units.size() <= static_cast<size_t>(std::numeric_limits<jsize>::max())
                       ? env->NewString(reinterpret_cast<const jchar*>(units.data()), static_cast<jsize>(units.size()))
                       : nullptr;
    if (jmsg != nullptr && !env->ExceptionCheck()) {
      jmethodID ctor = env->GetMethodID(cls, "<init>", "(Ljava/lang/String;)V");
      if (ctor != nullptr && !env->ExceptionCheck()) {
        jobject exc = env->NewObject(cls, ctor, jmsg);
        if (exc != nullptr && !env->ExceptionCheck()) {
          thrown = env->Throw(static_cast<jthrowable>(exc)) == 0;
        }
        if (exc != nullptr) env->DeleteLocalRef(exc);
      }
    }
    if (jmsg != nullptr) env->DeleteLocalRef(jmsg);
  } catch (...) {
    // `std::bad_alloc` building the message: fall back to an ASCII `ThrowNew` below.
  }
  if (!thrown && !env->ExceptionCheck()) {
    env->ThrowNew(cls, "NV hybrid call failed");
  }
  env->DeleteLocalRef(cls);
}

namespace detail {
inline jint attach_current_thread(
    JavaVM* vm, JNIEnv** env, jint (JavaVM::*fn)(void**, void*)) noexcept {
  void* raw = nullptr;
  const jint rc = (vm->*fn)(&raw, nullptr);
  *env = static_cast<JNIEnv*>(raw);
  return rc;
}

inline jint attach_current_thread(
    JavaVM* vm, JNIEnv** env, jint (JavaVM::*fn)(JNIEnv**, void*)) noexcept {
  return (vm->*fn)(env, nullptr);
}
}  // namespace detail

/// JNI env of the current thread for callbacks from native (runtime) threads: an unattached
/// thread is attached ONCE, as a daemon (it never keeps the JVM alive), and detached when it
/// exits, never per call. Returns `nullptr` when the VM is unusable (e.g. `JNI_EVERSION`).
inline JNIEnv* thread_env(JavaVM* vm) noexcept {
  if (vm == nullptr) return nullptr;
  void* raw = nullptr;
  const jint rc = vm->GetEnv(&raw, JNI_VERSION_1_6);
  if (rc == JNI_OK) return static_cast<JNIEnv*>(raw);
  if (rc != JNI_EDETACHED) return nullptr;
  struct ThreadAttachment {
    JavaVM* vm = nullptr;
    ~ThreadAttachment() {
      if (vm != nullptr) (void)vm->DetachCurrentThread();
    }
  };
  thread_local ThreadAttachment attachment;
  JNIEnv* env = nullptr;
  if (detail::attach_current_thread(vm, &env, &JavaVM::AttachCurrentThreadAsDaemon) != JNI_OK) return nullptr;
  attachment.vm = vm;
  return env;
}

/// RAII `JNIEnv*` attachment guard for arbitrary native threads invoking JVM host callbacks.
/// Detaches automatically on scope exit only when this guard performed the attachment.
class JniEnvGuard {
 public:
  explicit JniEnvGuard(JavaVM* vm) noexcept : vm_(vm) {
    if (vm_ == nullptr) return;
    void* raw = nullptr;
    const jint rc = vm_->GetEnv(&raw, JNI_VERSION_1_6);
    if (rc == JNI_OK) {
      env_ = static_cast<JNIEnv*>(raw);
    } else if (rc == JNI_EDETACHED) {
      if (detail::attach_current_thread(vm_, &env_, &JavaVM::AttachCurrentThread) == JNI_OK) {
        attached_ = true;
      } else {
        env_ = nullptr;
      }
    }
  }

  ~JniEnvGuard() noexcept {
    if (attached_ && vm_ != nullptr) {
      vm_->DetachCurrentThread();
    }
  }

  JniEnvGuard(const JniEnvGuard&) = delete;
  JniEnvGuard& operator=(const JniEnvGuard&) = delete;

  [[nodiscard]] JNIEnv* env() const noexcept { return env_; }
  [[nodiscard]] explicit operator bool() const noexcept { return env_ != nullptr; }

 private:
  JavaVM* vm_ = nullptr;
  JNIEnv* env_ = nullptr;
  bool attached_ = false;
};

}  // namespace nv::host::jni
