// The one Android Linking leaf (JNI half of `io.github.nativeview.linking.LinkingNative`, linked into
// `libnv_android_shell.so` and shared by `hosts/android-shell` and `packages/packs/standard-android`): the
// shared `LinkingUrlRelay` (backed by Rust `nv_linking_queue_*` in `libnv_runtime`) for incoming deep links,
// and `Intent.ACTION_VIEW` / `PackageManager` (via `LinkingNative.Opener` callbacks) for outgoing ones.
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/host/jni_bridge.hpp>
#include <nv/linking/LinkingHybridSpec.generated.hpp>
#include <nv/linking/incoming_urls.hpp>

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace {

/// Java callbacks into `LinkingNative` (its `Opener`) from any thread (attaching it to the VM if needed).
class JavaBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    open_ = env->GetStaticMethodID(cls, "openUrlFromNative", "([B)I");
    can_open_ = env->GetStaticMethodID(cls, "canOpenUrlFromNative", "([B)I");
    consumed_ = env->GetStaticMethodID(cls, "onUrlConsumedFromNative", "(I[B)V");
    if (open_ == nullptr || can_open_ == nullptr || consumed_ == nullptr) {
      env->ExceptionClear();
      return false;
    }
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    return cls_ != nullptr;
  }

  /// Calls `open ? openUrlFromNative : canOpenUrlFromNative` with the UTF-8 bytes of `url`.
  int32_t call(bool open, std::string_view url) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = open ? open_ : can_open_;
    }
    if (vm == nullptr || cls == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    int32_t rc = NV_MOD_INTERNAL_ERROR;
    if (jbyteArray bytes = env->NewByteArray(static_cast<jsize>(url.size())); bytes != nullptr) {
      env->SetByteArrayRegion(bytes, 0, static_cast<jsize>(url.size()), reinterpret_cast<const jbyte*>(url.data()));
      rc = env->CallStaticIntMethod(cls, mid, bytes);
      env->DeleteLocalRef(bytes);
    }
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      rc = NV_MOD_INTERNAL_ERROR;
    }
    return rc;
  }

  void notifyConsumed(uint32_t surface_id, std::string_view url) noexcept {
    JavaVM* vm = nullptr; jclass cls = nullptr; jmethodID mid = nullptr;
    { std::lock_guard<std::mutex> lock(mu_); vm = vm_; cls = cls_; mid = consumed_; }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return;
    if (jbyteArray bytes = env->NewByteArray(static_cast<jsize>(url.size())); bytes != nullptr) {
      env->SetByteArrayRegion(bytes, 0, static_cast<jsize>(url.size()), reinterpret_cast<const jbyte*>(url.data()));
      env->CallStaticVoidMethod(cls, mid, static_cast<jint>(surface_id), bytes);
      env->DeleteLocalRef(bytes);
    }
    if (env->ExceptionCheck()) env->ExceptionClear();
  }

 private:
  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID open_ = nullptr;
  jmethodID can_open_ = nullptr;
  jmethodID consumed_ = nullptr;
};

class AndroidLinkingHost final : public nv::hybrid::LinkingProvider {
 public:
  void openUrl(NvSurfaceToken /*surface*/, std::string_view url) override {
    const int32_t rc = java.call(true, nv::linking_cxx::validate_linking_url(url));
    if (rc < 0) throw nv::host::DirectError(rc, "Intent.ACTION_VIEW failed");
  }

  bool canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) override {
    const int32_t rc = java.call(false, nv::linking_cxx::validate_linking_url(url));
    if (rc < 0) throw nv::host::DirectError(rc, "PackageManager.resolveActivity failed");
    return rc == 1;
  }

  std::optional<std::string> takePendingUrl(NvSurfaceToken surface) override {
    auto url = incoming.take(surface);
    if (url.has_value()) java.notifyConsumed(surface.surface_id, *url);
    return url;
  }

  bool isAppClip(NvSurfaceToken /*surface*/) override { return false; }

  void presentAppClipOverlay(
      NvSurfaceToken /*surface*/, nv::hybrid::AppClipOverlayPosition /*position*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "App Clip overlay is only supported on iOS");
  }

  void dismissAppClipOverlay(NvSurfaceToken /*surface*/) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "App Clip overlay is only supported on iOS");
  }

  JavaBridge java;
  nv::linking_cxx::LinkingUrlRelay incoming;
};

using Provider = nv::host::jni::HostProvider<AndroidLinkingHost, nv::hybrid::LinkingHostRegistration>;

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_linking_LinkingNative_nativeRegister(JNIEnv* env, jclass cls) {
  auto& incoming = Provider::instance().host.incoming;
  return Provider::instance().register_from(
      env, cls, [&](const NvRuntimeApi& api) { incoming.set_sink(NvDirectEventSink{nullptr, api.direct_event_emit}); });
}

JNIEXPORT void JNICALL Java_io_github_nativeview_linking_LinkingNative_nativeUnregister(JNIEnv*, jclass) {
  auto& incoming = Provider::instance().host.incoming;
  Provider::instance().unregister([&] { incoming.set_sink(NvDirectEventSink{nullptr, nullptr}); });
}

JNIEXPORT void JNICALL Java_io_github_nativeview_linking_LinkingNative_nativeClear(JNIEnv*, jclass) {
  Provider::instance().host.incoming.clear();
}

JNIEXPORT void JNICALL Java_io_github_nativeview_linking_LinkingNative_nativeDiscardSurface(JNIEnv*, jclass, jint surface_id) {
  if (surface_id > 0) Provider::instance().host.incoming.discard_surface(static_cast<uint32_t>(surface_id));
}

JNIEXPORT jint JNICALL Java_io_github_nativeview_linking_LinkingNative_nativeDeliver(
    JNIEnv* env, jclass, jint surface_id, jbyteArray utf8, jboolean launch) {
  if (utf8 == nullptr) return NV_MOD_INVALID_ARG;
  const jsize len = env->GetArrayLength(utf8);
  std::string url;
  try {
    url.resize(static_cast<size_t>(len));
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
  env->GetByteArrayRegion(utf8, 0, len, reinterpret_cast<jbyte*>(url.data()));
  auto& incoming = Provider::instance().host.incoming;
  const NvSurfaceToken target{surface_id > 0 ? static_cast<uint32_t>(surface_id) : 0u, 0u};
  return launch == JNI_TRUE ? incoming.deliver_launch(url, target) : incoming.deliver(url, target);
}

}  // extern "C"
