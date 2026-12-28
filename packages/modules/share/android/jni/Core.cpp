// Pure-Java Android Share Direct-FFI leaf (JNI half of `io.github.nativeview.share.ShareNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/host/jni_bridge.hpp>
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
    if (!methods_.bind(env, cls, {{{"canShareFromNative", "()I"},
                                   {"shareFromNative", "(J[B[B[B[[B[B[B[BLjava/nio/ByteBuffer;)I"},
                                   {"cancelFromNative", "(J)V"}}})) {
      return false;
    }
    std::lock_guard<std::mutex> lock(mu_);
    if (byte_arr_cls_ != nullptr) return true;
    jclass local_byte_arr = env->FindClass("[B");
    if (local_byte_arr == nullptr) {
      env->ExceptionClear();
      return false;
    }
    byte_arr_cls_ = static_cast<jclass>(env->NewGlobalRef(local_byte_arr));
    env->DeleteLocalRef(local_byte_arr);
    return byte_arr_cls_ != nullptr;
  }

  int32_t can_share() noexcept { return methods_.call_int(kCanShare); }

  int32_t start_share(uint64_t request_id, const nv::hybrid::SharePayload& payload) noexcept {
    jclass byte_arr_cls = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      byte_arr_cls = byte_arr_cls_;
    }
    Methods::Target t{};
    if (const int32_t rc = methods_.target(kShare, t); rc != NV_MOD_OK) return rc;
    if (byte_arr_cls == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = t.env;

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

    jbyteArray name = nullptr;
    jbyteArray mime = nullptr;
    jobject data = nullptr;
    uint8_t empty = 0;
    if (ok && payload.attachment) {
      const auto& file = *payload.attachment;
      name = to_jbytes_or_null(env, file.name);
      mime = to_jbytes_or_null(env, file.mimeType);
      // Java consumes the view synchronously before dispatching the chooser.
      data = env->NewDirectByteBuffer(file.data.empty() ? &empty : const_cast<uint8_t*>(file.data.data()),
                                      static_cast<jlong>(file.data.size()));
      ok = name && mime && data && !env->ExceptionCheck();
    }
    int32_t rc = NV_MOD_INTERNAL_ERROR;
    if (ok) {
      rc = static_cast<int32_t>(env->CallStaticIntMethod(
          t.cls, t.mid, static_cast<jlong>(request_id), jtitle, jtext, jurl, jfiles, jsubject, name, mime, data));
    }
    if (name) env->DeleteLocalRef(name);
    if (mime) env->DeleteLocalRef(mime);
    if (data) env->DeleteLocalRef(data);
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

  void cancel(uint64_t request_id) noexcept { methods_.call_void(kCancel, request_id); }

 private:
  using Methods = nv::host::jni::StaticMethods<3>;
  static constexpr size_t kCanShare = 0;
  static constexpr size_t kShare = 1;
  static constexpr size_t kCancel = 2;

  Methods methods_;
  std::mutex mu_;
  jclass byte_arr_cls_ = nullptr;
};

using SharePending = nv::host::jni::PendingRequests<nv::hybrid::ShareResult, nv::host::CancelTracker>;

class AndroidJavaShareHost final : public nv::hybrid::ShareProvider {
 public:
  bool canShare(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.can_share();
    if (rc < 0) throw nv::host::DirectError(rc, "ShareNative.canShare failed");
    return rc == 1;
  }

  void share(NvSurfaceToken /*surface*/, uint64_t request_id, const nv::hybrid::SharePayload& payload,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override {
    (void)nv::share_detail::validate_payload_or_throw(payload);
    pending.start(request_id, std::move(on_done), [&] { return java.start_share(request_id, payload); });
  }

  void cancel(NvSurfaceToken /*surface*/, uint64_t request_id) override {
    pending.cancel(request_id);
    java.cancel(request_id);
  }

  void complete(uint64_t request_id, int32_t status, int32_t outcome_raw,
                std::optional<std::string> activity_type) noexcept {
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
    pending.finish(request_id, eff_status, std::move(res));
  }

  JavaShareBridge java;
  SharePending pending;
};

using Provider = nv::host::jni::HostProvider<AndroidJavaShareHost, nv::hybrid::ShareHostRegistration>;

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_share_ShareNative_nativeRegister(JNIEnv* env, jclass cls) {
  return Provider::instance().register_from(env, cls);
}

JNIEXPORT void JNICALL Java_io_github_nativeview_share_ShareNative_nativeUnregister(JNIEnv*, jclass) {
  auto& pending = Provider::instance().host.pending;
  Provider::instance().unregister([&] { pending.finish_all(NV_MOD_CANCELLED, nv::hybrid::ShareResult{}); });
}

JNIEXPORT void JNICALL Java_io_github_nativeview_share_ShareNative_nativeCompleteShare(
    JNIEnv* env, jclass, jlong request_id, jint status, jint outcome, jbyteArray activity_type) {
  nv::host::jni::complete_optional_bytes(
      Provider::instance().host, env, request_id, status, outcome, activity_type);
}

}  // extern "C"
