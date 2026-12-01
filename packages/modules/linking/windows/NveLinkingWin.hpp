// Win32 Direct-FFI Linking host leaf backed by canonical C11 `nve_linking_win_core.{h,c}`.
#pragma once

#include <nve/linking/incoming_urls.hpp>

#include <atomic>
#include <string_view>

namespace nve::linking_win {

/// Win32 `HybridLinkingHost` enforcing strict scheme validation before `ShellExecuteW` /
/// `AssocQueryStringW`, queueing launch/runtime deep links on the shared `LinkingHostBase` path.
class WinLinkingHost final : public nve::linking_cxx::LinkingHostBase {
 public:
  explicit WinLinkingHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinLinkingHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

  void openUrl(NveSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NveSurfaceToken surface, std::string_view url) override;

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
};

}  // namespace nve::linking_win
