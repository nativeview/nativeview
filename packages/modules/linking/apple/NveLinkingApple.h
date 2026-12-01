#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/incoming_urls.hpp>

#include <optional>
#include <string>
#include <string_view>

namespace nve::linking::apple {

/// Apple (macOS `NSWorkspace` & iOS `UIApplication`) Direct-FFI Linking host leaf. The host app
/// forwards inbound deep links (macOS `application:openURLs:` / `continueUserActivity:`, iOS scene
/// `URLContexts` / `openURLContexts:` / `continueUserActivity:`) to `handleIncomingUrl`: the one
/// inbound path, which queues the URL and then wakes consumers.
class AppleLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  AppleLinkingHost() = default;
  ~AppleLinkingHost() override = default;

  AppleLinkingHost(const AppleLinkingHost&) = delete;
  AppleLinkingHost& operator=(const AppleLinkingHost&) = delete;

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override { return incoming_.take(surface); }

  /// Queues `url` for `target` (`surface_id == 0` = broadcast), then wakes it.
  int32_t handleIncomingUrl(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return incoming_.deliver(url, target);
  }

  /// Drops a destroyed surface's (e.g. a disconnected iOS scene's) targeted deep links.
  void discardSurface(uint32_t surface_id) noexcept { incoming_.discard_surface(surface_id); }

  /// Attaches (or, with `{nullptr, nullptr}`, detaches) the runtime's `url_received` event sink.
  void setEventSink(NveDirectEventSink sink) noexcept { incoming_.set_sink(sink); }

 private:
  nve::linking_cxx::IncomingUrls incoming_;
};

}  // namespace nve::linking::apple
