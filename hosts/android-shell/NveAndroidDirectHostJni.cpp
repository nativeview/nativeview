// JNI entry points exposing `NveRuntimeApi` v8 Direct-FFI host registration & push-event
// function pointers, packed surface tokens for generated Kotlin `*HostBridge` leaves, and a thin
// zero-Kotlin C++ `NveModLinkingHostOps` provider backed by `nve::linking_cxx::PendingUrlQueue`
// for the pure-Java `hosts/android-shell` host.
#include "NveAndroidSurface.hpp"

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/linking_validate.hpp>

#include <cstdint>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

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

/// Thin C++ `HybridLinkingHost` used by the pure-Java `NveMainActivity` (zero Kotlin stdlib dep).
class AndroidCxxLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  void openUrl(NveSurfaceToken /*surface*/, std::string_view url) override {
    (void)nve::linking_cxx::validate_linking_url(url);
    throw nve::host::DirectError(
        NVE_MOD_UNSUPPORTED,
        "native android-shell linking provider requires Kotlin AndroidLinkingHost for openUrl");
  }

  bool canOpenUrl(NveSurfaceToken /*surface*/, std::string_view url) override {
    (void)nve::linking_cxx::validate_linking_url(url);
    return false;
  }

  std::optional<std::string> initialUrl(NveSurfaceToken /*surface*/) override {
    std::lock_guard<std::mutex> lock(mu_);
    return initial_url_;
  }

  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override {
    return pending_urls_.take(surface);
  }

  int32_t enqueue_url(uint32_t surface_id, std::string_view raw_url, const NveRuntimeApi* api) noexcept {
    const auto validated = pending_urls_.try_enqueue(raw_url, surface_id);
    if (!validated.has_value()) return NVE_MOD_INVALID_ARG;
    {
      std::lock_guard<std::mutex> lock(mu_);
      if (!initial_url_.has_value()) {
        initial_url_ = *validated;
      }
    }
    if (api == nullptr || api->direct_event_emit == nullptr) {
      return NVE_MOD_OK;
    }
    const NveDirectEventSink sink{nullptr, api->direct_event_emit};
    const NveSurfaceToken target{surface_id, 0u};
    return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, target, *validated);
  }

  void reset_state() noexcept {
    pending_urls_.clear();
    std::lock_guard<std::mutex> lock(mu_);
    initial_url_.reset();
  }

 private:
  mutable std::mutex mu_;
  std::optional<std::string> initial_url_;
  nve::linking_cxx::PendingUrlQueue pending_urls_;
};

struct NativeLinkingProvider {
  std::mutex lifecycle_mu;
  uint32_t ref_count = 0u;
  AndroidCxxLinkingHost host;
  nve::hybrid::LinkingHostRegistration reg{host};
};

NativeLinkingProvider& native_linking_provider() {
  static NativeLinkingProvider provider;
  return provider;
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

JNIEXPORT jint JNICALL Java_dev_nve_host_NativeRuntime_registerNativeLinkingHost(JNIEnv*, jclass) {
  const NveRuntimeApi* api = linked_runtime_api();
  if (api == nullptr || api->register_host_ops == nullptr || api->unregister_host_ops == nullptr) {
    return NVE_MOD_UNSUPPORTED;
  }
  auto& provider = native_linking_provider();
  std::lock_guard<std::mutex> lock(provider.lifecycle_mu);
  if (provider.ref_count == 0u) {
    const int32_t rc = provider.reg.register_with(
        api->register_host_ops, api->unregister_host_ops, &nve_runtime_register_wire_bridge);
    if (rc < 0) return rc;
  }
  provider.ref_count += 1u;
  return NVE_MOD_OK;
}

JNIEXPORT void JNICALL Java_dev_nve_host_NativeRuntime_unregisterNativeLinkingHost(JNIEnv*, jclass) {
  auto& provider = native_linking_provider();
  std::lock_guard<std::mutex> lock(provider.lifecycle_mu);
  if (provider.ref_count == 0u) return;
  provider.ref_count -= 1u;
  if (provider.ref_count == 0u) {
    provider.reg.unregister();
    provider.host.reset_state();
  }
}

JNIEXPORT jint JNICALL Java_dev_nve_host_NativeRuntime_enqueueLinkingUrl(
    JNIEnv* env, jclass, jint surface_id, jstring url) {
  if (env == nullptr || url == nullptr) return NVE_MOD_INVALID_ARG;
  const std::string utf8 = nve::android::utf8_of(env, url);
  const uint32_t sid = surface_id > 0 ? static_cast<uint32_t>(surface_id) : 0u;
  return native_linking_provider().host.enqueue_url(sid, utf8, linked_runtime_api());
}

}  // extern "C"
