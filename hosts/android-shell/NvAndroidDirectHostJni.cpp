// JNI entry points exposing `NvRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers plus packed surface tokens for generated Kotlin `*HostBridge` leaves.
#include "NvAndroidSurface.hpp"

#include <cstdint>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

const NvRuntimeApi* linked_runtime_api() noexcept {
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NV_RUNTIME_ABI_VERSION ||
      api->struct_size < sizeof(NvRuntimeApi) || api->schema_hash != NV_RUNTIME_SCHEMA_HASH) {
    return nullptr;
  }
  return api;
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_registerHostOpsPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->register_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_unregisterHostOpsPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->unregister_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_registerWireBridgePtr(JNIEnv*, jclass) {
  return linked_runtime_api() != nullptr
      ? reinterpret_cast<jlong>(&nv_runtime_register_wire_bridge)
      : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_directEventEmitPtr(JNIEnv*, jclass) {
  const NvRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->direct_event_emit) : 0;
}

JNIEXPORT jlong JNICALL Java_io_github_nativeview_host_NativeRuntime_directSurfaceTokenPacked(JNIEnv*, jclass, jlong handle) {
  const nv::android::AndroidSurface* s = nv::android::surface_of(handle);
  if (s == nullptr) return 0;
  NvSurfaceToken tok{0u, 0u};
  if (s->session.direct_surface_token(&tok) != NV_RUNTIME_OK || tok.surface_id == 0u) return 0;
  return static_cast<jlong>(
      static_cast<uint64_t>(tok.surface_id) | (static_cast<uint64_t>(tok.reload_gen) << 32u));
}

}  // extern "C"
