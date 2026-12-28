// Canonical Win32 + portable C++20 Direct-FFI app-scene host leaf wrapping
// `nv_app_scene_win_core.{h,c}` and `AppSceneHostBase`.
#pragma once

#include <cstdint>
#include <functional>
#include <memory>
#include <mutex>
#include <optional>
#include <string>
#include <vector>

#include <nv/app_scene/common.hpp>

struct NvAsWinCore;

namespace nv::app_scene {

class WinAppSceneHost final : public AppSceneHostBase {
 public:
  explicit WinAppSceneHost(NvDirectEventSink event_sink = {nullptr, nullptr});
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
  static int32_t apply_flyout_style(void* hwnd, nv::hybrid::SurfaceMaterial material,
                                    bool always_on_top, bool rounded = true) noexcept;
  /// Applies `WS_EX_TOOLWINDOW` (omitting `WS_EX_APPWINDOW`) for floating panels / PiP.
  static int32_t apply_tool_window_style(void* hwnd, bool always_on_top) noexcept;

  /// Returns current badge text (portable / test inspection).
  [[nodiscard]] std::optional<std::string> badge_label() const;

  nv::hybrid::AppSceneCapabilities capabilities(NvSurfaceToken surface) override;
  void setAppBadge(NvSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nv::hybrid::DisplayInfo> listDisplays(NvSurfaceToken surface) override;

 protected:
  void apply_progress(const detail::Progress& progress) noexcept override;
  int32_t apply_os_presence(nv::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  static void wake_thunk(void* ctx) noexcept;

  NvAsWinCore* core_ = nullptr;
  mutable std::mutex wake_mu_;
  std::function<void()> wake_cb_;
};

}  // namespace nv::app_scene
