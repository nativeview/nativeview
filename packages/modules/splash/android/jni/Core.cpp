// Pure-Java Android Splash Direct-FFI leaf (JNI half of `io.github.nativeview.splash.SplashNative`,
// linked into `libnv_android_shell.so` for zero-Kotlin `android-view` and Java hosts).
#include <jni.h>

#include <nv/generated/nv_runtime_abi.generated.h>
#include <nv/host/jni.hpp>
#include <nv/host/jni_bridge.hpp>
#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/validation.h>

#include <cstdint>
#include <mutex>

namespace {

class JavaSplashBridge {
 public:
  bool bind(JNIEnv* env, jclass cls) noexcept {
    return methods_.bind(env, cls, {{{"preventAutoHideFromNative", "()I"},
                                     {"hideFromNative", "(III)I"},
                                     {"stateFromNative", "()I"},
                                     {"metricsFromNative", "([F)I"}}});
  }

  int32_t prevent_auto_hide() noexcept { return methods_.call_int(kPreventAutoHide); }

  int32_t hide(uint8_t kind, uint32_t duration_ms, uint32_t scale_x1000) noexcept {
    Methods::Target t{};
    if (const int32_t rc = methods_.target(kHide, t); rc != NV_MOD_OK) return rc;
    const jint rc = t.env->CallStaticIntMethod(
        t.cls, t.mid, static_cast<jint>(kind), static_cast<jint>(duration_ms), static_cast<jint>(scale_x1000));
    if (t.env->ExceptionCheck()) {
      t.env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    return static_cast<int32_t>(rc);
  }

  int32_t state() noexcept { return methods_.call_int(kState); }

  int32_t metrics(nv::hybrid::SplashMetrics& out) noexcept {
    Methods::Target t{};
    if (const int32_t rc = methods_.target(kMetrics, t); rc != NV_MOD_OK) return rc;
    JNIEnv* env = t.env;
    jfloatArray arr = env->NewFloatArray(6);
    if (arr == nullptr) {
      if (env->ExceptionCheck()) env->ExceptionClear();
      return NV_MOD_INTERNAL_ERROR;
    }
    const jint flags = env->CallStaticIntMethod(t.cls, t.mid, arr);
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
  using Methods = nv::host::jni::StaticMethods<4>;
  static constexpr size_t kPreventAutoHide = 0;
  static constexpr size_t kHide = 1;
  static constexpr size_t kState = 2;
  static constexpr size_t kMetrics = 3;

  Methods methods_;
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

using Provider = nv::host::jni::HostProvider<AndroidJavaSplashHost, nv::hybrid::SplashHostRegistration>;

}  // namespace

extern "C" {

JNIEXPORT jint JNICALL Java_io_github_nativeview_splash_SplashNative_nativeRegister(JNIEnv* env, jclass cls) {
  return Provider::instance().register_from(env, cls);
}

JNIEXPORT void JNICALL Java_io_github_nativeview_splash_SplashNative_nativeUnregister(JNIEnv*, jclass) {
  Provider::instance().unregister();
}

}  // extern "C"
