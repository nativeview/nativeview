// NV host runtime: the JNI half of a Java-implemented hybrid host (`<Cap>Native` static methods
// bound from `nativeRegister`), shared by every Android module leaf that forwards a hybrid spec to
// Java: static method calls from any thread, requests in flight to Java with cancellation, and the
// process-lifetime host-ops registration.
#pragma once

#include <jni.h>

#include <nv/generated/nv_abi.generated.h>
#include <nv/generated/nv_runtime_abi.generated.h>

#include <array>
#include <cstddef>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#include "jni.hpp"

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace nv::host::jni {

/// The bytes of a nullable `byte[]` as a string (`nullopt` for null, empty, or a failed read).
inline std::optional<std::string> optional_bytes(JNIEnv* env, jbyteArray bytes) {
  if (bytes == nullptr) return std::nullopt;
  const jsize len = env->GetArrayLength(bytes);
  if (len <= 0) return std::nullopt;
  std::string out(static_cast<size_t>(len), '\0');
  env->GetByteArrayRegion(bytes, 0, len, reinterpret_cast<jbyte*>(out.data()));
  if (env->ExceptionCheck()) {
    env->ExceptionClear();
    return std::nullopt;
  }
  return out;
}

/// Forwards a `(request_id, status, outcome, optional_bytes)` JNI completion onto `host.complete(...)`.
template <typename Host>
inline void complete_optional_bytes(
    Host& host, JNIEnv* env, jlong request_id, jint status, jint outcome, jbyteArray bytes) {
  host.complete(static_cast<uint64_t>(request_id), static_cast<int32_t>(status),
                static_cast<int32_t>(outcome), optional_bytes(env, bytes));
}

/// Static methods of one Java class, bound once (`nativeRegister`) and called from any thread
/// through that thread's env. Slot `i` is the `i`-th bound method.
template <size_t N>
class StaticMethods final {
 public:
  struct Spec {
    const char* name;
    const char* signature;
  };
  struct Target {
    JNIEnv* env;
    jclass cls;
    jmethodID mid;
  };

  /// Binds `specs` and a global ref to `cls`; true once bound (later calls are no-ops).
  bool bind(JNIEnv* env, jclass cls, const std::array<Spec, N>& specs) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    for (size_t i = 0; i < N; ++i) {
      mids_[i] = env->GetStaticMethodID(cls, specs[i].name, specs[i].signature);
      if (mids_[i] == nullptr) {
        env->ExceptionClear();
        return false;
      }
    }
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    return cls_ != nullptr;
  }

  /// The calling thread's env, the class and method `slot`: `NV_MOD_UNSUPPORTED` while unbound,
  /// `NV_MOD_INTERNAL_ERROR` without a usable env.
  int32_t target(size_t slot, Target& out) noexcept {
    JavaVM* vm = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      out.cls = cls_;
      out.mid = mids_[slot];
    }
    if (vm == nullptr || out.cls == nullptr || out.mid == nullptr) return NV_MOD_UNSUPPORTED;
    out.env = thread_env(vm);
    return out.env != nullptr ? NV_MOD_OK : NV_MOD_INTERNAL_ERROR;
  }

  /// Calls static `int slot()`; a thrown Java exception is `NV_MOD_INTERNAL_ERROR`.
  int32_t call_int(size_t slot) noexcept {
    Target t{};
    if (const int32_t rc = target(slot, t); rc != NV_MOD_OK) return rc;
    const jint rc = t.env->CallStaticIntMethod(t.cls, t.mid);
    if (t.env->ExceptionCheck()) {
      t.env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  /// Calls static `void slot(long requestId)`, dropping a thrown Java exception.
  void call_void(size_t slot, uint64_t request_id) noexcept {
    Target t{};
    if (target(slot, t) != NV_MOD_OK) return;
    t.env->CallStaticVoidMethod(t.cls, t.mid, static_cast<jlong>(request_id));
    if (t.env->ExceptionCheck()) t.env->ExceptionClear();
  }

 private:
  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  std::array<jmethodID, N> mids_{};
};

/// Requests in flight to Java, keyed by request id. `Tracker` (`register_or_suppress`,
/// `finish_and_check_suppressed`, `cancel`) suppresses completions of cancelled requests.
template <class Result, class Tracker>
class PendingRequests final {
 public:
  using Done = std::function<void(int32_t, Result)>;

  /// Tracks `on_done`, then runs `start()` (an `NV_MOD_*` status); a failed start completes the
  /// request with that status. A request cancelled before it started is dropped.
  template <class Start>
  void start(uint64_t request_id, Done on_done, Start&& start_fn) {
    auto flag = tracker_.register_or_suppress(request_id);
    if (flag == nullptr) return;
    {
      std::lock_guard<std::mutex> lock(mu_);
      pending_[request_id] = Entry{flag, std::move(on_done)};
    }
    const int32_t rc = start_fn();
    if (rc == NV_MOD_OK) return;
    std::optional<Entry> entry;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (auto it = pending_.find(request_id); it != pending_.end() && it->second.flag == flag) {
        entry = std::move(it->second);
        pending_.erase(it);
      }
    }
    if (entry.has_value() && !tracker_.finish_and_check_suppressed(request_id, flag)) {
      entry->on_done(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, Result{});
    }
  }

  /// Completes `request_id` (from Java) unless it was cancelled; callback exceptions are dropped.
  void finish(uint64_t request_id, int32_t status, Result result) noexcept {
    std::optional<Entry> entry;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (auto it = pending_.find(request_id); it != pending_.end()) {
        entry = std::move(it->second);
        pending_.erase(it);
      }
    }
    if (!entry.has_value() || tracker_.finish_and_check_suppressed(request_id, entry->flag)) return;
    try {
      entry->on_done(status, std::move(result));
    } catch (...) {
    }
  }

  /// Cancels `request_id`: its completion, if any, is never delivered.
  void cancel(uint64_t request_id) {
    tracker_.cancel(request_id);
    std::lock_guard<std::mutex> lock(mu_);
    pending_.erase(request_id);
  }

  /// Completes every pending request with `status` and a copy of `result` (host teardown).
  void finish_all(int32_t status, const Result& result) noexcept {
    std::vector<Entry> drained;
    {
      std::lock_guard<std::mutex> lock(mu_);
      drained.reserve(pending_.size());
      for (auto& [id, entry] : pending_) {
        (void)id;
        drained.push_back(std::move(entry));
      }
      pending_.clear();
    }
    for (auto& entry : drained) {
      try {
        entry.on_done(status, Result(result));
      } catch (...) {
      }
    }
  }

 private:
  using Flag = decltype(std::declval<Tracker&>().register_or_suppress(uint64_t{}));
  struct Entry {
    Flag flag;
    Done on_done;
  };

  Tracker tracker_;
  std::mutex mu_;
  std::unordered_map<uint64_t, Entry> pending_;
};

/// The process-lifetime registration of a JNI-bound hybrid host: `Host` exposes
/// `java.bind(env, cls)`, `Registration` is the generated `<Cap>HostRegistration`. Intentionally
/// leaked, so no static destructor unregisters host ops after `libnv_runtime` is gone at exit.
template <class Host, class Registration>
class HostProvider final {
 public:
  static HostProvider& instance() noexcept {
    static HostProvider* const p = new HostProvider();
    return *p;
  }

  Host host;

  /// `nativeRegister`: binds the Java class, then registers the host ops once; `on_registered`
  /// runs with the runtime API after a fresh registration.
  template <class OnRegistered>
  int32_t register_from(JNIEnv* env, jclass cls, OnRegistered&& on_registered) noexcept {
    const NvRuntimeApi* api = runtime_api_for_host_ops();
    if (api == nullptr) return NV_MOD_UNSUPPORTED;
    if (!host.java.bind(env, cls)) return NV_MOD_INTERNAL_ERROR;
    std::lock_guard<std::mutex> lock(lifecycle_mu_);
    if (registered_) return NV_MOD_OK;
    const int32_t rc =
        reg_.register_with(api->register_host_ops, api->unregister_host_ops, &nv_runtime_register_wire_bridge);
    if (rc < 0) return rc;
    on_registered(*api);
    registered_ = true;
    return NV_MOD_OK;
  }

  int32_t register_from(JNIEnv* env, jclass cls) noexcept {
    return register_from(env, cls, [](const NvRuntimeApi&) {});
  }

  /// `nativeUnregister`: runs `before` (e.g. failing pending requests), then unregisters.
  template <class Before>
  void unregister(Before&& before) noexcept {
    std::lock_guard<std::mutex> lock(lifecycle_mu_);
    if (!registered_) return;
    before();
    reg_.unregister();
    registered_ = false;
  }

  void unregister() noexcept {
    unregister([] {});
  }

 private:
  HostProvider() = default;

  std::mutex lifecycle_mu_;
  bool registered_ = false;
  Registration reg_{host};
};

}  // namespace nv::host::jni
