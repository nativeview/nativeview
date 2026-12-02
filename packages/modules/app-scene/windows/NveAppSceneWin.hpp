// Canonical Win32 + portable C++20 Direct-FFI app-scene host leaf wrapping
// `nve_app_scene_win_core.{h,c}` and `AppSceneHostBase`.
#pragma once

#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include <nve/app_scene/app_scene_common.hpp>

struct NveAsWinCore;

namespace nve::app_scene {

class WinAppSceneHost final : public AppSceneHostBase {
 public:
  explicit WinAppSceneHost(NveDirectEventSink event_sink = {nullptr, nullptr});
  ~WinAppSceneHost() override;

  WinAppSceneHost(const WinAppSceneHost&) = delete;
  WinAppSceneHost& operator=(const WinAppSceneHost&) = delete;

  void set_owner_hwnd(void* hwnd) noexcept;
  [[nodiscard]] void* owner_hwnd() const noexcept;
  [[nodiscard]] void* residency_hwnd() const noexcept;

  /// Registers and posts a coalesced wake callback on the UI thread (headless Surface 1).
  void set_headless_wake_callback(std::function<void()> cb);
  bool post_headless_wake() noexcept;

  /// Applies Win32 borderless `WS_POPUP | WS_EX_TOOLWINDOW` + DWM rounded corners.
  static int32_t apply_flyout_style(void* hwnd, nve::hybrid::SurfaceMaterial material,
                                    bool always_on_top, bool rounded = true) noexcept;
  /// Applies `WS_EX_TOOLWINDOW` (omitting `WS_EX_APPWINDOW`) for floating panels / PiP.
  static int32_t apply_tool_window_style(void* hwnd, bool always_on_top) noexcept;

  /// Returns current badge text (portable / test inspection).
  [[nodiscard]] std::optional<std::string> badge_label() const;

  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

 protected:
  int32_t apply_os_presence(nve::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  static void wake_thunk(void* ctx) noexcept;

  NveAsWinCore* core_ = nullptr;
  mutable std::mutex wake_mu_;
  std::function<void()> wake_cb_;
};

}  // namespace nve::app_scene
