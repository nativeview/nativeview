// Pure-Java Android Splash Direct-FFI leaf (JNI half of `io.github.nativeview.splash.SplashNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/validation.h>

#include <cstdint>
#include <mutex>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

class JavaSplashBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    if (cls_ != nullptr) return true;
    if (env->GetJavaVM(&vm_) != JNI_OK) return false;
    prevent_auto_hide_ = env->GetStaticMethodID(cls, "preventAutoHideFromNative", "()I");
    hide_ = env->GetStaticMethodID(cls, "hideFromNative", "(III)I");
    state_ = env->GetStaticMethodID(cls, "stateFromNative", "()I");
    metrics_ = env->GetStaticMethodID(cls, "metricsFromNative", "([F)I");
    if (prevent_auto_hide_ == nullptr || hide_ == nullptr || state_ == nullptr ||
        metrics_ == nullptr) {
      env->ExceptionClear();
      return false;
    }
    cls_ = static_cast<jclass>(env->NewGlobalRef(cls));
    return cls_ != nullptr;
  }

  int32_t prevent_auto_hide() noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = prevent_auto_hide_;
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

  int32_t hide(uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = hide_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    const jint rc = env->CallStaticIntMethod(
        cls, mid, static_cast<jint>(kind), static_cast<jint>(duration_ms),
        static_cast<jint>(scale_x1000));
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  int32_t state() noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = state_;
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

  int32_t metrics(nv::hybrid::SplashMetrics& out) noexcept {
    JavaVM* vm = nullptr;
    jclass cls = nullptr;
    jmethodID mid = nullptr;
    {
      std::lock_guard<std::mutex> lock(mu_);
      vm = vm_;
      cls = cls_;
      mid = metrics_;
    }
    if (vm == nullptr || cls == nullptr || mid == nullptr) return NV_MOD_UNSUPPORTED;
    JNIEnv* env = nv::host::jni::thread_env(vm);
    if (env == nullptr) return NV_MOD_INTERNAL_ERROR;
    jfloatArray arr = env->NewFloatArray(6);
    if (arr == nullptr) {
      if (env->ExceptionCheck()) env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    const jint flags = env->CallStaticIntMethod(cls, mid, arr);
    if (env->ExceptionCheck()) {
      env->ExceptionClear();
      env->DeleteLocalRef(arr);
      return NV_MOD_INTERNAL_ERROR;
    }
    jfloat vals[6] = {0.0f, 0.0f, 0.0f, 0.0f, 0.0f, 0.0f};
    if (flags >= 0) {
      env->GetFloatArrayRegion(arr, 0, 6, vals);
      if (env->ExceptionCheck()) {
        env->ExceptionClear();
        env->DeleteLocalRef(arr);
        return NV_MOD_INTERNAL_ERROR;
      }
    }
    env->DeleteLocalRef(arr);
    if (flags < 0) return static_cast<int32_t>(flags);

    out.visible = (flags & 1) != 0;
    out.hasIconRect = (flags & 2) != 0;
    out.iconX = vals[0];
    out.iconY = vals[1];
    out.iconWidth = vals[2];
    out.iconHeight = vals[3];
    out.viewportWidth = vals[4];
    out.viewportHeight = vals[5];
    return NV_MOD_OK;
  }

 private:
  std::mutex mu_;
  JavaVM* vm_ = nullptr;
  jclass cls_ = nullptr;
  jmethodID prevent_auto_hide_ = nullptr;
  jmethodID hide_ = nullptr;
  jmethodID state_ = nullptr;
  jmethodID metrics_ = nullptr;
};

class AndroidJavaSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  void preventAutoHide(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.prevent_auto_hide();
    if (rc < 0) throw nv::host::DirectError(rc, "SplashNative.preventAutoHide failed");
  }

  void hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) override {
    if (!nv_splash_is_valid_exit(
            static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash exit parameters");
    }
    const int32_t rc = java.hide(
        static_cast<uint8_t>(exit.kind), exit.durationMs, exit.scaleX1000);
    if (rc < 0) throw nv::host::DirectError(rc, "SplashNative.hide failed");
  }

  nv::hybrid::SplashState state(NvSurfaceToken /*surface*/) override {
    const int32_t rc = java.state();
    if (rc < 0) throw nv::host::DirectError(rc, "SplashNative.state failed");
    return nv::hybrid::decode_SplashState(static_cast<NvHybridSplashState>(rc));
  }

  nv::hybrid::SplashMetrics metrics(NvSurfaceToken /*surface*/) override {
    nv::hybrid::SplashMetrics out{};
    const int32_t rc = java.metrics(out);
    if (rc < 0) throw nv::host::DirectError(rc, "SplashNative.metrics failed");
    if (!nv_splash_is_valid_metrics(
            out.iconX, out.iconY, out.iconWidth, out.iconHeight, out.viewportWidth,
            out.viewportHeight)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash metrics");
    }
    return out;
  }

  JavaSplashBridge java;
};

struct Provider {
  std::mutex lifecycle_mu;
  bool registered = false;
  AndroidJavaSplashHost host;
  nv::hybrid::SplashHostRegistration reg{host};
};

Provider& provider() noexcept {
  static Provider* const p = new Provider();
  return *p;
}

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_splash_SplashNative_nativeRegister(
    JNIEnv* env, jclass cls) {
  const NvRuntimeApi* api = nv::host::jni::runtime_api_for_host_ops();
  if (api == nullptr) return NV_MOD_UNSUPPORTED;
  Provider& p = provider();
  if (!p.host.java.bind(env, cls)) return NV_MOD_INTERNAL_ERROR;
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (p.registered) return NV_MOD_OK;
  const int32_t rc = p.reg.register_with(
      api->register_host_ops, api->unregister_host_ops, &nv_runtime_register_wire_bridge);
  if (rc < 0) return rc;
  p.registered = true;
  return NV_MOD_OK;
}

JNIEXPORT void JNICALL Java_io_github_nativeview_splash_SplashNative_nativeUnregister(
    JNIEnv*, jclass) {
  Provider& p = provider();
  std::lock_guard<std::mutex> lock(p.lifecycle_mu);
  if (!p.registered) return;
  p.reg.unregister();
  p.registered = false;
}

}  // extern "C"
