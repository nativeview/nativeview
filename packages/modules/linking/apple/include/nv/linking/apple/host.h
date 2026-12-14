#pragma once

#include <nv/linking/incoming_urls.hpp>

#include <string_view>

namespace nv::linking::apple {

/// Apple (macOS `NSWorkspace` & iOS `UIApplication`) Direct-FFI Linking host leaf backed by
/// `NativeViewLinkingAppleCore` (`nv_linking_apple_core.{h,m}`). The host app forwards inbound deep
/// links (macOS `application:openURLs:` / `continueUserActivity:`, iOS scene `URLContexts`) to
/// `handleIncomingUrl` / `deliver_incoming_url`.
class AppleLinkingHost final : public nv::linking_cxx::LinkingHostBase {
 public:
  AppleLinkingHost() = default;
  ~AppleLinkingHost() override = default;

  void openUrl(NvSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NvSurfaceToken surface, std::string_view url) override;
  bool isAppClip(NvSurfaceToken surface) override;
  void presentAppClipOverlay(NvSurfaceToken surface, nv::hybrid::AppClipOverlayPosition position) override;
  void dismissAppClipOverlay(NvSurfaceToken surface) override;

  /// CamelCase aliases used by `macos-shell` and `ios-shell`.
  int32_t handleIncomingUrl(
      std::string_view url, NvSurfaceToken target = NvSurfaceToken{0u, 0u}) noexcept {
    return deliver_incoming_url(url, target);
  }
  void discardSurface(uint32_t surface_id) noexcept { discard_surface(surface_id); }
  void setEventSink(NvDirectEventSink sink) noexcept { set_event_sink(sink); }
};

}  // namespace nv::linking::apple
