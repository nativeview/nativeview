#pragma once

#include <nve/linking/incoming_urls.hpp>

#include <string_view>

namespace nve::linking::apple {

/// Apple (macOS `NSWorkspace` & iOS `UIApplication`) Direct-FFI Linking host leaf backed by
/// `NveLinkingAppleCore` (`nve_linking_apple_core.{h,m}`). The host app forwards inbound deep
/// links (macOS `application:openURLs:` / `continueUserActivity:`, iOS scene `URLContexts`) to
/// `handleIncomingUrl` / `deliver_incoming_url`.
class AppleLinkingHost final : public nve::linking_cxx::LinkingHostBase {
 public:
  AppleLinkingHost() = default;
  ~AppleLinkingHost() override = default;

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;

  /// CamelCase aliases used by `macos-shell` and `ios-shell`.
  int32_t handleIncomingUrl(
      std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return deliver_incoming_url(url, target);
  }
  void discardSurface(uint32_t surface_id) noexcept { discard_surface(surface_id); }
  void setEventSink(NveDirectEventSink sink) noexcept { set_event_sink(sink); }
};

}  // namespace nve::linking::apple
