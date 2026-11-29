// Win32 Direct-FFI Linking host leaf (`ShellExecuteW` + `AssocQueryStringW` + launch-arg URI).
#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/linking_validate.hpp>

#include <atomic>
#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_win {

/// Win32 `HybridLinkingHost` enforcing strict scheme validation before `ShellExecuteW` /
/// `AssocQueryStringW` and forwarding launch/runtime deep links via `initialUrl` + `url_received`.
class WinLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  explicit WinLinkingHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinLinkingHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }
  void set_event_sink(NveDirectEventSink sink, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept;
  void set_initial_url(std::optional<std::string> url);

  /// Validates, enqueues onto the bounded FIFO queue, and pushes an incoming deep-link URL via
  /// `LinkingHostRegistration::pushUrlReceived` (if an event sink is attached).
  int32_t deliver_incoming_url(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u});

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> initialUrl(NveSurfaceToken surface) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override;

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  mutable std::mutex mu_;
  std::optional<std::string> initial_url_;
  nve::linking_cxx::PendingUrlQueue pending_urls_;
  NveDirectEventSink event_sink_{nullptr, nullptr};
  NveSurfaceToken event_target_{0u, 0u};
};

}  // namespace nve::linking_win
