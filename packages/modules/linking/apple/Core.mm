#import <nv/linking/apple/host.h>
#include "nv/linking/apple/core.h"

namespace nv::linking::apple {

void AppleLinkingHost::openUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  const int32_t st = nv_linking_apple_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size());
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking openUrl failed");
  }
}

bool AppleLinkingHost::canOpenUrl(NvSurfaceToken /*surface*/, std::string_view url) {
  uint8_t can = 0u;
  const int32_t st = nv_linking_apple_can_open_url(
      reinterpret_cast<const uint8_t*>(url.data()), url.size(), &can);
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking canOpenUrl failed");
  }
  return can != 0u;
}

bool AppleLinkingHost::isAppClip(NvSurfaceToken /*surface*/) {
  return nv_linking_apple_is_app_clip() != 0u;
}

void AppleLinkingHost::presentAppClipOverlay(
    NvSurfaceToken /*surface*/, nv::hybrid::AppClipOverlayPosition position) {
  const int32_t st = nv_linking_apple_present_app_clip_overlay(static_cast<uint8_t>(position));
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking presentAppClipOverlay failed");
  }
}

void AppleLinkingHost::dismissAppClipOverlay(NvSurfaceToken /*surface*/) {
  const int32_t st = nv_linking_apple_dismiss_app_clip_overlay();
  if (st != NV_LINKING_APPLE_OK) {
    throw nv::host::DirectError(st, "Apple linking dismissAppClipOverlay failed");
  }
}

namespace {
struct LinkingAppleAutoRegister {
  LinkingAppleAutoRegister() {
    auto shared_host = std::make_shared<std::shared_ptr<AppleLinkingHost>>();
    auto shared_mu = std::make_shared<std::mutex>();
    auto ensure_host = [shared_host, shared_mu]() -> std::shared_ptr<AppleLinkingHost> {
      std::lock_guard<std::mutex> lock(*shared_mu);
      if (!*shared_host) *shared_host = std::make_shared<AppleLinkingHost>();
      return *shared_host;
    };
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::LinkingProvider>(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::hybrid::LinkingProvider> {
          return ensure_host();
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::LinkingClient::kServiceId,
        [ensure_host]() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto host = ensure_host();
          auto hub = std::make_shared<nv::host::LocalEventHub>();
          host->set_event_sink(hub->direct_event_sink());
          return hub;
        });
  }
};
const LinkingAppleAutoRegister g_linking_apple_autoregister{};
}  // namespace

}  // namespace nv::linking::apple

extern "C" void nv_linking_apple_autoregister_anchor() noexcept {}
