// Win32 Direct-FFI Linking host leaf backed by canonical C11 `nv_linking_win_core.{h,c}`.
#pragma once

#include <nv/linking/incoming_urls.hpp>

#include <atomic>
#include <string_view>

namespace nv::linking_win {

/// Win32 `HybridLinkingHost` enforcing strict scheme validation before `ShellExecuteW` /
/// `AssocQueryStringW`, queueing launch/runtime deep links on the shared `LinkingHostBase` path.
class WinLinkingHost final : public nv::linking_cxx::LinkingHostBase {
 public:
  explicit WinLinkingHost(void* owner_hwnd = nullptr) noexcept : owner_hwnd_(owner_hwnd) {}
  ~WinLinkingHost() override = default;

  void set_owner_hwnd(void* hwnd) noexcept { owner_hwnd_.store(hwnd, std::memory_order_release); }

  void openUrl(NvSurfaceToken surface, std::string_view url) override;
  bool canOpenUrl(NvSurfaceToken surface, std::string_view url) override;

 private:
  std::atomic<void*> owner_hwnd_{nullptr};
};

}  // namespace nv::linking_win
