// Zero-Kotlin Android Direct-FFI `WidgetsHost` (`0x001D`) JNI bridge mirroring
// `packages/modules/linking/android/jni/NvLinkingAndroid.cpp`: subclasses generated
// `nv::hybrid::HybridWidgetsHostHost` and registers it with `NvRuntimeApi`.
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/widgets/WidgetsHybridSpec.generated.hpp>

#include <charconv>
#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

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
    if (!acquire(env, cls, reload_, mid)) return NV_MOD_UNSUPPORTED;
    jbyteArray kind_arr = nullptr;
    if (kind.has_value()) {
      kind_arr = env->NewByteArray(static_cast<jsize>(kind->size()));
      if (kind_arr == nullptr) {
        env->ExceptionClear();
        return NV_MOD_INTERNAL_ERROR;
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
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  std::vector<nv::hybrid::ActiveWidgetInfo> active_widgets(uint64_t surface_token) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, active_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    auto* arr = static_cast<jobjectArray>(
        env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token)));
    if (env->ExceptionCheck() || arr == nullptr) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgetsFromNative failed");
    }
    const jsize n = env->GetArrayLength(arr);
    std::vector<nv::hybrid::ActiveWidgetInfo> out;
    out.reserve(static_cast<size_t>(n / 4));
    for (jsize i = 0; i + 3 < n; i += 4) {
      auto* j_kind = static_cast<jstring>(env->GetObjectArrayElement(arr, i));
      auto* j_fam = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 1));
      auto* j_id = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 2));
      auto* j_cfg = static_cast<jstring>(env->GetObjectArrayElement(arr, i + 3));
      nv::hybrid::ActiveWidgetInfo info{};
      if (j_kind != nullptr) info.kind = nv::host::jni::utf8_of(env, j_kind);
      if (j_fam != nullptr) {
        const std::string fam_s = nv::host::jni::utf8_of(env, j_fam);
        unsigned int fam_v = 0u;
        (void)std::from_chars(fam_s.data(), fam_s.data() + fam_s.size(), fam_v);
        info.family = static_cast<uint8_t>(fam_v & 0xFFu);
      }
      if (j_id != nullptr) info.instanceId = nv::host::jni::utf8_of(env, j_id);
      if (j_cfg != nullptr) info.configId = nv::host::jni::utf8_of(env, j_cfg);
      if (j_kind != nullptr) env->DeleteLocalRef(j_kind);
      if (j_fam != nullptr) env->DeleteLocalRef(j_fam);
      if (j_id != nullptr) env->DeleteLocalRef(j_id);
      if (j_cfg != nullptr) env->DeleteLocalRef(j_cfg);
      out.push_back(std::move(info));
    }
    env->DeleteLocalRef(arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgets JNI decode failed");
    }
    return out;
  }

  std::string shared_container_dir(uint64_t surface_token) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, dir_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    auto* j_dir = static_cast<jstring>(
        env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token)));
    if (env->ExceptionCheck() || j_dir == nullptr) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_IO_ERROR, "sharedContainerDirFromNative returned null");
    }
    std::string dir = nv::host::jni::utf8_of(env, j_dir);
    env->DeleteLocalRef(j_dir);
    if (dir.empty()) {
      throw nv::host::DirectError(NV_MOD_IO_ERROR, "sharedContainerDir is empty");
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
    env_out = nv::host::jni::thread_env(vm);
    return env_out != nullptr;
  }

  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID reload_ = nullptr;
  jmethodID active_ = nullptr;
  jmethodID dir_ = nullptr;
};

class AndroidWidgetsHost final : public nv::hybrid::HybridWidgetsHostHost {
 public:
  void reloadTimelines(NvSurfaceToken surface, const std::optional<std::string>& kind) override {
    const int32_t rc = java.reload_timelines(surface.surface_id, kind);
    if (rc < 0) throw nv::host::DirectError(rc, "NvWidgetsHost.reloadTimelines failed");
  }

  std::vector<nv::hybrid::ActiveWidgetInfo> activeWidgets(NvSurfaceToken surface) override {
    return java.active_widgets(surface.surface_id);
  }

  std::string sharedContainerDir(NvSurfaceToken surface) override {
    return java.shared_container_dir(surface.surface_id);
  }

  std::string startLiveActivity(NvSurfaceToken, const nv::hybrid::LiveActivityStartRequest&) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  void updateLiveActivity(NvSurfaceToken, const nv::hybrid::LiveActivityUpdateRequest&) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  void endLiveActivity(NvSurfaceToken, const nv::hybrid::LiveActivityEndRequest&) override {
    throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "Live Activities are unsupported on Android");
  }

  WidgetsHostJavaBridge java;
};

struct HostProvider {
  std::mutex lifecycle_mu;
  bool registered = false;
  NvDirectEventSink event_sink{nullptr, nullptr};
  AndroidWidgetsHost host;
  nv::hybrid::WidgetsHostHostRegistration reg{host};
};

HostProvider& host_provider() noexcept {
  static HostProvider* const p = new HostProvider();
  return *p;
}

const NvRuntimeApi* runtime_api() noexcept {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NV_RUNTIME_ABI_VERSION || api->struct_size < sizeof(NvRuntimeApi) ||
      api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return nullptr;
  }
  return api;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_modules_widgets_NvWidgetsHost_nativeRegisterHost(JNIEnv* env, jclass cls) {
  const NvRuntimeApi* api = runtime_api();
  if (api == nullptr) return NV_MOD_UNSUPPORTED;
  HostProvider& p = host_provider();
  if (!p.host.java.bind(env, cls)) return NV_MOD_INTERNAL_ERROR;
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (p.registered) return NV_MOD_OK;
  const int32_t rc =
      p.reg.register_with(api->register_host_ops, api->unregister_host_ops, &nv_runtime_register_wire_bridge);
  if (rc < 0) return rc;
  p.event_sink = NvDirectEventSink{nullptr, api->direct_event_emit};
  p.registered = true;
  return NV_MOD_OK;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_widgets_NvWidgetsHost_nativeUnregisterHost(JNIEnv*, jclass) {
  HostProvider& p = host_provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.event_sink = NvDirectEventSink{nullptr, nullptr};
  p.reg.unregister();
  p.registered = false;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_widgets_NvWidgetsHost_nativeEmitWidgetsChanged(JNIEnv*, jclass) {
  HostProvider& p = host_provider();
  NvDirectEventSink sink{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(p.lifecycle_mu);
    sink = p.event_sink;
  }
  (void)nv::hybrid::WidgetsHostHostRegistration::pushWidgetsChanged(sink, NvSurfaceToken{0u, 0u});
}

}  // extern "C"
