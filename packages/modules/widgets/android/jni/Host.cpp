// Zero-Kotlin Android Direct-FFI `WidgetsHost` (`0x001D`) JNI bridge mirroring
// `packages/modules/linking/android/jni/Core.cpp`: subclasses generated
// `nv::hybrid::HybridWidgetsHostHost` and registers it with `NvRuntimeApi`.
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/host/wire_codec.hpp>
#include <nv/widgets/WidgetsHybridSpec.generated.hpp>

#include <charconv>
#include <cstdint>
#include <mutex>
#include <optional>
#include <span>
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
    start_live_ = env->GetStaticMethodID(cls, "startLiveActivityFromNative", "(J[B[I)Ljava/lang/String;");
    update_live_ = env->GetStaticMethodID(cls, "updateLiveActivityFromNative", "(J[B)I");
    end_live_ = env->GetStaticMethodID(cls, "endLiveActivityFromNative", "(J[B)I");
    if (reload_ == nullptr || active_ == nullptr || dir_ == nullptr ||
        start_live_ == nullptr || update_live_ == nullptr || end_live_ == nullptr) {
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

  std::string start_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, start_live_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    jbyteArray req_arr = to_byte_array(env, req_wire);
    if (req_arr == nullptr) {
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to allocate request wire byte array");
    }
    jintArray status_arr = env->NewIntArray(1);
    if (status_arr == nullptr) {
      env->DeleteLocalRef(req_arr);
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to allocate status int array");
    }
    const jint init_status = NV_MOD_INTERNAL_ERROR;
    env->SetIntArrayRegion(status_arr, 0, 1, &init_status);

    auto* j_res = static_cast<jstring>(
        env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token), req_arr, status_arr));
    env->DeleteLocalRef(req_arr);

    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      env->DeleteLocalRef(status_arr);
      if (j_res != nullptr) env->DeleteLocalRef(j_res);
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "startLiveActivityFromNative threw exception");
    }

    jint status = NV_MOD_INTERNAL_ERROR;
    env->GetIntArrayRegion(status_arr, 0, 1, &status);
    env->DeleteLocalRef(status_arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      if (j_res != nullptr) env->DeleteLocalRef(j_res);
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "startLiveActivityFromNative status read failed");
    }

    std::string text;
    if (j_res != nullptr) {
      text = nv::host::jni::utf8_of(env, j_res);
      env->DeleteLocalRef(j_res);
    }
    if (status < 0) {
      throw nv::host::DirectError(
          static_cast<int32_t>(status),
          text.empty() ? "NvWidgetsHost.startLiveActivity failed" : text);
    }
    return text;
  }

  int32_t update_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) noexcept {
    return call_live_status_method(surface_token, update_live_, req_wire);
  }

  int32_t end_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) noexcept {
    return call_live_status_method(surface_token, end_live_, req_wire);
  }

 private:
  static jbyteArray to_byte_array(JNIEnv* env, std::span<const uint8_t> bytes) noexcept {
    jbyteArray arr = env->NewByteArray(static_cast<jsize>(bytes.size()));
    if (arr == nullptr) {
      env->ExceptionClear();
      return nullptr;
    }
    if (!bytes.empty()) {
      env->SetByteArrayRegion(
          arr, 0, static_cast<jsize>(bytes.size()), reinterpret_cast<const jbyte*>(bytes.data()));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        env->DeleteLocalRef(arr);
        return nullptr;
      }
    }
    return arr;
  }

  int32_t call_live_status_method(
      uint64_t surface_token, jmethodID target_mid, std::span<const uint8_t> req_wire) noexcept {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, target_mid, mid)) return NV_MOD_UNSUPPORTED;
    jbyteArray req_arr = to_byte_array(env, req_wire);
    if (req_arr == nullptr) return NV_MOD_INTERNAL_ERROR;
    const jint rc = env->CallStaticIntMethod(cls, mid, static_cast<jlong>(surface_token), req_arr);
    env->DeleteLocalRef(req_arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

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
  jmethodID start_live_ = nullptr;
  jmethodID update_live_ = nullptr;
  jmethodID end_live_ = nullptr;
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

  std::string startLiveActivity(
      NvSurfaceToken surface, const nv::hybrid::LiveActivityStartRequest& req) override {
    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "failed to encode LiveActivityStartRequest");
    }
    return java.start_live_activity(surface.surface_id, w.bytes());
  }

  void updateLiveActivity(
      NvSurfaceToken surface, const nv::hybrid::LiveActivityUpdateRequest& req) override {
    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "failed to encode LiveActivityUpdateRequest");
    }
    const int32_t rc = java.update_live_activity(surface.surface_id, w.bytes());
    if (rc < 0) throw nv::host::DirectError(rc, "NvWidgetsHost.updateLiveActivity failed");
  }

  void endLiveActivity(
      NvSurfaceToken surface, const nv::hybrid::LiveActivityEndRequest& req) override {
    nv::host::WireWriter w;
    req.encode_wire(w);
    if (!w.ok()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "failed to encode LiveActivityEndRequest");
    }
    const int32_t rc = java.end_live_activity(surface.surface_id, w.bytes());
    if (rc < 0) throw nv::host::DirectError(rc, "NvWidgetsHost.endLiveActivity failed");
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

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_modules_widgets_NvWidgetsHost_nativeRegisterHost(JNIEnv* env, jclass cls) {
  const NvRuntimeApi* api = nv::host::jni::runtime_api_for_host_ops();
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
