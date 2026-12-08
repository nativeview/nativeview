// Pure-Java Android Share Direct-FFI leaf (JNI half of `io.github.nativeview.share.ShareNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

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

jbyteArray to_jbytes_or_null(JNIEnv* env, const std::optional<std::string>& opt) noexcept {
  if (!opt.has_value()) return nullptr;
  const auto& s = *opt;
  jbyteArray arr = env->NewByteArray(static_cast<jsize>(s.size()));
  if (arr == nullptr) return nullptr;
  if (!s.empty()) {
    env->SetByteArrayRegion(arr, 0, static_cast<jsize>(s.size()), reinterpret_cast<const jbyte*>(s.data()));
  }
  return arr;
}

class JavaShareBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    can_share_ = env->GetStaticMethodID(cls, "canShareFromNative", "()I");
    share_ = env->GetStaticMethodID(cls, "shareFromNative", "(J[B[B[B[[B[B)I");
    cancel_ = env->GetStaticMethodID(cls, "cancelFromNative", "(J)V");
    if (can_share_ == nullptr || share_ == nullptr || cancel_ == nullptr) {
      env->ExceptionClear();
      return false;
    }
    jclass local_byte_arr = env->FindClass("[B");
    if (local_byte_arr == nullptr) {
      env->ExceptionClear();
      return false;
    }
    byte_arr_cls_ = static_cast<jclass>(env->NewGlobalRef(local_byte_arr));
    env->DeleteLocalRef(local_byte_arr);
    if (byte_arr_cls_ == nullptr) return false;
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    if (cls_ == nullptr) {
      env->DeleteGlobalRef(byte_arr_cls_);
      byte_arr_cls_ = nullptr;
      return false;
    }
    return true;
  }

  int32_t can_share() noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = can_share_;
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

  int32_t start_share(uint64_t request_id, const nv::hybrid::SharePayload& payload) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jclass byte_arr_cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      byte_arr_cls = byte_arr_cls_;
      mid = share_;
    }
    if (vm == nullptr || cls == nullptr || byte_arr_cls == nullptr || mid == nullptr) {
      return NV_MOD_UNSUPPORTED;
    }
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;

    jbyteArray jtitle = to_jbytes_or_null(env, payload.title);
    jbyteArray jtext = to_jbytes_or_null(env, payload.text);
    jbyteArray jurl = to_jbytes_or_null(env, payload.url);
    jbyteArray jsubject = to_jbytes_or_null(env, payload.subject);
    jobjectArray jfiles = nullptr;
    bool ok = !env->ExceptionCheck() &&
              (!payload.title.has_value() || jtitle != nullptr) &&
              (!payload.text.has_value() || jtext != nullptr) &&
              (!payload.url.has_value() || jurl != nullptr) &&
              (!payload.subject.has_value() || jsubject != nullptr);
    if (ok && !payload.filePaths.empty()) {
      jfiles = env->NewObjectArray(static_cast<jsize>(payload.filePaths.size()), byte_arr_cls, nullptr);
      ok = jfiles != nullptr && !env->ExceptionCheck();
      for (size_t i = 0u; ok && i < payload.filePaths.size(); ++i) {
        const auto& fp = payload.filePaths[i];
        jbyteArray jfp = env->NewByteArray(static_cast<jsize>(fp.size()));
        if (jfp == nullptr) {
          ok = false;
          break;
        }
        if (!fp.empty()) {
          env->SetByteArrayRegion(jfp, 0, static_cast<jsize>(fp.size()), reinterpret_cast<const jbyte*>(fp.data()));
        }
        env->SetObjectArrayElement(jfiles, static_cast<jsize>(i), jfp);
        env->DeleteLocalRef(jfp);
        if (env->ExceptionCheck()) ok = false;
      }
    }

    int32_t rc = NV_MOD_INTERNAL_ERROR;
    if (ok) {
      rc = static_cast<int32_t>(env->CallStaticIntMethod(
          cls, mid, static_cast<jlong>(request_id), jtitle, jtext, jurl, jfiles, jsubject));
    }
    if (jtitle != nullptr) env->DeleteLocalRef(jtitle);
    if (jtext != nullptr) env->DeleteLocalRef(jtext);
    if (jurl != nullptr) env->DeleteLocalRef(jurl);
    if (jfiles != nullptr) env->DeleteLocalRef(jfiles);
    if (jsubject != nullptr) env->DeleteLocalRef(jsubject);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return rc;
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
  jclass byte_arr_cls_ = nullptr;
  jmethodID can_share_ = nullptr;
  jmethodID share_ = nullptr;
  jmethodID cancel_ = nullptr;
};

struct PendingShareEntry {
  std::shared_ptr<std::atomic<bool>> cancel_flag;
  std::function<void(int32_t, nv::hybrid::ShareResult)> on_done;
};

class AndroidJavaShareHost final : public nv::hybrid::HybridShareHost {
 public:
  bool canShare(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.can_share();
    if (rc < 0) throw nv::host::DirectError(rc, "ShareNative.canShare failed");
    return rc == 1;
  }

  void share(NvSurfaceToken /*surface*/, uint64_t request_id, const nv::hybrid::SharePayload& payload,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override {
    (void)nv::share_detail::validate_payload_or_throw(payload);
    auto flag = cancel_tracker.register_or_suppress(request_id);
    if (flag == nullptr) return;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      pending_[request_id] = PendingShareEntry{flag, std::move(on_done)};
    }
    const int32_t rc = java.start_share(request_id, payload);
    if (rc != NV_MOD_OK) {
      std::optional<PendingShareEntry> entry;
      {
        std::lock_guard<std::mutex> lock(pending_mu_);
        if (auto it = pending_.find(request_id); it != pending_.end() && it->second.cancel_flag == flag) {
          entry = std::move(it->second);
          pending_.erase(it);
        }
      }
      if (entry.has_value() && !cancel_tracker.finish_and_check_suppressed(request_id, flag)) {
        entry->on_done(rc < 0 ? rc : NV_MOD_INTERNAL_ERROR, nv::hybrid::ShareResult{});
      }
    }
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
                std::optional<std::string> activity_type) noexcept {
    std::optional<PendingShareEntry> entry;
    {
      std::lock_guard<std::mutex> lock(pending_mu_);
      if (auto it = pending_.find(request_id); it != pending_.end()) {
        entry = std::move(it->second);
        pending_.erase(it);
      }
    }
    if (!entry.has_value()) return;
    if (cancel_tracker.finish_and_check_suppressed(request_id, entry->cancel_flag)) return;
    nv::hybrid::ShareResult res{};
    int32_t eff_status = status;
    if (eff_status == NV_MOD_OK) {
      if (outcome_raw == static_cast<int32_t>(nv::hybrid::ShareOutcome::Completed)) {
        res.outcome = nv::hybrid::ShareOutcome::Completed;
        res.activityType = std::move(activity_type);
      } else if (outcome_raw == static_cast<int32_t>(nv::hybrid::ShareOutcome::Dismissed)) {
        res.outcome = nv::hybrid::ShareOutcome::Dismissed;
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
    std::vector<PendingShareEntry> drained;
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
        entry.on_done(NV_MOD_CANCELLED, nv::hybrid::ShareResult{});
      } catch (...) {
      }
    }
  }

  JavaShareBridge java;
  nv::share_detail::ShareCancelTracker cancel_tracker;

 private:
  std::mutex pending_mu_;
  std::unordered_map<uint64_t, PendingShareEntry> pending_;
};

struct Provider {
  std::mutex lifecycle_mu;
  bool registered = false;
  AndroidJavaShareHost host;
  nv::hybrid::ShareHostRegistration reg{host};
};

/// Process-lifetime singleton, intentionally leaked so static destructors never unregister host
/// ops after `libnv_runtime` teardown at process exit.
Provider& provider() noexcept {
  static Provider* const p = new Provider();
  return *p;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_share_ShareNative_nativeRegister(JNIEnv* env, jclass cls) {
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

JNIEXPORT void JNICALL Java_io_github_nativeview_share_ShareNative_nativeUnregister(JNIEnv*, jclass) {
  Provider& p = provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.reg.unregister();
  p.registered = false;
  p.host.cancel_all_pending();
}

JNIEXPORT void JNICALL Java_io_github_nativeview_share_ShareNative_nativeCompleteShare(
    JNIEnv* env, jclass, jlong request_id, jint status, jint outcome, jbyteArray activity_type) {
  std::optional<std::string> act;
  if (activity_type != nullptr) {
    const jsize len = env->GetArrayLength(activity_type);
    if (len > 0) {
      std::string s(static_cast<size_t>(len), '\0');
      env->GetByteArrayRegion(activity_type, 0, len, reinterpret_cast<jbyte*>(s.data()));
      if (!env->ExceptionCheck()) {
        act = std::move(s);
      } else {
        env->ExceptionClear();
      }
    }
  }
  provider().host.complete(static_cast<uint64_t>(request_id), static_cast<int32_t>(status),
                           static_cast<int32_t>(outcome), std::move(act));
}

}  // extern "C"
