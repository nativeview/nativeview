// The one Android Linking leaf (JNI half of `dev.nve.linking.LinkingNative`, linked into
// `libnve_android_shell.so` and shared by `hosts/android-shell` and `hosts/compose-kit`): the
// shared `IncomingUrls` contract queue for incoming deep links, and `Intent.ACTION_VIEW` /
// `PackageManager` (via `LinkingNative.Opener` callbacks) for outgoing ones.
#include <jni.h>

#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/host/jni.hpp>
#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/incoming_urls.hpp>

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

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
    if (open_ == nullptr || can_open_ == nullptr) {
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
    if (vm == nullptr || cls == nullptr) return NVE_MOD_UNSUPPORTED;
    JNIEnv* env = nve::host::jni::thread_env(vm);
    if (env == nullptr) return NVE_MOD_INTERNAL_ERROR;
    int32_t rc = NVE_MOD_INTERNAL_ERROR;
    if (jbyteArray bytes = env->NewByteArray(static_cast<jsize>(url.size())); bytes != nullptr) {
      env->SetByteArrayRegion(bytes, 0, static_cast<jsize>(url.size()), reinterpret_cast<const jbyte*>(url.data()));
      rc = env->CallStaticIntMethod(cls, mid, bytes);
      env->DeleteLocalRef(bytes);
    }
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      rc = NVE_MOD_INTERNAL_ERROR;
    }
    return rc;
  }

 private:
  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID open_ = nullptr;
  jmethodID can_open_ = nullptr;
};

class AndroidLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  void openUrl(NveSurfaceToken /*surface*/, std::string_view url) override {
    const int32_t rc = java.call(true, nve::linking_cxx::validate_linking_url(url));
    if (rc < 0) throw nve::host::DirectError(rc, "Intent.ACTION_VIEW failed");
  }

  bool canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) override {
    const int32_t rc = java.call(false, nve::linking_cxx::validate_linking_url(url));
    if (rc < 0) throw nve::host::DirectError(rc, "PackageManager.resolveActivity failed");
    return rc == 1;
  }

  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override { return incoming.take(surface); }

  void onSurfaceTeardown(NveSurfaceToken surface) noexcept override {
    if (surface.surface_id != 0u) incoming.discard_surface(surface.surface_id);
  }

  JavaBridge java;
  nve::linking_cxx::IncomingUrls incoming;
};

struct Provider {
  std::mutex lifecycle_mu;
  bool registered = false;
  AndroidLinkingHost host;
  nve::hybrid::LinkingHostRegistration reg{host};
};

/// Process-lifetime singleton, intentionally leaked: no static destructor may unregister host ops
/// after `libnve_runtime` state is gone at process exit.
Provider& provider() noexcept {
  static Provider* const p = new Provider();
  return *p;
}

const NveRuntimeApi* runtime_api() noexcept {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NVE_RUNTIME_ABI_VERSION || api->struct_size < sizeof(NveRuntimeApi) ||
      api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return nullptr;
  }
  return api;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_dev_nve_linking_LinkingNative_nativeRegister(JNIEnv* env, jclass cls) {
  const NveRuntimeApi* api = runtime_api();
  if (api == nullptr) return NVE_MOD_UNSUPPORTED;
  Provider& p = provider();
  if (!p.host.java.bind(env, cls)) return NVE_MOD_INTERNAL_ERROR;
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (p.registered) return NVE_MOD_OK;
  const int32_t rc = p.reg.register_with(api->register_host_ops, api->unregister_host_ops, &nve_runtime_register_wire_bridge);
  if (rc < 0) return rc;
  p.host.incoming.set_sink(NveDirectEventSink{nullptr, api->direct_event_emit});
  p.registered = true;
  return NVE_MOD_OK;
}

JNIEXPORT void JNICALL Java_dev_nve_linking_LinkingNative_nativeUnregister(JNIEnv*, jclass) {
  Provider& p = provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.host.incoming.set_sink(NveDirectEventSink{nullptr, nullptr});
  p.reg.unregister();
  p.registered = false;
}

JNIEXPORT void JNICALL Java_dev_nve_linking_LinkingNative_nativeClear(JNIEnv*, jclass) {
  provider().host.incoming.clear();
}

JNIEXPORT void JNICALL Java_dev_nve_linking_LinkingNative_nativeDiscardSurface(JNIEnv*, jclass, jint surface_id) {
  if (surface_id > 0) provider().host.incoming.discard_surface(static_cast<uint32_t>(surface_id));
}

JNIEXPORT jint JNICALL Java_dev_nve_linking_LinkingNative_nativeDeliver(
    JNIEnv* env, jclass, jint surface_id, jbyteArray utf8, jboolean launch) {
  if (utf8 == nullptr) return NVE_MOD_INVALID_ARG;
  const jsize len = env->GetArrayLength(utf8);
  std::string url;
  try {
    url.resize(static_cast<size_t>(len));
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
  env->GetByteArrayRegion(utf8, 0, len, reinterpret_cast<jbyte*>(url.data()));
  auto& incoming = provider().host.incoming;
  const NveSurfaceToken target{surface_id > 0 ? static_cast<uint32_t>(surface_id) : 0u, 0u};
  return launch == JNI_TRUE ? incoming.deliver_launch(url, target) : incoming.deliver(url, target);
}

}  // extern "C"
