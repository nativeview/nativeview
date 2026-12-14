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
#include <exception>
#include <mutex>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using nv::host::jni::JniLocalRef;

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
    live_caps_ = env->GetStaticMethodID(cls, "liveActivityCapabilitiesFromNative", "(J)[B");
    active_live_ = env->GetStaticMethodID(cls, "activeLiveActivitiesFromNative", "(J)[B");
    if (reload_ == nullptr || active_ == nullptr || dir_ == nullptr ||
        start_live_ == nullptr || update_live_ == nullptr || end_live_ == nullptr ||
        live_caps_ == nullptr || active_live_ == nullptr) {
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
    if (!acquire(env, cls, &WidgetsHostJavaBridge::reload_, mid)) return NV_MOD_UNSUPPORTED;
    JniLocalRef<jbyteArray> kind_arr;
    if (kind.has_value()) {
      kind_arr = make_byte_array_ref(
          env, std::span<const uint8_t>(reinterpret_cast<const uint8_t*>(kind->data()), kind->size()));
      if (!kind_arr) return NV_MOD_INTERNAL_ERROR;
    }
    const jint rc = env->CallStaticIntMethod(cls, mid, static_cast<jlong>(surface_token), kind_arr.get());
    kind_arr.reset();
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
    if (!acquire(env, cls, &WidgetsHostJavaBridge::active_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    JniLocalRef<jobjectArray> arr(
        env, static_cast<jobjectArray>(env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token))));
    if (env->ExceptionCheck() || !arr) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgetsFromNative failed");
    }
    const jsize n = env->GetArrayLength(arr.get());
    std::vector<nv::hybrid::ActiveWidgetInfo> out;
    out.reserve(static_cast<size_t>(n / 4));
    for (jsize i = 0; i + 3 < n; i += 4) {
      JniLocalRef<jstring> j_kind(env, static_cast<jstring>(env->GetObjectArrayElement(arr.get(), i)));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgets kind element read failed");
      }
      JniLocalRef<jstring> j_fam(env, static_cast<jstring>(env->GetObjectArrayElement(arr.get(), i + 1)));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgets family element read failed");
      }
      JniLocalRef<jstring> j_id(env, static_cast<jstring>(env->GetObjectArrayElement(arr.get(), i + 2)));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgets instanceId element read failed");
      }
      JniLocalRef<jstring> j_cfg(env, static_cast<jstring>(env->GetObjectArrayElement(arr.get(), i + 3)));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "activeWidgets configId element read failed");
      }
      nv::hybrid::ActiveWidgetInfo info{};
      if (j_kind) info.kind = decode_jstring(env, j_kind.get(), "activeWidgets kind JNI decode failed");
      if (j_fam) {
        const std::string fam_s = decode_jstring(env, j_fam.get(), "activeWidgets family JNI decode failed");
        unsigned int fam_v = 0u;
        (void)std::from_chars(fam_s.data(), fam_s.data() + fam_s.size(), fam_v);
        info.family = static_cast<uint8_t>(fam_v & 0xFFu);
      }
      if (j_id) info.instanceId = decode_jstring(env, j_id.get(), "activeWidgets instanceId JNI decode failed");
      if (j_cfg) info.configId = decode_jstring(env, j_cfg.get(), "activeWidgets configId JNI decode failed");
      out.push_back(std::move(info));
    }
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
    if (!acquire(env, cls, &WidgetsHostJavaBridge::dir_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    JniLocalRef<jstring> j_dir(
        env, static_cast<jstring>(env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token))));
    if (env->ExceptionCheck() || !j_dir) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_IO_ERROR, "sharedContainerDirFromNative returned null");
    }
    std::string dir = decode_jstring(env, j_dir.get(), "sharedContainerDir JNI decode failed");
    if (dir.empty()) {
      throw nv::host::DirectError(NV_MOD_IO_ERROR, "sharedContainerDir is empty");
    }
    return dir;
  }

  std::string start_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, &WidgetsHostJavaBridge::start_live_, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    JniLocalRef<jbyteArray> req_arr = make_byte_array_ref(env, req_wire);
    if (!req_arr) {
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to allocate request wire byte array");
    }
    JniLocalRef<jintArray> status_arr(env, env->NewIntArray(1));
    if (!status_arr || env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to allocate status int array");
    }
    const jint init_status = NV_MOD_INTERNAL_ERROR;
    env->SetIntArrayRegion(status_arr.get(), 0, 1, &init_status);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "failed to initialize status int array");
    }

    JniLocalRef<jstring> j_res(
        env,
        static_cast<jstring>(env->CallStaticObjectMethod(
            cls, mid, static_cast<jlong>(surface_token), req_arr.get(), status_arr.get())));
    req_arr.reset();

    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "startLiveActivityFromNative threw exception");
    }

    jint status = NV_MOD_INTERNAL_ERROR;
    env->GetIntArrayRegion(status_arr.get(), 0, 1, &status);
    status_arr.reset();
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, "startLiveActivityFromNative status read failed");
    }

    std::string text;
    if (j_res) {
      text = decode_jstring(env, j_res.get(), "startLiveActivityFromNative string decode failed");
      j_res.reset();
    }
    if (status < 0) {
      throw nv::host::DirectError(
          static_cast<int32_t>(status),
          text.empty() ? "NvWidgetsHost.startLiveActivity failed" : text);
    }
    return text;
  }

  int32_t update_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) noexcept {
    return call_live_status_method(surface_token, &WidgetsHostJavaBridge::update_live_, req_wire);
  }

  int32_t end_live_activity(uint64_t surface_token, std::span<const uint8_t> req_wire) noexcept {
    return call_live_status_method(surface_token, &WidgetsHostJavaBridge::end_live_, req_wire);
  }

  nv::hybrid::LiveActivityCapabilities live_activity_capabilities(uint64_t surface_token) {
    const std::vector<uint8_t> wire = call_bytes_method(
        surface_token, &WidgetsHostJavaBridge::live_caps_, "liveActivityCapabilities");
    nv::host::WireReader r(wire);
    nv::hybrid::LiveActivityCapabilities out = nv::hybrid::LiveActivityCapabilities::decode_wire(r);
    if (!r.require_end()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "liveActivityCapabilities wire decode failed");
    }
    return out;
  }

  std::vector<nv::hybrid::ActiveLiveActivityInfo> active_live_activities(uint64_t surface_token) {
    const std::vector<uint8_t> wire = call_bytes_method(
        surface_token, &WidgetsHostJavaBridge::active_live_, "activeLiveActivities");
    nv::host::WireReader r(wire);
    const uint32_t count = r.read_u32();
    if (!r.ok() || count > 1024u || count > r.remaining()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "activeLiveActivities count exceeds wire bounds");
    }
    std::vector<nv::hybrid::ActiveLiveActivityInfo> out;
    out.reserve(count);
    for (uint32_t i = 0; i < count && r.ok(); ++i) {
      out.push_back(nv::hybrid::ActiveLiveActivityInfo::decode_wire(r));
    }
    if (!r.require_end()) {
      throw nv::host::DirectError(NV_MOD_CODEC, "activeLiveActivities wire decode failed");
    }
    return out;
  }

 private:
  std::vector<uint8_t> call_bytes_method(
      uint64_t surface_token, jmethodID WidgetsHostJavaBridge::*target_mid, const char* name) {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, target_mid, mid)) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, "NvWidgetsHost is not registered");
    }
    JniLocalRef<jbyteArray> arr(
        env, static_cast<jbyteArray>(env->CallStaticObjectMethod(cls, mid, static_cast<jlong>(surface_token))));
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, std::string(name) + " threw Java exception");
    }
    if (!arr) {
      throw nv::host::DirectError(NV_MOD_UNSUPPORTED, std::string(name) + " unavailable");
    }
    const jsize n = env->GetArrayLength(arr.get());
    std::vector<uint8_t> out(static_cast<size_t>(n));
    if (n > 0) {
      env->GetByteArrayRegion(arr.get(), 0, n, reinterpret_cast<jbyte*>(out.data()));
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, std::string(name) + " byte copy failed");
      }
    }
    return out;
  }
  static JniLocalRef<jbyteArray> make_byte_array_ref(JNIEnv* env, std::span<const uint8_t> bytes) noexcept {
    try {
      jbyteArray raw = nv::host::jni::to_jbyte_array(env, bytes);
      if (raw == nullptr) {
        env->ExceptionClear();
        return {};
      }
      return JniLocalRef<jbyteArray>(env, raw);
    } catch (...) {
      if (env->ExceptionCheck()) env->ExceptionClear();
      return {};
    }
  }

  static std::string decode_jstring(JNIEnv* env, jstring s, const char* err_msg) {
    try {
      return nv::host::jni::utf8_of(env, s);
    } catch (const std::exception&) {
      if (env->ExceptionCheck()) env->ExceptionClear();
      throw nv::host::DirectError(NV_MOD_INTERNAL_ERROR, err_msg);
    }
  }

  int32_t call_live_status_method(
      uint64_t surface_token, jmethodID WidgetsHostJavaBridge::*target_mid, std::span<const uint8_t> req_wire) noexcept {
    JNIEnv* env = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    if (!acquire(env, cls, target_mid, mid)) return NV_MOD_UNSUPPORTED;
    JniLocalRef<jbyteArray> req_arr = make_byte_array_ref(env, req_wire);
    if (!req_arr) return NV_MOD_INTERNAL_ERROR;
    const jint rc = env->CallStaticIntMethod(cls, mid, static_cast<jlong>(surface_token), req_arr.get());
    req_arr.reset();
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  bool acquire(JNIEnv*& env_out, jclass& cls_out, jmethodID WidgetsHostJavaBridge::*src_mid, jmethodID& mid_out) noexcept {
    JavaVM* vm = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls_out = cls_;
      mid_out = this->*src_mid;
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
  jmethodID live_caps_ = nullptr;
  jmethodID active_live_ = nullptr;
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

  nv::hybrid::LiveActivityCapabilities liveActivityCapabilities(NvSurfaceToken surface) override {
    return java.live_activity_capabilities(surface.surface_id);
  }

  std::vector<nv::hybrid::ActiveLiveActivityInfo> activeLiveActivities(NvSurfaceToken surface) override {
    return java.active_live_activities(surface.surface_id);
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

JNIEXPORT void JNICALL Java_io_github_nativeview_modules_widgets_NvWidgetsHost_nativeEmitLiveActivityAction(
    JNIEnv* env, jclass, jstring j_activity_id, jstring j_action_id, jstring j_url) {
  if (j_activity_id == nullptr || j_action_id == nullptr) return;
  HostProvider& p = host_provider();
  NvDirectEventSink sink{nullptr, nullptr};
  {
    std::lock_guard<std::mutex> lock(p.lifecycle_mu);
    sink = p.event_sink;
  }
  try {
    const std::string activity_id = nv::host::jni::utf8_of(env, j_activity_id);
    const std::string action_id = nv::host::jni::utf8_of(env, j_action_id);
    std::optional<std::string> url;
    if (j_url != nullptr) {
      url = nv::host::jni::utf8_of(env, j_url);
    }
    (void)nv::hybrid::WidgetsHostHostRegistration::pushLiveActivityAction(
        sink, NvSurfaceToken{0u, 0u}, activity_id, action_id, url);
  } catch (...) {
    if (env->ExceptionCheck()) env->ExceptionClear();
  }
}

}  // extern "C"
