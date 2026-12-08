// Pure-Java Android WebAuth Direct-FFI leaf (JNI half of `io.github.nativeview.webauth.WebAuthNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <unordered_map>
#include <utility>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

jbyteArray to_jbytes(JNIEnv* env, std::string_view sv) noexcept {
  jbyteArray arr = env->NewByteArray(static_cast<jsize>(sv.size()));
  if (arr == nullptr) return nullptr;
  if (!sv.empty()) {
    env->SetByteArrayRegion(arr, 0, static_cast<jsize>(sv.size()), reinterpret_cast<const jbyte*>(sv.data()));
  }
  return arr;
}

class JavaWebAuthBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    can_auth_ = env->GetStaticMethodID(cls, "canAuthenticateFromNative", "()I");
    authenticate_ = env->GetStaticMethodID(cls, "authenticateFromNative", "(J[B[BZ)I");
    cancel_session_ = env->GetStaticMethodID(cls, "cancelSessionFromNative", "()I");
    cancel_ = env->GetStaticMethodID(cls, "cancelFromNative", "(J)V");
    if (can_auth_ == nullptr || authenticate_ == nullptr || cancel_session_ == nullptr || cancel_ == nullptr) {
      env->ExceptionClear();
      return false;
    }
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    return cls_ != nullptr;
  }

  int32_t can_authenticate() noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = can_auth_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    const jint rc = env->CallStaticIntMethod(cls, mid);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  int32_t start_authenticate(uint64_t request_id, const nv::hybrid::WebAuthRequest& req) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = authenticate_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    jbyteArray jurl = to_jbytes(env, req.url);
    jbyteArray jscheme = to_jbytes(env, req.callbackScheme);
    int32_t rc = NV_MOD_INTERNAL_ERROR;
    if (jurl != nullptr && jscheme != nullptr && !env->ExceptionCheck()) {
      rc = static_cast<int32_t>(env->CallStaticIntMethod(
          cls, mid, static_cast<jlong>(request_id), jurl, jscheme,
          req.ephemeralSession ? JNI_TRUE : JNI_FALSE));
    }
    if (jurl != nullptr) env->DeleteLocalRef(jurl);
    if (jscheme != nullptr) env->DeleteLocalRef(jscheme);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return rc;
  }

  int32_t cancel_session() noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = cancel_session_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    const jint rc = env->CallStaticIntMethod(cls, mid);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  void cancel(uint64_t request_id) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = cancel_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return;
    env->CallStaticVoidMethod(cls, mid, static_cast<jlong>(request_id));
    if (env->ExceptionCheck()) env->ExceptionClear();
  }

 private:
  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID can_auth_ = nullptr;
  jmethodID authenticate_ = nullptr;
  jmethodID cancel_session_ = nullptr;
  jmethodID cancel_ = nullptr;
};

struct PendingAuthEntry {
  std::shared_ptr<std::atomic<bool>> cancel_flag;
  std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done;
};

class AndroidJavaWebAuthHost final : public nv::hybrid::HybridWebAuthHost {
 public:
  bool canAuthenticate(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.can_authenticate();
    if (rc < 0) throw nv::host::DirectError(rc, "WebAuthNative.canAuthenticate failed");
    return rc == 1;
  }

  void authenticate(NvSurfaceToken /*surface*/, uint64_t request_id, const nv::hybrid::WebAuthRequest& request,
                    std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) override {
    if (!nv::web_auth_detail::validate_request(request)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid web-auth request");
    }
    auto flag = cancel_tracker.register_or_suppress(request_id);
    if (flag == nullptr) return;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      pending_[request_id] = PendingAuthEntry{flag, std::move(on_done)};
    }
    const int32_t rc = java.start_authenticate(request_id, request);
    if (rc != NV_MOD_OK) {
      std::optional<PendingAuthEntry> entry;
      {
        std::lock_guard<std::mutex> lock(pending_mu_);
        if (auto it = pending_.find(request_id); it != pending_.end() && it->second.cancel_flag == flag) {
          entry = std::move(it->second);
          pending_.erase(it);
        }
      }
      if (entry.has_value() && !cancel_tracker.finish_and_check_suppressed(request_id, flag)) {
        entry->on_done(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, nv::hybrid::WebAuthResult{});
      }
    }
  }

  void cancelSession(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.cancel_session();
    if (rc < 0) throw nv::host::DirectError(rc, "WebAuthNative.cancelSession failed");
  }

  void cancel(NvSurfaceToken /*surface*/, uint64_t request_id) override {
    cancel_tracker.cancel(request_id);
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      pending_.erase(request_id);
    }
    java.cancel(request_id);
  }

  void complete(uint64_t request_id, int32_t status, int32_t outcome_raw,
                std::optional<std::string> callback_url) noexcept {
    std::optional<PendingAuthEntry> entry;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      if (auto it = pending_.find(request_id); it != pending_.end()) {
        entry = std::move(it->second);
        pending_.erase(it);
      }
    }
    if (!entry.has_value()) return;
    if (cancel_tracker.finish_and_check_suppressed(request_id, entry->cancel_flag)) return;
    nv::hybrid::WebAuthResult res{};
    int32_t eff_status = status;
    if (eff_status == NV_MOD_OK) {
      if (outcome_raw == static_cast<int32_t>(nv::hybrid::WebAuthOutcome::Completed)) {
        res.outcome = nv::hybrid::WebAuthOutcome::Completed;
        res.callbackUrl = std::move(callback_url);
      } else if (outcome_raw == static_cast<int32_t>(nv::hybrid::WebAuthOutcome::Cancelled)) {
        res.outcome = nv::hybrid::WebAuthOutcome::Cancelled;
      } else {
        eff_status = NV_MOD_CODEC;
      }
    }
    try {
      entry->on_done(eff_status, std::move(res));
    } catch (...) {
    }
  }

  void cancel_all_pending() noexcept {
    std::vector<PendingAuthEntry> drained;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      drained.reserve(pending_.size());
      for (auto& [id, entry] : pending_) {
        (void)id;
        drained.push_back(std::move(entry));
      }
      pending_.clear();
    }
    for (auto& entry : drained) {
      try {
        nv::hybrid::WebAuthResult res{};
        res.outcome = nv::hybrid::WebAuthOutcome::Cancelled;
        entry.on_done(NV_MOD_OK, std::move(res));
      } catch (...) {
      }
    }
  }

  JavaWebAuthBridge java;
  nv::web_auth_detail::AuthCancelTracker cancel_tracker;

 private:
  std::mutex pending_mu_;
  std::unordered_map<uint64_t, PendingAuthEntry> pending_;
};

struct Provider {
  std::mutex lifecycle_mu;
  bool registered = false;
  AndroidJavaWebAuthHost host;
  nv::hybrid::WebAuthHostRegistration reg{host};
};

/// Process-lifetime singleton, intentionally leaked so static destructors never unregister host
/// ops after `libnv_runtime` teardown at process exit.
Provider& provider() noexcept {
  static Provider* const p = new Provider();
  return *p;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeRegister(JNIEnv* env, jclass cls) {
  const NvRuntimeApi* api = nv::host::jni::runtime_api_for_host_ops();
  if (api == nullptr) return NV_MOD_UNSUPPORTED;
  Provider& p = provider();
  if (!p.host.java.bind(env, cls)) return NV_MOD_INTERNAL_ERROR;
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (p.registered) return NV_MOD_OK;
  const int32_t rc = p.reg.register_with(api->register_host_ops, api->unregister_host_ops, &nv_runtime_register_wire_bridge);
  if (rc < 0) return rc;
  p.registered = true;
  return NV_MOD_OK;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeUnregister(JNIEnv*, jclass) {
  Provider& p = provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.reg.unregister();
  p.registered = false;
  p.host.cancel_all_pending();
}

JNIEXPORT void JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeCompleteAuth(
    JNIEnv* env, jclass, jlong request_id, jint status, jint outcome, jbyteArray callback_url) {
  std::optional<std::string> cb;
  if (callback_url != nullptr) {
    const jsize len = env->GetArrayLength(callback_url);
    if (len > 0) {
      std::string s(static_cast<size_t>(len), '\0');
      env->GetByteArrayRegion(callback_url, 0, len, reinterpret_cast<jbyte*>(s.data()));
      if (!env->ExceptionCheck()) {
        cb = std::move(s);
      } else {
        env->ExceptionClear();
      }
    }
  }
  provider().host.complete(static_cast<uint64_t>(request_id), static_cast<int32_t>(status),
                           static_cast<int32_t>(outcome), std::move(cb));
}

}  // extern "C"
