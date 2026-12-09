// Android JNI helper bridging `GpuSurfaceNative` (`AHardwareBuffer` retain/release,
// `HardwareBuffer` wrapping on Android API 26+, and wire-safe `nv pair` bridge registration)
// alongside `GpuCanvasHybridJni.generated.cpp`.
#include <jni.h>

#include <nv/gpu_canvas/GpuCanvasHybridSpec.generated.hpp>

#include <cstdint>

#if defined(__ANDROID__)
#include <dlfcn.h>
#endif

namespace {

int32_t wire_to_direct_gpu_surface_android_safe(const void* raw_ops,
                                                NvSurfaceToken surface,
                                                uint64_t request_id,
                                                uint32_t method_id,
                                                const uint8_t* req_ptr,
                                                size_t req_len,
                                                NvAsyncBytesDone on_done,
                                                void* done_ctx) noexcept {
  if (!raw_ops) return NV_MOD_NULL_HANDLE;
  if (!nv::host::valid_slice(req_ptr, req_len)) return NV_MOD_INVALID_ARG;
  const auto* ops = static_cast<const NvModGpuSurfaceHostOps*>(raw_ops);
  if (ops->abi_version != NV_DIRECT_ABI_VERSION ||
      ops->struct_size < static_cast<uint32_t>(sizeof(NvModGpuSurfaceHostOps)) ||
      ops->interface_id != NV_MOD_GPU_SURFACE_SERVICE_ID ||
      ops->schema_hash != NV_MOD_GPU_SURFACE_SCHEMA_HASH) {
    return NV_MOD_SCHEMA_MISMATCH;
  }

  // Reject raw-pointer GPU handles arriving over remote wire transport (`nv pair`) so untrusted
  // remote `uint64_t` values can never reach `AHardwareBuffer_acquire`.
  if (method_id == NV_MOD_GPU_SURFACE_METHOD_PUBLISH_GPU_FRAME) {
    return NV_MOD_UNSUPPORTED;
  }

  // Strip local-process GPU handle capabilities from remote `CAPABILITIES` replies.
  if (method_id == NV_MOD_GPU_SURFACE_METHOD_CAPABILITIES) {
    if (!on_done) return NV_MOD_INVALID_ARG;
    if (!ops->capabilities) return NV_MOD_UNSUPPORTED;
    if (req_len != 0u) return NV_MOD_CODEC;
    const NvSurfaceToken canon = nv::host::canonicalize_surface_token(surface);
    NvHybridGpuSurfaceCapabilities out_raw{};
    const int32_t st = ops->capabilities(ops->host_ctx, canon, &out_raw);
    if (st < 0) return st;
    if (st != NV_MOD_OK) return NV_MOD_CODEC;
    out_raw.supports_iosurface = false;
    out_raw.supports_d3d11_shared_handle = false;
    out_raw.supports_dmabuf = false;
    out_raw.supports_ahardware_buffer = false;
    out_raw.preferred_backing = NV_HYBRID_GPU_SURFACE_BACKING_KIND_CPU_BUFFER;
    out_raw.supported = out_raw.supports_cpu_fallback;
    try {
      nv::host::WireWriter rw;
      const auto val = nv::hybrid::GpuSurfaceCapabilities::from_abi(out_raw);
      val.encode_wire(rw);
      if (!rw.ok()) return NV_MOD_CODEC;
      nv::host::invoke_async_done(on_done, done_ctx, request_id, NV_MOD_OK, rw.bytes());
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_INTERNAL_ERROR;
    }
  }

  return nv::hybrid::GpuSurfaceHostRegistration::wire_to_direct_gpu_surface(
      raw_ops, surface, request_id, method_id, req_ptr, req_len, on_done, done_ctx);
}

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
Java_io_github_nativeview_modules_gpu_1canvas_GpuSurfaceNative_nativeRegisterWireSafeBridge(
    JNIEnv*, jclass, jlong wire_reg_fn_ptr) {
  if (wire_reg_fn_ptr == 0) return JNI_FALSE;
  auto wire_reg_fn =
      reinterpret_cast<NvDirectRegisterWireBridgeFn>(static_cast<uintptr_t>(wire_reg_fn_ptr));
  const int32_t rc = wire_reg_fn(NV_MOD_GPU_SURFACE_SERVICE_ID, NV_MOD_GPU_SURFACE_SCHEMA_HASH,
                                 &wire_to_direct_gpu_surface_android_safe);
  return rc >= 0 ? JNI_TRUE : JNI_FALSE;
}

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
