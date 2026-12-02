#include "NveQtDirectModules.hpp"
#include "NveQtWindowManager.hpp"

#include <QApplication>
#include <QEvent>
#include <QGuiApplication>
#include <QRect>
#include <QString>
#include <QWindow>

#include <cstdlib>
#include <iostream>
#include <vector>

#define NVE_QT_WM_CHECK(expr)                                                                     \
  do {                                                                                            \
    if (!(expr)) {                                                                                \
      std::cerr << "NVE_QT_WM_CHECK failed at " << __FILE__ << ":" << __LINE__ << ": " #expr "\n"; \
      std::abort();                                                                               \
    }                                                                                             \
  } while (0)

void nve_test_qt_window_manager() {
  nve::qt::NveQtWindowManager mgr;
  bool allowPrimary = false;
  std::vector<uint32_t> closedOrder;
  int allClosedCalls = 0;

  mgr.setShouldCloseCallback([&](uint32_t sid) { return sid == 1u ? allowPrimary : true; });
  mgr.setOnWindowClosedCallback([&](uint32_t sid) { closedOrder.push_back(sid); });
  mgr.setOnAllWindowsClosedCallback([&]() { ++allClosedCalls; });

  auto* w1 = mgr.openWindow({
      .surface_id = 1u,
      .title = QStringLiteral("Qt Primary"),
      .width = 640,
      .height = 420,
  });
  auto* w2 = mgr.openWindow({
      .surface_id = 2u,
      .title = QStringLiteral("Qt Inspector"),
      .width = 360,
      .height = 300,
  });
  NVE_QT_WM_CHECK(w1 != nullptr && w2 != nullptr && w1 != w2);
  NVE_QT_WM_CHECK(mgr.windowCount() == 2u);
  NVE_QT_WM_CHECK(mgr.focusedSurfaceId() == 2u);
  NVE_QT_WM_CHECK(mgr.openWindow({.surface_id = 1u, .title = QStringLiteral("Dup")}) == nullptr);

  NVE_QT_WM_CHECK(mgr.setTitle(1u, QStringLiteral("Qt Primary Updated")));
  NVE_QT_WM_CHECK(w1->windowTitle() == QStringLiteral("Qt Primary Updated"));
  NVE_QT_WM_CHECK(mgr.setBounds(1u, QRect(40, 50, 800, 520)));
  NVE_QT_WM_CHECK(w1->width() == 800 && w1->height() == 520);

  auto* w3 = mgr.openWindow({
      .surface_id = 3u,
      .title = QStringLiteral("Qt Modal"),
      .width = 320,
      .height = 180,
      .parent_surface_id = 1u,
      .modal = true,
      .cascade_close = true,
  });
  auto* w4 = mgr.openWindow({
      .surface_id = 4u,
      .title = QStringLiteral("Qt Popover"),
      .width = 200,
      .height = 120,
      .parent_surface_id = 3u,
      .cascade_close = true,
  });
  NVE_QT_WM_CHECK(w3 != nullptr && w4 != nullptr);
  NVE_QT_WM_CHECK(mgr.activeModalBlocker(1u) == 3u);
  NVE_QT_WM_CHECK(!mgr.focusWindow(1u));
  NVE_QT_WM_CHECK(mgr.focusWindow(2u));

  // Vetoed close on primary preserves all 4 windows.
  NVE_QT_WM_CHECK(!mgr.requestClose(1u));
  NVE_QT_WM_CHECK(mgr.windowCount() == 4u && allClosedCalls == 0);

  // Allowed close on primary cascades 4 -> 3 -> 1, leaving independent window 2 open.
  allowPrimary = true;
  NVE_QT_WM_CHECK(mgr.requestClose(1u));
  NVE_QT_WM_CHECK(mgr.windowCount() == 1u && allClosedCalls == 0);
  NVE_QT_WM_CHECK((closedOrder == std::vector<uint32_t>{4u, 3u, 1u}));

  // Closing final window triggers all-closed callback in Standard presence.
  NVE_QT_WM_CHECK(mgr.requestClose(2u));
  NVE_QT_WM_CHECK(mgr.windowCount() == 0u && allClosedCalls == 1);

  // Accessory presence keeps Qt app resident (`quitOnLastWindowClosed() == false`),
  // supports zero-window headless controller, translucent flyout flags, WindowDeactivate dismiss,
  // hibernation, and Quick `releaseResources()` hook.
  mgr.setPresence(2u /* Accessory */);
  NVE_QT_WM_CHECK(!mgr.shouldExitOnLastWindowClosed());
  NVE_QT_WM_CHECK(!QGuiApplication::quitOnLastWindowClosed());

  auto* ctrl = mgr.openHeadlessController(10u);
  NVE_QT_WM_CHECK(ctrl != nullptr && !ctrl->isVisible() && mgr.visibleCount() == 0u);

  uint32_t dismissedSid = 0u;
  mgr.setOnFlyoutDismissedCallback([&](uint32_t sid) { dismissedSid = sid; });
  auto* flyout = mgr.openWindow({
      .surface_id = 11u,
      .title = QStringLiteral("Tray Flyout"),
      .x = 120,
      .y = 40,
      .width = 300,
      .height = 220,
      .always_on_top = true,
      .borderless_flyout = true,
      .transient_dismiss = true,
      .hibernate_on_dismiss = true,
      .intrinsic_sizing = true,
      .min_width = 160.0f,
      .min_height = 100.0f,
      .max_width = 360.0f,
      .max_height = 400.0f,
      .anchor_rect = NveWmRect{110.0f, 0.0f, 24.0f, 24.0f},
  });
  NVE_QT_WM_CHECK(flyout != nullptr);
  NVE_QT_WM_CHECK((flyout->windowFlags() & Qt::FramelessWindowHint) != 0);
  NVE_QT_WM_CHECK((flyout->windowFlags() & Qt::WindowStaysOnTopHint) != 0);
  NVE_QT_WM_CHECK(flyout->testAttribute(Qt::WA_TranslucentBackground));
  NVE_QT_WM_CHECK(mgr.measureAndResizeFlyout(11u, NveWmRect{0.0f, 0.0f, 1280.0f, 800.0f}));

  // WindowDeactivate dismisses & hibernates transient flyout + records toggle debounce.
  QEvent deact(QEvent::WindowDeactivate);
  QCoreApplication::sendEvent(flyout, &deact);
  NVE_QT_WM_CHECK(dismissedSid == 11u);
  NVE_QT_WM_CHECK(mgr.isHibernated(11u));
  NVE_QT_WM_CHECK(mgr.showWindow(11u, NveWmRect{120.0f, 40.0f, 280.0f, 200.0f}));
  NVE_QT_WM_CHECK(!mgr.isHibernated(11u));

  // Quick window hibernation invokes the `QQuickWindow::releaseResources` hook.
  QWindow quickWin;
  int releaseCount = 0;
  NVE_QT_WM_CHECK(mgr.attachQuickWindow(
      {.surface_id = 12u, .title = QStringLiteral("Quick Flyout"), .width = 240, .height = 180,
       .borderless_flyout = true},
      &quickWin, nullptr, [&] { ++releaseCount; }, false));
  NVE_QT_WM_CHECK(mgr.hibernateWindow(12u));
  NVE_QT_WM_CHECK(releaseCount == 1 && mgr.isHibernated(12u));
  NVE_QT_WM_CHECK(mgr.closeWindow(12u));

  // Closing all windows in Accessory presence must NOT trigger `allWindowsClosed`.
  NVE_QT_WM_CHECK(mgr.closeWindow(11u));
  NVE_QT_WM_CHECK(mgr.closeWindow(10u));
  NVE_QT_WM_CHECK(mgr.windowCount() == 0u && allClosedCalls == 1);

  // Restore Standard presence so subsequent tests observe default Qt quit behavior.
  mgr.setPresence(1u /* Standard */);
  NVE_QT_WM_CHECK(QGuiApplication::quitOnLastWindowClosed());

  // Exercise QtAppSceneHost Direct-FFI ops & callbacks.
  nve::app_scene::QtAppSceneHost appScene;
  const auto caps = appScene.capabilities(NveSurfaceToken{1u, 1u});
  NVE_QT_WM_CHECK(caps.supportsMultiSurface && caps.supportsAnchoredFlyout);
  const auto displays = appScene.listDisplays(NveSurfaceToken{1u, 1u});
  NVE_QT_WM_CHECK(!displays.empty() && displays[0].scaleFactor > 0.0f);
  int openedScenes = 0;
  nve::app_scene::SceneHostCallbacks cb{};
  cb.on_realize_surface = [&](uint32_t, const nve::hybrid::SurfaceOpenSpec&,
                              const nve::hybrid::ScreenRect&) { ++openedScenes; };
  appScene.set_callbacks(std::move(cb));
  nve::hybrid::SurfaceOpenSpec sc{};
  sc.surfaceKey = "tray-flyout";
  sc.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
  sc.title = "Tray";
  sc.initialBounds = nve::hybrid::ScreenRect{0.0f, 0.0f, 260.0f, 180.0f};
  sc.anchorKind = nve::hybrid::FlyoutAnchorKind::ScreenRect;
  sc.anchorRect = nve::hybrid::ScreenRect{40.0f, 0.0f, 24.0f, 24.0f};
  sc.chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
  sc.sizing = nve::hybrid::FlyoutSizing::Fixed;
  const uint32_t sid = appScene.openSurface(NveSurfaceToken{1u, 1u}, sc);
  NVE_QT_WM_CHECK(sid != 0u && openedScenes == 1);
  appScene.closeSurface(NveSurfaceToken{1u, 1u}, sid, true);
}
