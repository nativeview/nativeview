// Thin Qt 6 Direct-FFI app-scene toolkit leaf (`AppSceneHostBase` + `QGuiApplication::screens()`
// + `QApplication::setQuitOnLastWindowClosed` residency + pure-GIO Linux launcher badge).
// `QT_NO_KEYWORDS` clean; zero Apple/Win32 OS headers or platform macros (`[INV:os-module-single-source]`).
#pragma once

#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nve/app_scene/app_scene_common.hpp>
#include <nve/os_modules/ui_dispatch_gate.hpp>

namespace nve::app_scene {

class QtAppSceneHost final : public AppSceneHostBase {
 public:
  explicit QtAppSceneHost(
      NveDirectEventSink event_sink = {nullptr, nullptr},
      std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~QtAppSceneHost() override;

  QtAppSceneHost(const QtAppSceneHost&) = delete;
  QtAppSceneHost& operator=(const QtAppSceneHost&) = delete;

  void set_desktop_app_uri(std::string app_uri);

  nve::hybrid::AppSceneCapabilities capabilities(NveSurfaceToken surface) override;
  void setAppBadge(NveSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nve::hybrid::DisplayInfo> listDisplays(NveSurfaceToken surface) override;

 protected:
  int32_t apply_os_presence(nve::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  std::shared_ptr<nve::os_modules::UiDispatchGate> gate_;
  std::string desktop_app_uri_{"application://dev.nve.QtShell.desktop"};
};

}  // namespace nve::app_scene
