#include "NveQtDirectModules.hpp"
#include "NveQtStatePersister.hpp"
#include "NveQtWindowManager.hpp"

#include <nve/os_modules/app_scene_wm_wiring.hpp>

#include <QApplication>
#include <QCloseEvent>
#include <QCoreApplication>
#include <QEvent>
#include <QGuiApplication>
#include <QRect>
#include <QString>
#include <QWindow>

#include <cmath>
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

namespace {

struct CapturedQtAppSceneEvent {
  uint32_t event_id = 0u;
  uint32_t surface_id = 0u;
  uint8_t lifecycle_kind = 0u;
  nve::hybrid::SurfaceBoundsUpdate bounds{};
};

int32_t capture_qt_app_scene_event(void* ctx, NveSurfaceToken, NveHostServiceId service_id,
                                   uint32_t event_id, uint32_t, const uint8_t* ptr,
                                   size_t len) noexcept {
  if (ctx == nullptr || service_id != NVE_MOD_APP_SCENE_SERVICE_ID) return NVE_MOD_OK;
  auto* events = static_cast<std::vector<CapturedQtAppSceneEvent>*>(ctx);
  CapturedQtAppSceneEvent ev{};
  ev.event_id = event_id;
  if (ptr != nullptr && len >= 5u && event_id == NVE_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE) {
    nve::host::WireReader r(std::span<const uint8_t>(ptr, len));
    ev.surface_id = r.read_u32();
    ev.lifecycle_kind = r.read_u8();
  } else if (ptr != nullptr && len >= 24u &&
             event_id == NVE_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED) {
    nve::host::WireReader r(std::span<const uint8_t>(ptr, len));
    (void)ev.bounds.decode_wire(r);
    ev.surface_id = ev.bounds.surfaceId;
  }
  events->push_back(ev);
  return NVE_MOD_OK;
}

}  // namespace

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
  NVE_QT_WM_CHECK(mgr.rawWm().pending_event_count() == 0u);  // M2: drained on every mutation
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

  // B2: Parent-child teardown via `closeAllWindows()` (iterating parent 1 before child 2)
  // must NEVER double-free even with non-cascade children.
  {
    nve::qt::NveQtWindowManager pcMgr;
    auto* parent = pcMgr.openWindow({.surface_id = 1u, .title = QStringLiteral("Parent")});
    auto* child = pcMgr.openWindow({
        .surface_id = 2u,
        .title = QStringLiteral("Child"),
        .parent_surface_id = 1u,
        .cascade_close = false,
    });
    NVE_QT_WM_CHECK(parent != nullptr && child != nullptr);
    NVE_QT_WM_CHECK(child->parent() == nullptr);  // no QObject parent double-free
    pcMgr.closeAllWindows();
    NVE_QT_WM_CHECK(pcMgr.windowCount() == 0u);
  }

  // B3: StatePersister safely no-ops after `closeAllWindows()` without dangling `QtHost&`.
  {
    nve::qt::NveQtWindowManager pMgr;
    nve::host::LaunchOptions opts{};
    opts.state_path = "/nonexistent/nve-qt-test-state.nve";
    opts.no_state = false;
    auto* p1 = pMgr.openWindow({.surface_id = 1u, .title = QStringLiteral("PersistTest")});
    NVE_QT_WM_CHECK(p1 != nullptr);
    nve::qt::NveQtStatePersister persister(pMgr, opts);
    pMgr.closeAllWindows();
    NVE_QT_WM_CHECK(pMgr.hostForSurface(1u) == nullptr);
    persister.persistUnlessSaved("shutdown");  // must not crash or touch freed QtHost!
    NVE_QT_WM_CHECK(!persister.saved());
  }

  // Accessory presence keeps Qt app resident (`quitOnLastWindowClosed() == false`),
  // supports headless controller, translucent flyout flags, WindowDeactivate dismiss (BOTH
  // hibernate_on_dismiss = true AND false with zero eventFilter UAF!), and Quick parent/modal/headless.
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

  // B2: WindowDeactivate dismisses & hibernates transient flyout safely.
  {
    QEvent deact(QEvent::WindowDeactivate);
    QCoreApplication::sendEvent(flyout, &deact);
    NVE_QT_WM_CHECK(dismissedSid == 11u);
    NVE_QT_WM_CHECK(mgr.isHibernated(11u));
    NVE_QT_WM_CHECK(mgr.showWindow(11u, NveWmRect{120.0f, 40.0f, 280.0f, 200.0f}));
    NVE_QT_WM_CHECK(!mgr.isHibernated(11u));
  }

  // B2: WindowDeactivate on non-hibernated transient flyout defers deletion via `deleteLater()`
  // so `QCoreApplication::sendEvent` never hits synchronous UAF!
  {
    dismissedSid = 0u;
    auto* ephemeral = mgr.openWindow({
        .surface_id = 15u,
        .title = QStringLiteral("Ephemeral Flyout"),
        .width = 240,
        .height = 160,
        .borderless_flyout = true,
        .transient_dismiss = true,
        .hibernate_on_dismiss = false,
        .anchor_rect = NveWmRect{110.0f, 0.0f, 24.0f, 24.0f},
    });
    NVE_QT_WM_CHECK(ephemeral != nullptr);
    QEvent deact(QEvent::WindowDeactivate);
    QCoreApplication::sendEvent(ephemeral, &deact);
    NVE_QT_WM_CHECK(dismissedSid == 15u);
    NVE_QT_WM_CHECK(mgr.widgetForSurface(15u) == nullptr);
    QCoreApplication::processEvents();  // flushes deferred `deleteLater()` cleanly
  }

  // B2: QEvent::Close inside eventFilter also defers deletion cleanly.
  {
    auto* closable = mgr.openWindow({
        .surface_id = 16u,
        .title = QStringLiteral("Closable"),
        .width = 220,
        .height = 160,
    });
    NVE_QT_WM_CHECK(closable != nullptr);
    QCloseEvent closeEv;
    QCoreApplication::sendEvent(closable, &closeEv);
    NVE_QT_WM_CHECK(mgr.widgetForSurface(16u) == nullptr);
    QCoreApplication::processEvents();
  }

  // M7: Quick window headless controller, parent transient ownership, modal modality, and releaseResources.
  {
    QWindow quickHeadless;
    NVE_QT_WM_CHECK(mgr.attachQuickWindow(
        {.surface_id = 20u, .title = QStringLiteral("Quick Ctrl"), .width = 1, .height = 1},
        &quickHeadless, nullptr, {}, false, /*headless=*/true));
    QWindow quickWin;
    int releaseCount = 0;
    NVE_QT_WM_CHECK(mgr.attachQuickWindow(
        {.surface_id = 12u, .title = QStringLiteral("Quick Flyout"), .width = 240, .height = 180,
         .borderless_flyout = true},
        &quickWin, nullptr, [&] { ++releaseCount; }, false));
    QWindow quickModal;
    NVE_QT_WM_CHECK(mgr.attachQuickWindow(
        {.surface_id = 13u, .title = QStringLiteral("Quick Modal"), .width = 200, .height = 140,
         .parent_surface_id = 12u, .modal = true},
        &quickModal, nullptr, {}, false));
    NVE_QT_WM_CHECK(quickModal.transientParent() == &quickWin);
    NVE_QT_WM_CHECK(quickModal.modality() == Qt::WindowModal);
    NVE_QT_WM_CHECK(mgr.hibernateWindow(12u));
    NVE_QT_WM_CHECK(releaseCount == 1 && mgr.isHibernated(12u));
    NVE_QT_WM_CHECK(mgr.closeWindow(12u));  // cascades modal 13 -> 12
    NVE_QT_WM_CHECK(mgr.quickWindowForSurface(13u) == nullptr);
    NVE_QT_WM_CHECK(mgr.closeWindow(20u));
  }

  // Closing all windows in Accessory presence must NOT trigger `allWindowsClosed`.
  NVE_QT_WM_CHECK(mgr.closeWindow(11u));
  NVE_QT_WM_CHECK(mgr.closeWindow(10u));
  NVE_QT_WM_CHECK(mgr.windowCount() == 0u && allClosedCalls == 1);

  // Restore Standard presence so subsequent tests observe default Qt quit behavior.
  mgr.setPresence(1u /* Standard */);
  NVE_QT_WM_CHECK(QGuiApplication::quitOnLastWindowClosed());

  // M1, M2, M8: Unified QtAppSceneHost + NveQtWindowManager toggleSurface, ToggleDebounce,
  // DismissedOutside ordering (non-hibernated), singleton bounds update, and close-veto.
  {
    nve::qt::NveQtWindowManager boundWm;
    nve::app_scene::QtAppSceneHost appScene;
    std::vector<CapturedQtAppSceneEvent> events;
    appScene.set_event_sink(NveDirectEventSink{&events, &capture_qt_app_scene_event});
    appScene.set_target_surface(NveSurfaceToken{1u, 1u});
    appScene.bind_window_manager(&boundWm.rawWm(), &boundWm.toggleDebounce());

    const auto caps = appScene.capabilities(NveSurfaceToken{1u, 1u});
    NVE_QT_WM_CHECK(caps.supportsMultiSurface && caps.supportsAnchoredFlyout);
    const auto displays = appScene.listDisplays(NveSurfaceToken{1u, 1u});
    NVE_QT_WM_CHECK(!displays.empty() && displays[0].scaleFactor > 0.0f);

    int boundsUpdates = 0;
    nve::app_scene::SceneHostCallbacks cb{};
    cb.on_realize_surface = [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
                                const nve::hybrid::ScreenRect& b) {
      const auto p = nve::app_scene::to_shell_params(sid, spec, b, "Qt");
      auto ws = nve::app_scene::convert_shell_params<nve::qt::QtWindowSpec>(
          p, [](const std::string& t) { return QString::fromStdString(t); });
      (void)boundWm.openWindow(ws, false, /*syncWm=*/false);
    };
    cb.on_show_surface = [&](uint32_t sid, const nve::hybrid::ScreenRect& b) {
      (void)boundWm.showWindow(sid, NveWmRect{b.x, b.y, b.width, b.height}, /*syncWm=*/false);
    };
    cb.on_hibernate_surface = [&](uint32_t sid) { (void)boundWm.hibernateWindow(sid, false); };
    cb.on_close_surface = [&](uint32_t sid) { boundWm.teardownManagedSurface(sid); };
    cb.on_set_bounds = [&](uint32_t sid, const nve::hybrid::ScreenRect& b) {
      ++boundsUpdates;
      (void)boundWm.setBounds(sid,
                              QRect(static_cast<int>(std::lround(b.x)),
                                    static_cast<int>(std::lround(b.y)),
                                    std::max(1, static_cast<int>(std::lround(b.width))),
                                    std::max(1, static_cast<int>(std::lround(b.height)))),
                              /*syncWm=*/false);
    };
    appScene.set_callbacks(std::move(cb));
    boundWm.setOsCloseHandler([&](uint32_t sid) { return appScene.handle_os_close_request(sid); });
    boundWm.setTransientDismissHandler([&](uint32_t sid) {
      appScene.notify_flyout_dismissed(sid, nve::hybrid::SurfaceLifecycleKind::DismissedOutside);
      return true;
    });

    appScene.setAppPresence(NveSurfaceToken{1u, 1u}, nve::hybrid::AppPresence::Accessory);
    NVE_QT_WM_CHECK(!QGuiApplication::quitOnLastWindowClosed());

    // Non-hibernated transient flyout: DismissedOutside MUST emit before Closed!
    appScene.set_clock_override_ns(2'000'000'000ull);
    nve::hybrid::SurfaceOpenSpec sc{};
    sc.surfaceKey = "tray-flyout";
    sc.singleton = true;
    sc.role = nve::hybrid::SurfaceRole::AnchoredFlyout;
    sc.title = "Tray";
    sc.initialBounds = nve::hybrid::ScreenRect{0.0f, 0.0f, 260.0f, 180.0f};
    sc.anchorKind = nve::hybrid::FlyoutAnchorKind::StatusItem;
    sc.anchorId = 1u;
    sc.anchorRect = nve::hybrid::ScreenRect{40.0f, 0.0f, 24.0f, 24.0f};
    sc.chrome = nve::hybrid::FlyoutChrome::FloatingPanel;
    sc.sizing = nve::hybrid::FlyoutSizing::Fixed;
    sc.dismiss = nve::hybrid::DismissPolicy::Transient;
    sc.hibernateOnDismiss = false;
    const auto opened = appScene.toggleSurface(NveSurfaceToken{1u, 1u}, sc);
    NVE_QT_WM_CHECK(opened.has_value() && boundWm.widgetForSurface(*opened) != nullptr);

    // Re-opening an already-visible singleton flyout with a moved anchor updates bounds!
    sc.anchorRect = nve::hybrid::ScreenRect{180.0f, 0.0f, 24.0f, 24.0f};
    const uint32_t reusedSid = appScene.openSurface(NveSurfaceToken{1u, 1u}, sc);
    NVE_QT_WM_CHECK(reusedSid == *opened && boundsUpdates == 1);

    // Deactivate triggers DismissedOutside BEFORE Closed + records ToggleDebounce.
    events.clear();
    appScene.notify_flyout_dismissed(*opened, nve::hybrid::SurfaceLifecycleKind::DismissedOutside,
                                     std::nullopt, 2'000'000'000ull);
    NVE_QT_WM_CHECK(boundWm.widgetForSurface(*opened) == nullptr);
    NVE_QT_WM_CHECK(events.size() >= 2u);
    NVE_QT_WM_CHECK(events[0].lifecycle_kind ==
                    static_cast<uint8_t>(nve::hybrid::SurfaceLifecycleKind::DismissedOutside));
    NVE_QT_WM_CHECK(events[1].lifecycle_kind ==
                    static_cast<uint8_t>(nve::hybrid::SurfaceLifecycleKind::Closed));

    // Toggle within debounce window suppressed; after 250ms reopens.
    appScene.set_clock_override_ns(2'050'000'000ull);
    NVE_QT_WM_CHECK(!appScene.toggleSurface(NveSurfaceToken{1u, 1u}, sc).has_value());
    appScene.set_clock_override_ns(2'250'000'000ull);
    const auto reopened = appScene.toggleSurface(NveSurfaceToken{1u, 1u}, sc);
    NVE_QT_WM_CHECK(reopened.has_value() && boundWm.widgetForSurface(*reopened) != nullptr);
    NVE_QT_WM_CHECK(appScene.pending_wm_event_count() == 0u);

    appScene.setAppPresence(NveSurfaceToken{1u, 1u}, nve::hybrid::AppPresence::Standard);
    appScene.set_callbacks({});
    boundWm.closeAllWindows();
    appScene.bind_window_manager(nullptr, nullptr);
  }

  // Verify shared `wire_qt_wm_to_app_scene` wiring end-to-end.
  {
    nve::qt::NveQtDirectModules wiredMods;
    const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
    NVE_QT_WM_CHECK(wiredMods.register_all(api));
    nve::qt::NveQtWindowManager wiredWm;
    uint32_t detachedSid = 0u;
    nve::os_modules::wire_qt_wm_to_app_scene(
        wiredMods.app_scene(), wiredMods.desktop_menu(), wiredWm,
        []() {},
        [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec, const nve::hybrid::ScreenRect& b) {
          const auto p = nve::app_scene::to_shell_params(sid, spec, b, "Qt Wired");
          auto ws = nve::app_scene::convert_shell_params<nve::qt::QtWindowSpec>(
              p, [](const std::string& t) { return QString::fromStdString(t); });
          (void)wiredWm.openWindow(ws, false, /*syncWm=*/false);
        },
        [&](uint32_t sid) { detachedSid = sid; },
        [](std::string_view t) { return QString::fromUtf8(t.data(), static_cast<qsizetype>(t.size())); },
        [](int x, int y, int w, int h) { return QRect(x, y, w, h); });
    nve::hybrid::SurfaceOpenSpec wspec{};
    wspec.surfaceKey = "wired-win";
    wspec.role = nve::hybrid::SurfaceRole::Secondary;
    wspec.title = "Wired";
    wspec.initialBounds = nve::hybrid::ScreenRect{20.0f, 30.0f, 320.0f, 200.0f};
    const uint32_t sid = wiredMods.app_scene().openSurface(NveSurfaceToken{1u, 1u}, wspec);
    NVE_QT_WM_CHECK(sid != 0u && wiredWm.widgetForSurface(sid) != nullptr);
    wiredMods.app_scene().closeSurface(NveSurfaceToken{1u, 1u}, sid, true);
    NVE_QT_WM_CHECK(detachedSid == sid && wiredWm.widgetForSurface(sid) == nullptr);
    wiredMods.app_scene().set_callbacks({});
    wiredWm.closeAllWindows();
    wiredMods.app_scene().bind_window_manager(nullptr, nullptr);
    wiredMods.unregister_all();
  }
}
