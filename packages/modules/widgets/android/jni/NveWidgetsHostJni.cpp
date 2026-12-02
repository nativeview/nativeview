// Zero-Kotlin Android Direct-FFI `WidgetsHost` (`0x001A`) JNI bridge mirroring
// `packages/modules/linking/android/jni/NveLinkingAndroid.cpp`: subclasses generated
// `nve::hybrid::HybridWidgetsHostHost` and registers it with `NveRuntimeApi`.
#include <jni.h>

#include <nve/generated/nve_runtime_abi.generated.h>
#include <nve/host/jni.hpp>
#include <nve/widgets/WidgetsHybridSpec.generated.hpp>

#include <charconv>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

class WidgetsHostJavaBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    reload_ = env->GetStaticMethodID(cls, "reloadTimelinesFromNative", "(J[B)I");
    active_ = env->GetStaticMethodID(cls, "activeWidgetsFromNative", "(J)[Ljava/lang/String;");
    dir_ = env->GetStaticMethodID(cls, "sharedContainerDirFromNative", "(J)Ljava/lang/String;");
    if (reload_ == nullptr || active_ == nullptr || dir_ == nullptr) {
      env->ExceptionClear();
      return false;
    }
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    return cls_ != nullptr;
  }

  int32_t reload_timelines(uint64_t surface_token, const std::optional<std::string>& kind) noexcept {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, reload_, mid)) return NVE_MOD_UNSUPPORTED;
    jbyteArray kind_arr = nullptr;
    if (kind.has_value()) {
      kind_arr = env->NewByteArray(static_cast<jsize>(kind->size()));
      if (kind_arr == nullptr) {
        env->ExceptionClear();
        return NVE_MOD_INTERNAL_ERROR;
      }
      if (!kind->empty()) {
        env->SetByteArrayRegion(kind_arr, 0, static_cast<jsize>(kind->size()),
                                reinterpret_cast<const jbyte*>(kind->data()));
      }
    }
    const jint rc = env->CallStaticIntMethod(cls, mid, static_cast<jlong>(surface_token), kind_arr);
    if (kind_arr != nullptr) env->DeleteLocalRef(kind_arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NVE_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  std::vector<nve::hybrid::ActiveWidgetInfo> active_widgets(uint64_t surface_token) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, active_, mid)) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NveWidgetsHost is not registered");
    }
    auto* arr = static_cast<jobjectArray>(
        env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token)));
    if (env->ExceptionCheck() || arr == nullptr) {
      env->ExceptionClear();
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "activeWidgetsFromNative failed");
    }
    const jsize n = env->GetArrayLength(arr);
    std::vector<nve::hybrid::ActiveWidgetInfo> out;
    out.reserve(static_cast<size_t>(n / 4));
    for (jsize i = 0; i + 3 < n; i += 4) {
      auto* j_kind = static_cast<jstring>(env->GetObjectArrayElement(arr, i));
      auto* j_fam = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 1));
      auto* j_id = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 2));
      auto* j_cfg = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 3));
      nve::hybrid::ActiveWidgetInfo info{};
      if (j_kind != nullptr) info.kind = nve::host::jni::utf8_of(env, j_kind);
      if (j_fam != nullptr) {
        const std::string fam_s = nve::host::jni::utf8_of(env, j_fam);
        unsigned int fam_v = 0u;
        (void)std::from_chars(fam_s.data(), fam_s.data() + fam_s.size(), fam_v);
        info.family = static_cast<uint8_t>(fam_v & 0xFFu);
      }
      if (j_id != nullptr) info.instanceId = nve::host::jni::utf8_of(env, j_id);
      if (j_cfg != nullptr) info.configId = nve::host::jni::utf8_of(env, j_cfg);
      if (j_kind != nullptr) env->DeleteLocalRef(j_kind);
      if (j_fam != nullptr) env->DeleteLocalRef(j_fam);
      if (j_id != nullptr) env->DeleteLocalRef(j_id);
      if (j_cfg != nullptr) env->DeleteLocalRef(j_cfg);
      out.push_back(std::move(info));
    }
    env->DeleteLocalRef(arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nve::host::DirectError(NVE_MOD_INTERNAL_ERROR, "activeWidgets JNI decode failed");
    }
    return out;
  }

  std::string shared_container_dir(uint64_t surface_token) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, dir_, mid)) {
      throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "NveWidgetsHost is not registered");
    }
    auto* j_dir = static_cast<jstring>(
        env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token)));
    if (env->ExceptionCheck() || j_dir == nullptr) {
      env->ExceptionClear();
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "sharedContainerDirFromNative returned null");
    }
    std::string dir = nve::host::jni::utf8_of(env, j_dir);
    env->DeleteLocalRef(j_dir);
    if (dir.empty()) {
      throw nve::host::DirectError(NVE_MOD_IO_ERROR, "sharedContainerDir is empty");
    }
    return dir;
  }

 private:
  bool acquire(JNIEnv*& env_out, jclass& cls_out, jmethodID src_mid, jmethodID& mid_out) noexcept {
    JavaVM* vm = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls_out = cls_;
      mid_out = src_mid;
    }
    if (vm == nullptr || cls_out == nullptr || mid_out == nullptr) return false;
    env_out = nve::host::jni::thread_env(vm);
    return env_out != nullptr;
  }

  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID reload_ = nullptr;
  jmethodID active_ = nullptr;
  jmethodID dir_ = nullptr;
};

class AndroidWidgetsHost final : public nve::hybrid::HybridWidgetsHostHost {
 public:
  void reloadTimelines(NveSurfaceToken surface, const std::optional<std::string>& kind) override {
    const int32_t rc = java.reload_timelines(surface.surface_id, kind);
    if (rc < 0) throw nve::host::DirectError(rc, "NveWidgetsHost.reloadTimelines failed");
  }

  std::vector<nve::hybrid::ActiveWidgetInfo> activeWidgets(NveSurfaceToken surface) override {
    return java.active_widgets(surface.surface_id);
  }

  std::string sharedContainerDir(NveSurfaceToken surface) override {
    return java.shared_container_dir(surface.surface_id);
  }

  std::string startLiveActivity(NveSurfaceToken, const nve::hybrid::LiveActivityStartRequest&) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  void updateLiveActivity(NveSurfaceToken, const nve::hybrid::LiveActivityUpdateRequest&) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  void endLiveActivity(NveSurfaceToken, const nve::hybrid::LiveActivityEndRequest&) override {
    throw nve::host::DirectError(NVE_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  WidgetsHostJavaBridge java;
};

struct HostProvider {
  std::mutex lifecycle_mu;
  bool registered = false;
  NveDirectEventSink event_sink{nullptr, nullptr};
  AndroidWidgetsHost host;
  nve::hybrid::WidgetsHostHostRegistration reg{host};
};

HostProvider& host_provider() noexcept {
  static HostProvider* const p = new HostProvider();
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

JNIEXPORT jint JNICALL Java_dev_nve_modules_widgets_NveWidgetsHost_nativeRegisterHost(JNIEnv* env, jclass cls) {
  const NveRuntimeApi* api = runtime_api();
  if (api == nullptr) return NVE_MOD_UNSUPPORTED;
  HostProvider& p = host_provider();
  if (!p.host.java.bind(env, cls)) return NVE_MOD_INTERNAL_ERROR;
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (p.registered) return NVE_MOD_OK;
  const int32_t rc =
      p.reg.register_with(api->register_host_ops, api->unregister_host_ops, &nve_runtime_register_wire_bridge);
  if (rc < 0) return rc;
  p.event_sink = NveDirectEventSink{nullptr, api->direct_event_emit};
  p.registered = true;
  return NVE_MOD_OK;
}

JNIEXPORT void JNICALL Java_dev_nve_modules_widgets_NveWidgetsHost_nativeUnregisterHost(JNIEnv*, jclass) {
  HostProvider& p = host_provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.event_sink = NveDirectEventSink{nullptr, nullptr};
  p.reg.unregister();
  p.registered = false;
}

JNIEXPORT void JNICALL Java_dev_nve_modules_widgets_NveWidgetsHost_nativeEmitWidgetsChanged(JNIEnv*, jclass) {
  HostProvider& p = host_provider();
  NveDirectEventSink sink{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(p.lifecycle_mu);
    sink = p.event_sink;
  }
  (void)nve::hybrid::WidgetsHostHostRegistration::pushWidgetsChanged(sink, NveSurfaceToken{0u, 0u});
}

}  // extern "C"
