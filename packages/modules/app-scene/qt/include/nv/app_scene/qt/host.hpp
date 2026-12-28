// Thin Qt 6 Direct-FFI app-scene toolkit leaf (`AppSceneHostBase` + `QGuiApplication::screens()`
// + `QApplication::setQuitOnLastWindowClosed` residency + pure-GIO Linux launcher badge).
// `QT_NO_KEYWORDS` clean; zero Apple/Win32 OS headers or platform macros (`[INV:os-module-single-source]`).
#pragma once

#include <memory>
#include <optional>
#include <string>
#include <vector>

#include <nv/app_scene/common.hpp>
#include <nv/os_modules/ui_dispatch_gate.hpp>

namespace nv::app_scene {

class QtAppSceneHost final : public AppSceneHostBase {
 public:
  explicit QtAppSceneHost(
      NvDirectEventSink event_sink = {nullptr, nullptr},
      std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate = nullptr);
  ~QtAppSceneHost() override;

  QtAppSceneHost(const QtAppSceneHost&) = delete;
  QtAppSceneHost& operator=(const QtAppSceneHost&) = delete;

  void set_desktop_app_uri(std::string app_uri);

  nv::hybrid::AppSceneCapabilities capabilities(NvSurfaceToken surface) override;
  void setAppBadge(NvSurfaceToken surface, const std::optional<std::string>& label) override;
  std::vector<nv::hybrid::DisplayInfo> listDisplays(NvSurfaceToken surface) override;

 protected:
  void apply_progress(const detail::Progress& progress) noexcept override;
  int32_t apply_os_presence(nv::hybrid::AppPresence presence) noexcept override;
  void dispatch_ui_sync(std::function<void()> fn) override;

 private:
  std::shared_ptr<nv::os_modules::UiDispatchGate> gate_;
  std::string desktop_app_uri_{"application://io.github.nativeview.QtShell.desktop"};
};

}  // namespace nv::app_scene
