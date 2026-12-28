#include <nv/app_scene/qt/host.hpp>
#include <nv/host/service_registry.hpp>

#include <nv/os_modules/ui_dispatch_qt.hpp>

#include <QApplication>
#include <QGuiApplication>
#include <QRect>
#include <QScreen>

#include <algorithm>
#include <utility>

#include <nv/app_scene/linux/badge.hpp>

namespace nv::app_scene {

QtAppSceneHost::QtAppSceneHost(NvDirectEventSink event_sink,
                               std::shared_ptr<nv::os_modules::UiDispatchGate> dispatch_gate)
    : AppSceneHostBase(event_sink),
      gate_(dispatch_gate ? std::move(dispatch_gate)
                          : std::make_shared<nv::os_modules::UiDispatchGate>()) {}

QtAppSceneHost::~QtAppSceneHost() { shutdown(); }

void QtAppSceneHost::set_desktop_app_uri(std::string app_uri) {
  desktop_app_uri_ = std::move(app_uri);
}

nv::hybrid::AppSceneCapabilities QtAppSceneHost::capabilities(NvSurfaceToken) {
  const bool wayland =
      QGuiApplication::platformName().startsWith(QStringLiteral("wayland"), Qt::CaseInsensitive) ||
      nv_as_linux_is_wayland() != 0u;
  return nv::hybrid::AppSceneCapabilities{
      .supportsMultiSurface = true,
      .supportsAccessoryMode = true,
      .supportsAnchoredFlyout = true,
      .supportsStatusItemAnchor = true,
      .supportsGlobalPositioning = !wayland,
      .supportsSheet = true,
      .supportsPip = true,
      .supportsBackdropMaterial = false,
      .supportsAppBadge = nv_as_linux_supports_app_badge() != 0u,
      .reserved0 = 0u,
      .reserved1 = 0u,
      .reserved2 = 0u,
  };
}

void QtAppSceneHost::apply_progress(const detail::Progress& p) noexcept {
  nv_as_linux_set_progress(desktop_app_uri_.c_str(), p.visible, p.failed, p.percent);
}

void QtAppSceneHost::setAppBadge(NvSurfaceToken, const std::optional<std::string>& label) {
  apply_linux_launcher_badge(desktop_app_uri_, label);
}

std::vector<nv::hybrid::DisplayInfo> QtAppSceneHost::listDisplays(NvSurfaceToken) {
  return nv::os_modules::run_sync_on_qt_main(gate_, []() -> std::vector<nv::hybrid::DisplayInfo> {
    std::vector<nv::hybrid::DisplayInfo> out;
    const QList<QScreen*> screens = QGuiApplication::screens();
    QScreen* primary = QGuiApplication::primaryScreen();
    out.reserve(static_cast<size_t>(screens.size()));
    uint32_t id = 1u;
    for (QScreen* screen : screens) {
      if (screen == nullptr) continue;
      const QRect geom = screen->geometry();
      const QRect work = screen->availableGeometry();
      const qreal dpr = screen->devicePixelRatio();
      out.push_back(nv::hybrid::DisplayInfo{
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

int32_t QtAppSceneHost::apply_os_presence(nv::hybrid::AppPresence presence) noexcept {
  const bool quit_on_last = (presence == nv::hybrid::AppPresence::Standard);
  try {
    nv::os_modules::run_sync_on_qt_main(gate_, [quit_on_last]() -> int {
      QApplication::setQuitOnLastWindowClosed(quit_on_last);
      return 0;
    });
    return NV_MOD_OK;
  } catch (const nv::host::DirectError& e) {
    return e.code();
  } catch (...) {
    return NV_MOD_INTERNAL_ERROR;
  }
}

void QtAppSceneHost::dispatch_ui_sync(std::function<void()> fn) {
  if (!fn) return;
  (void)nv::os_modules::run_sync_on_qt_main(gate_, [fn = std::move(fn)]() -> int {
    fn();
    return 0;
  });
}

namespace {
struct AppSceneQtDefaultState {
  std::mutex mu;
  std::shared_ptr<nv::host::LocalEventHub> hub;
  std::shared_ptr<QtAppSceneHost> host;
};
AppSceneQtDefaultState& default_qt_state() {
  static auto* s = new AppSceneQtDefaultState();
  return *s;
}
struct AppSceneQtAutoRegister {
  AppSceneQtAutoRegister() {
    nv::host::ServiceRegistry::register_default_provider_factory<nv::hybrid::AppSceneProvider>(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::hybrid::AppSceneProvider> {
          auto& st = default_qt_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          if (!st.host) st.host = std::make_shared<QtAppSceneHost>(st.hub->direct_event_sink());
          return st.host;
        });
    nv::host::ServiceRegistry::register_default_event_transport_factory(
        nv::hybrid::AppSceneClient::kServiceId,
        []() -> std::shared_ptr<nv::host::ServiceTransport> {
          auto& st = default_qt_state();
          std::lock_guard<std::mutex> lock(st.mu);
          if (!st.hub) st.hub = std::make_shared<nv::host::LocalEventHub>();
          return st.hub;
        });
  }
};
const AppSceneQtAutoRegister g_app_scene_qt_autoregister{};
}  // namespace

}  // namespace nv::app_scene

extern "C" void nv_app_scene_qt_autoregister_anchor() noexcept {}
