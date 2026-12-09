// Android JNI helper bridging `GpuSurfaceNative` (`AHardwareBuffer` retain/release and
// `HardwareBuffer` wrapping on Android API 26+) alongside `GpuCanvasHybridJni.generated.cpp`.
#include <jni.h>

#include <cstdint>

#if defined(__ANDROID__)
#include <dlfcn.h>
#endif

namespace {

#if defined(__ANDROID__)
struct AndroidAhbApi {
  using AcquireFn = void (*)(void*);
  using ReleaseFn = void (*)(void*);
  using ToHardwareBufferFn = jobject (*)(JNIEnv*, void*);

  AcquireFn acquire = nullptr;
  ReleaseFn release = nullptr;
  ToHardwareBufferFn to_hardware_buffer = nullptr;

  [[nodiscard]] bool available() const noexcept {
    return acquire != nullptr && release != nullptr && to_hardware_buffer != nullptr;
  }
};

const AndroidAhbApi& android_ahb_api() noexcept {
  static const AndroidAhbApi api = []() {
    AndroidAhbApi out{};
    void* lib = ::dlopen("libandroid.so", RTLD_NOW | RTLD_LOCAL);
    if (lib != nullptr) {
      out.acquire =
          reinterpret_cast<AndroidAhbApi::AcquireFn>(::dlsym(lib, "AHardwareBuffer_acquire"));
      out.release =
          reinterpret_cast<AndroidAhbApi::ReleaseFn>(::dlsym(lib, "AHardwareBuffer_release"));
      out.to_hardware_buffer = reinterpret_cast<AndroidAhbApi::ToHardwareBufferFn>(
          ::dlsym(lib, "AHardwareBuffer_toHardwareBuffer"));
    }
    return out;
  }();
  return api;
}
#endif

}  // namespace

extern "C" {

JNIEXPORT jboolean JNICALL
Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeSupportsHardwareBuffer(
    JNIEnv*, jclass) {
#if defined(__ANDROID__)
  return android_ahb_api().available() ? JNI_TRUE : JNI_FALSE;
#else
  return JNI_FALSE;
#endif
}

JNIEXPORT jboolean JNICALL
Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeRetainHardwareBuffer(
    JNIEnv*, jclass, jlong raw_handle) {
#if defined(__ANDROID__)
  if (raw_handle == 0) return JNI_FALSE;
  const auto& api = android_ahb_api();
  if (!api.available()) return JNI_FALSE;
  api.acquire(reinterpret_cast<void*>(static_cast<uintptr_t>(raw_handle)));
  return JNI_TRUE;
#else
  (void)raw_handle;
  return JNI_FALSE;
#endif
}

JNIEXPORT void JNICALL
Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeReleaseHardwareBuffer(
    JNIEnv*, jclass, jlong raw_handle) {
#if defined(__ANDROID__)
  if (raw_handle == 0) return;
  const auto& api = android_ahb_api();
  if (api.release != nullptr) {
    api.release(reinterpret_cast<void*>(static_cast<uintptr_t>(raw_handle)));
  }
#else
  (void)raw_handle;
#endif
}

JNIEXPORT jobject JNICALL
Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeWrapHardwareBuffer(
    JNIEnv* env, jclass, jlong raw_handle) {
#if defined(__ANDROID__)
  if (env == nullptr || raw_handle == 0) return nullptr;
  const auto& api = android_ahb_api();
  if (!api.available()) return nullptr;
  return api.to_hardware_buffer(env, reinterpret_cast<void*>(static_cast<uintptr_t>(raw_handle)));
#else
  (void)env;
  (void)raw_handle;
  return nullptr;
#endif
}

}  // extern "C"
