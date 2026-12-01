// Win32 Direct-FFI Linking host leaf (`ShellExecuteW` + `AssocQueryStringW` + launch-arg URI).
#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/incoming_urls.hpp>

#include <atomic>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_win {

/// Win32 `HybridLinkingHost` enforcing strict scheme validation before `ShellExecuteW` /
/// `AssocQueryStringW`, queueing launch/runtime deep links on the shared `IncomingUrls` path.
class WinLinkingHost final : public nve::hybrid::HybridLinkingHost {
 public:
  explicit WinLinkingHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinLinkingHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }
  void set_event_sink(NveDirectEventSink sink) noexcept { incoming_.set_sink(sink); }

  /// Queues an incoming deep link (broadcast unless `target` names a surface), then wakes it.
  int32_t deliver_incoming_url(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return incoming_.deliver(url, target);
  }

  /// Drops a destroyed surface's targeted deep links.
  void discard_surface(uint32_t surface_id) noexcept { incoming_.discard_surface(surface_id); }

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;
  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override { return incoming_.take(surface); }

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
  nve::linking_cxx::IncomingUrls incoming_;
};

}  // namespace nve::linking_win
