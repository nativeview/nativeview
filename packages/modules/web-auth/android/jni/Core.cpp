// Pure-Java Android WebAuth Direct-FFI leaf (JNI half of `io.github.nativeview.webauth.WebAuthNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/host/jni_bridge.hpp>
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
    return methods_.bind(env, cls, {{{"canAuthenticateFromNative", "()I"},
                                     {"authenticateFromNative", "(J[B[BZ)I"},
                                     {"cancelSessionFromNative", "()I"},
                                     {"cancelFromNative", "(J)V"}}});
  }

  int32_t can_authenticate() noexcept { return methods_.call_int(kCanAuthenticate); }

  int32_t start_authenticate(uint64_t request_id, const nv::hybrid::WebAuthRequest& req) noexcept {
    Methods::Target t{};
    if (const int32_t rc = methods_.target(kAuthenticate, t); rc != NV_MOD_OK) return rc;
    JNIEnv* env = t.env;
    jbyteArray jurl = to_jbytes(env, req.url);
    jbyteArray jscheme = to_jbytes(env, req.callbackScheme);
    int32_t rc = NV_MOD_INTERNAL_ERROR;
    if (jurl != nullptr && jscheme != nullptr && !env->ExceptionCheck()) {
      rc = static_cast<int32_t>(env->CallStaticIntMethod(
          t.cls, t.mid, static_cast<jlong>(request_id), jurl, jscheme,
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

  int32_t cancel_session() noexcept { return methods_.call_int(kCancelSession); }

  void cancel(uint64_t request_id) noexcept { methods_.call_void(kCancel, request_id); }

 private:
  using Methods = nv::host::jni::StaticMethods<4>;
  static constexpr size_t kCanAuthenticate = 0;
  static constexpr size_t kAuthenticate = 1;
  static constexpr size_t kCancelSession = 2;
  static constexpr size_t kCancel = 3;

  Methods methods_;
};

using AuthPending = nv::host::jni::PendingRequests<nv::hybrid::WebAuthResult, nv::host::CancelTracker>;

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
    pending.start(request_id, std::move(on_done), [&] { return java.start_authenticate(request_id, request); });
  }

  void cancelSession(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.cancel_session();
    if (rc < 0) throw nv::host::DirectError(rc, "WebAuthNative.cancelSession failed");
  }

  void cancel(NvSurfaceToken /*surface*/, uint64_t request_id) override {
    pending.cancel(request_id);
    java.cancel(request_id);
  }

  void complete(uint64_t request_id, int32_t status, int32_t outcome_raw,
                std::optional<std::string> callback_url) noexcept {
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
    pending.finish(request_id, eff_status, std::move(res));
  }

  JavaWebAuthBridge java;
  AuthPending pending;
};

using Provider = nv::host::jni::HostProvider<AndroidJavaWebAuthHost, nv::hybrid::WebAuthHostRegistration>;

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeRegister(JNIEnv* env, jclass cls) {
  return Provider::instance().register_from(env, cls);
}

JNIEXPORT void JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeUnregister(JNIEnv*, jclass) {
  auto& pending = Provider::instance().host.pending;
  Provider::instance().unregister([&] {
    nv::hybrid::WebAuthResult cancelled{};
    cancelled.outcome = nv::hybrid::WebAuthOutcome::Cancelled;
    pending.finish_all(NV_MOD_OK, cancelled);
  });
}

JNIEXPORT void JNICALL Java_io_github_nativeview_webauth_WebAuthNative_nativeCompleteAuth(
    JNIEnv* env, jclass, jlong request_id, jint status, jint outcome, jbyteArray callback_url) {
  Provider::instance().host.complete(static_cast<uint64_t>(request_id), static_cast<int32_t>(status),
                                     static_cast<int32_t>(outcome), nv::host::jni::optional_bytes(env, callback_url));
}

}  // extern "C"
