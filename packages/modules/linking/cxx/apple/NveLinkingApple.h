#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>

#include <memory>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking::apple {

/// Apple (macOS `NSWorkspace`/`NSAppleEventManager` & iOS `UIApplication`/`openURLContexts`)
/// Direct-FFI Linking host leaf.
class AppleLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  AppleLinkingHost();
  ~AppleLinkingHost() override;

  AppleLinkingHost(const AppleLinkingHost&) = delete;
  AppleLinkingHost& operator=(const AppleLinkingHost&) = delete;

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> initialUrl(NveSurfaceToken surface) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override;

  /// Records the launch deep-link URL and seeds the pending URL queue without emitting `url_received`.
  void setInitialUrl(std::string_view url);

  /// Validates and enqueues `url` onto the bounded FIFO queue, latches `initial_url` if unset,
  /// and pushes a `url_received` wake event to the active sink (if attached).
  int32_t handleIncomingUrl(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u});

  /// Attaches `sink` for `url_received` events (and on macOS installs the `kAEGetURL` handler).
  void startObserving(NveDirectEventSink sink);

  /// Detaches the event sink and removes any OS deep-link handler.
  void stopObserving();

 private:
  struct State;
  std::shared_ptr<State> state_;
};

}  // namespace nve::linking::apple
