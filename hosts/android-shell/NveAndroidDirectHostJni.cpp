// JNI entry points exposing `NveRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers plus packed surface tokens for generated Kotlin `*HostBridge` leaves.
#include "NveAndroidSurface.hpp"

#include <cstdint>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

const NveRuntimeApi* linked_runtime_api() noexcept {
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  if (api == nullptr || api->abi_version != NVE_RUNTIME_ABI_VERSION ||
      api->struct_size < sizeof(NveRuntimeApi) || api->schema_hash != NVE_RUNTIME_SCHEMA_HASH) {
    return nullptr;
  }
  return api;
}

}  // namespace

extern "C" {

JNIEXPORT jlong JNICALL Java_dev_nve_host_NativeRuntime_registerHostOpsPtr(JNIEnv*, jclass) {
  const NveRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->register_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_dev_nve_host_NativeRuntime_unregisterHostOpsPtr(JNIEnv*, jclass) {
  const NveRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->unregister_host_ops) : 0;
}

JNIEXPORT jlong JNICALL Java_dev_nve_host_NativeRuntime_registerWireBridgePtr(JNIEnv*, jclass) {
  return linked_runtime_api() != nullptr
      ? reinterpret_cast<jlong>(&nve_runtime_register_wire_bridge)
      : 0;
}

JNIEXPORT jlong JNICALL Java_dev_nve_host_NativeRuntime_directEventEmitPtr(JNIEnv*, jclass) {
  const NveRuntimeApi* api = linked_runtime_api();
  return api != nullptr ? reinterpret_cast<jlong>(api->direct_event_emit) : 0;
}

JNIEXPORT jlong JNICALL Java_dev_nve_host_NativeRuntime_directSurfaceTokenPacked(JNIEnv*, jclass, jlong handle) {
  const nve::android::AndroidSurface* s = nve::android::surface_of(handle);
  if (s == nullptr) return 0;
  NveSurfaceToken tok{0u, 0u};
  if (s->session.direct_surface_token(&tok) != NVE_RUNTIME_OK || tok.surface_id == 0u) return 0;
  return static_cast<jlong>(
      static_cast<uint64_t>(tok.surface_id) | (static_cast<uint64_t>(tok.reload_gen) << 32u));
}

}  // extern "C"
