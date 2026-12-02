#include "NveAppSceneQt.hpp"

#include <nve/os_modules/ui_dispatch_qt.hpp>

#include <QApplication>
#include <QGuiApplication>
#include <QRect>
#include <QScreen>

#include <algorithm>
#include <utility>

#include <linux/NveAppSceneLinuxBadge.hpp>

namespace nve::app_scene {

QtAppSceneHost::QtAppSceneHost(NveDirectEventSink event_sink,
                               std::shared_ptr<nve::os_modules::UiDispatchGate> dispatch_gate)
    : AppSceneHostBase(event_sink),
      gate_(dispatch_gate ? std::move(dispatch_gate)
                          : std::make_shared<nve::os_modules::UiDispatchGate>()) {}

QtAppSceneHost::~QtAppSceneHost() { shutdown(); }

void QtAppSceneHost::set_desktop_app_uri(std::string app_uri) {
  desktop_app_uri_ = std::move(app_uri);
}

nve::hybrid::AppSceneCapabilities QtAppSceneHost::capabilities(NveSurfaceToken) {
  const bool wayland =
      QGuiApplication::platformName().startsWith(QStringLiteral("wayland"), Qt::CaseInsensitive) ||
      nve_as_linux_is_wayland() != 0u;
  return nve::hybrid::AppSceneCapabilities{
      .supportsMultiSurface = true,
      .supportsAccessoryMode = true,
      .supportsAnchoredFlyout = true,
      .supportsStatusItemAnchor = true,
      .supportsGlobalPositioning = !wayland,
      .supportsSheet = true,
      .supportsPip = true,
      .supportsBackdropMaterial = false,
      .supportsAppBadge = nve_as_linux_supports_app_badge() != 0u,
      .reserved0 = 0u,
      .reserved1 = 0u,
      .reserved2 = 0u,
  };
}

void QtAppSceneHost::setAppBadge(NveSurfaceToken, const std::optional<std::string>& label) {
  apply_linux_launcher_badge(desktop_app_uri_, label);
}

std::vector<nve::hybrid::DisplayInfo> QtAppSceneHost::listDisplays(NveSurfaceToken) {
  return nve::os_modules::run_sync_on_qt_main(gate_, []() -> std::vector<nve::hybrid::DisplayInfo> {
    std::vector<nve::hybrid::DisplayInfo> out;
    const QList<QScreen*> screens = QGuiApplication::screens();
    QScreen* primary = QGuiApplication::primaryScreen();
    out.reserve(static_cast<size_t>(screens.size()));
    uint32_t id = 1u;
    for (QScreen* screen : screens) {
      if (screen == nullptr) continue;
      const QRect geom = screen->geometry();
      const QRect work = screen->availableGeometry();
      const qreal dpr = screen->devicePixelRatio();
      out.push_back(nve::hybrid::DisplayInfo{
          .displayId = id++,
          .boundsX = static_cast<float>(geom.x()),
          .boundsY = static_cast<float>(geom.y()),
          .boundsWidth = static_cast<float>(std::max(1, geom.width())),
          .boundsHeight = static_cast<float>(std::max(1, geom.height())),
          .workX = static_cast<float>(work.x()),
          .workY = static_cast<float>(work.y()),
          .workWidth = static_cast<float>(std::max(1, work.width())),
          .workHeight = static_cast<float>(std::max(1, work.height())),
          .scaleFactor = dpr > 0.0 ? static_cast<float>(dpr) : 1.0f,
          .isPrimary = (screen == primary) || (primary == nullptr && id == 2u),
          .reserved0 = 0u,
          .reserved1 = 0u,
          .reserved2 = 0u,
      });
    }
    if (out.empty()) {
      out.push_back(detail::default_fallback_display());
    }
    return out;
  });
}

int32_t QtAppSceneHost::apply_os_presence(nve::hybrid::AppPresence presence) noexcept {
  const bool quit_on_last = (presence == nve::hybrid::AppPresence::Standard);
  try {
    nve::os_modules::run_sync_on_qt_main(gate_, [quit_on_last]() -> int {
      QApplication::setQuitOnLastWindowClosed(quit_on_last);
      return 0;
    });
    return NVE_MOD_OK;
  } catch (const nve::host::DirectError& e) {
    return e.code();
  } catch (...) {
    return NVE_MOD_INTERNAL_ERROR;
  }
}

void QtAppSceneHost::dispatch_ui_sync(std::function<void()> fn) {
  if (!fn) return;
  (void)nve::os_modules::run_sync_on_qt_main(gate_, [fn = std::move(fn)]() -> int {
    fn();
    return 0;
  });
}

}  // namespace nve::app_scene
