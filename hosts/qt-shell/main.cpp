// nv-qt-shell: runs an NV app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nv dev` server) in native Qt 6 windows (`QWidget` or `--quick` Qt Quick) via `AppScene`.
#include "DirectModules.hpp"
#include "StatePersister.hpp"
#include <nv/qt/offscreen_capture.hpp>
#include <nv/qt/widget.hpp>
#include <nv/qt/window_manager.hpp>
#include "nv_host_modules.generated.h"

#ifdef NV_QT_HAS_QUICK
#include <nv/qt/quick_item.hpp>
#include <nv/qt/quick_offscreen_capture.hpp>

#include <QQmlComponent>
#include <QQuickRenderControl>
#include <QQuickView>
#include <QQuickWindow>
#include <QSGRendererInterface>
#endif

#include <nv/host/demo_counter_app.hpp>
#include <nv/host/launch_options.hpp>
#include <nv/host/shell_session.hpp>
#include <nv/os_modules/app_scene_wm_wiring.hpp>
#ifdef NV_HAS_UPDATER
#include <nv/updater/host.hpp>
#endif

#include <QApplication>
#include <QEvent>
#include <QMetaObject>
#include <QObject>
#include <QSocketNotifier>
#include <QWindow>

#if defined(__unix__) || defined(__APPLE__)
#include <csignal>
#include <sys/socket.h>
#include <unistd.h>
#endif

#include <atomic>
#include <iostream>
#include <memory>
#include <optional>
#include <string>

extern "C" int32_t nv_runtime_register_wire_bridge(
    NvInterfaceId interface_id, uint64_t schema_hash, NvDirectWireBridgeFn bridge_fn);

namespace {

using nv::qt::NvQtDirectModules;
using nv::qt::NvQtStatePersister;
using nv::qt::NvQtWindowManager;
using nv::qt::QtHost;
using nv::qt::QtWindowSpec;

struct LaunchOptions : nv::host::LaunchOptions {
  bool quick = false;
};

#if defined(__unix__) || defined(__APPLE__)
int g_signal_fds[2] = {-1, -1};

void on_termination_signal(int) {
  const char b = 1;
  (void)!::write(g_signal_fds[1], &b, 1);
}

std::unique_ptr<QSocketNotifier> install_signal_handlers() {
  if (::socketpair(AF_UNIX, SOCK_STREAM, 0, g_signal_fds) != 0) return nullptr;
  auto notifier = std::make_unique<QSocketNotifier>(g_signal_fds[0], QSocketNotifier::Read);
  QObject::connect(notifier.get(), &QSocketNotifier::activated, notifier.get(), [n = notifier.get()] {
    n->setEnabled(false);
    char b = 0;
    (void)!::read(g_signal_fds[0], &b, 1);
    QApplication::quit();
  });
  struct sigaction sa {};
  sa.sa_handler = &on_termination_signal;
  sigemptyset(&sa.sa_mask);
  sa.sa_flags = SA_RESTART;
  ::sigaction(SIGINT, &sa, nullptr);
  ::sigaction(SIGTERM, &sa, nullptr);
  return notifier;
}
#endif

#ifdef NV_QT_HAS_QUICK
nv::qt::NvQtQuickItem* create_quick_view_item(
    QQuickView& view, uint32_t sid, int w, int h, bool translucent) {
  view.setResizeMode(QQuickView::SizeRootObjectToView);
  if (translucent) view.setColor(Qt::transparent);
  QQmlComponent comp(view.engine());
  comp.setData(QByteArrayLiteral("import Nv 1.0\nNvSurface {}\n"), QUrl());
  std::unique_ptr<QObject> root(comp.create(view.rootContext()));
  auto* surface = qobject_cast<nv::qt::NvQtQuickItem*>(root.get());
  if (surface == nullptr) return nullptr;
  if (sid != 1u) surface->setSurfaceId(sid);
  view.setContent(QUrl(), &comp, root.release());
  surface->setSize(QSizeF(w, h));
  return surface;
}
#endif

int run_screenshot(LaunchOptions& o, NvQtDirectModules& direct_modules,
                   const std::optional<nv::host::AppModule>& shared_mod) {
  uint32_t px_w = 0u, px_h = 0u;
  if (!nv::host::resolve_screenshot_px(o.width, o.height, o.scale, px_w, px_h)) {
    std::cerr << "[nv-qt-shell] screenshot size must be 1..16384 px\n";
    return 2;
  }
  std::string err;
  auto init_host = [&](QtHost& host) {
    nv::host_modules::register_component_plugins(host, direct_modules.optional_modules());
  };
  bool ok = false;
#ifdef NV_QT_HAS_QUICK
  if (o.quick) {
    QQuickRenderControl control;
    QQuickWindow win(&control);
    auto* item = new nv::qt::NvQtQuickItem(win.contentItem());
    init_host(item->host());
    if (!nv::host::attach_launch_app(item->host(), o, shared_mod, "nv-qt-shell")) return 1;
    nv::host::pump_until_paired_ready(item->host(), !o.pair_uri.empty());
    nv::host::apply_launch_state(item->host(), o, true, "nv-qt-shell");
    (void)nv::host::apply_launch_props(item->host(), o, "nv-qt-shell");
    ok = nv::qt::render_quick_item_to_png(*item, win, control, o.width, o.height, o.scale, o.screenshot_path, &err);
  } else
#endif
  {
    nv::qt::NvQtWidget widget({1u, static_cast<float>(o.width), static_cast<float>(o.height), o.scale});
    init_host(widget.host());
    if (!nv::host::attach_launch_app(widget.host(), o, shared_mod, "nv-qt-shell")) return 1;
    nv::host::pump_until_paired_ready(widget.host(), !o.pair_uri.empty());
    nv::host::apply_launch_state(widget.host(), o, true, "nv-qt-shell");
    (void)nv::host::apply_launch_props(widget.host(), o, "nv-qt-shell");
    ok = nv::qt::render_widget_to_png(widget, o.width, o.height, o.scale, o.screenshot_path, &err);
  }
  if (!ok) {
    std::cerr << "[nv-qt-shell] screenshot '" << o.screenshot_path << "' failed: " << err << "\n";
    return 1;
  }
  std::cout << "Rendered " << px_w << "x" << px_h << " to " << o.screenshot_path << "\n";
  return 0;
}

int run_shell(QApplication& qapp, LaunchOptions& o, NvQtDirectModules& direct_modules,
              std::optional<nv::host::AppModule>& shared_mod) {
  NvQtWindowManager wm;
  wm.setHostInitializer([&direct_modules](QtHost& host) {
    nv::host_modules::register_component_plugins(host, direct_modules.optional_modules());
  });
  NvQtStatePersister persister(wm, o);
  auto& app_scene = direct_modules.app_scene();
  const char* base_title = o.quick ? "NV Qt Quick Host Shell" : "NV Qt 6 Host Shell";
  nv::os_modules::wire_qt_wm_to_app_scene(
      app_scene, direct_modules.desktop_menu(), wm,
      [&]() { persister.persistUnlessSaved("quit"); wm.closeAllWindows(); QApplication::quit(); },
      [&](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec, const nv::hybrid::ScreenRect& bounds) {
        const auto p = nv::app_scene::to_shell_params(sid, spec, bounds, base_title);
        auto ws = nv::app_scene::convert_shell_params<QtWindowSpec>(p, [](const std::string& t) { return QString::fromStdString(t); });
        ws.always_on_top = p.always_on_top; ws.preferred_edge = p.preferred_edge;
        QtHost* host = nullptr;
#ifdef NV_QT_HAS_QUICK
        if (o.quick) {
          auto* view = new QQuickView();
          auto* surface = create_quick_view_item(*view, sid, p.width, p.height, ws.borderless_flyout);
          if (surface == nullptr || !wm.attachQuickWindow(ws, view, &surface->host(), [view] { view->releaseResources(); }, true, false, false)) {
            delete view; return;
          }
          direct_modules.attach_menu_qwindow(sid, view);
          host = &surface->host();
        }
#endif
        if (host == nullptr) {
          auto* widget = wm.openWindow(ws, false, false);
          if (widget == nullptr) return;
          direct_modules.attach_menu_window(sid, widget);
          host = &widget->host();
        }
        (void)nv::host::attach_launch_app(*host, o, shared_mod, "nv-qt-shell", spec.surfaceKey, spec.initialProps);
        if (ws.intrinsic_sizing) (void)wm.measureAndResizeFlyout(sid, NvWmRect{});
        (void)wm.showWindow(sid, std::nullopt, false);
      },
      [&direct_modules](uint32_t sid) { direct_modules.detach_menu_window(sid); },
      [](std::string_view t) { return QString::fromUtf8(t.data(), static_cast<qsizetype>(t.size())); },
      [](int x, int y, int w, int h) { return QRect(x, y, w, h); });
  wm.setOnAllWindowsClosedCallback([]() { QApplication::quit(); });
  app_scene.setAppPresence(NvSurfaceToken{0u, 0u}, static_cast<nv::hybrid::AppPresence>(o.presence));

  const bool headlessRoot = (o.presence == 2u || o.presence == 3u);
  QtHost* root_host = nullptr;
  QObject* close_target = nullptr;
#ifdef NV_QT_HAS_QUICK
  std::unique_ptr<QQuickView> quick_view;
  if (o.quick) {
    nv::qt::NvQtQuickItem::registerQmlType();
    quick_view = std::make_unique<QQuickView>();
    auto* surface = create_quick_view_item(*quick_view, 1u, headlessRoot ? 1 : o.width, headlessRoot ? 1 : o.height, false);
    if (surface == nullptr) { app_scene.bind_window_manager(nullptr, nullptr); return 1; }
    (void)wm.attachQuickWindow(
        QtWindowSpec{.surface_id = 1u, .title = headlessRoot ? QStringLiteral("controller") : QString::fromUtf8(base_title),
                     .width = headlessRoot ? 1 : o.width, .height = headlessRoot ? 1 : o.height},
        quick_view.get(), &surface->host(), [v = quick_view.get()] { v->releaseResources(); }, false, headlessRoot);
    if (!headlessRoot) { direct_modules.attach_menu_qwindow(1u, quick_view.get()); quick_view->show(); }
    root_host = &surface->host(); close_target = quick_view.get();
  }
#endif
  if (root_host == nullptr) {
    auto* primary = headlessRoot ? wm.openHeadlessController(1u)
                                 : wm.openWindow(QtWindowSpec{.surface_id = 1u, .title = QString::fromUtf8(base_title),
                                                              .width = o.width, .height = o.height}, true);
    if (primary == nullptr) { app_scene.bind_window_manager(nullptr, nullptr); return 1; }
    if (!headlessRoot) { direct_modules.set_parent_widget(primary); direct_modules.attach_menu_window(1u, primary); }
    root_host = &primary->host(); close_target = primary;
  }
  app_scene.register_root_surface(o.presence, o.width, o.height, base_title, false);
  const bool loaded = nv::host::attach_launch_app(*root_host, o, shared_mod, "nv-qt-shell", headlessRoot ? "controller" : "main");
  if (!loaded) (void)root_host->attach_interface(&nv::host::demo::CounterApp::get_interface);
  if (root_host->is_paired()) {
    (void)wm.setTitle(1u, QString::fromUtf8(base_title) + QStringLiteral(" (paired: ") + QString::fromStdString(o.pair_uri) + QStringLiteral(")"));
  }
  nv::host::apply_launch_state(*root_host, o, loaded, "nv-qt-shell");
  if (loaded) (void)nv::host::apply_launch_props(*root_host, o, "nv-qt-shell");

  close_target->installEventFilter(&persister);
  auto hr_alive = std::make_shared<std::atomic<bool>>(true);
  std::unique_ptr<nv::host::HotReloadClient> hot_reload;
  if (!o.no_ws && !o.ws_url.empty()) {
    auto cbs = nv::host::make_shell_hot_reload_callbacks(
        shared_mod,
        [&qapp, hr_alive, &hot_reload]() {
          QMetaObject::invokeMethod(
              &qapp,
              [hr_alive, &hot_reload]() {
                if (hr_alive->load(std::memory_order_acquire) && hot_reload != nullptr) {
                  (void)hot_reload->drain_on_main_thread();
                }
              },
              Qt::QueuedConnection);
        },
        [&wm]() { return wm.activeSurfaceIds(); },
        [&wm](uint32_t sid) { return wm.hostForSurface(sid); },
        [](uint32_t) {});
    hot_reload = std::make_unique<nv::host::HotReloadClient>(o.ws_url, "qt", std::move(cbs));
  }
#if defined(__unix__) || defined(__APPLE__)
  const auto signal_notifier = install_signal_handlers();
#endif
  const int status = qapp.exec();
  hr_alive->store(false, std::memory_order_release);
  hot_reload.reset();
  persister.persistUnlessSaved("shutdown");
  app_scene.set_callbacks({});
  wm.setFlyoutPlacementHooks({});
  direct_modules.set_parent_widget(nullptr);
  wm.closeAllWindows();
  app_scene.bind_window_manager(nullptr, nullptr);
  return status;
}

void print_usage(const char* argv0) {
  std::cout << "Usage: " << argv0 << " [--quick] " << nv::host::kLaunchUsage << "\n"
            << nv::host::kLaunchEnvUsage << "\n";
}

}  // namespace

int main(int argc, char* argv[]) {
  LaunchOptions o;
  std::string error;
  const auto quick_flag = [&o](std::string_view f, const char*) {
    if (f != "--quick") return 0;
    o.quick = true;
    return 1;
  };
  switch (nv::host::parse_launch_args(argc, argv, o, &error, quick_flag)) {
    case nv::host::LaunchParse::Help:
      print_usage(argv[0]);
      return 0;
    case nv::host::LaunchParse::Error:
      std::cerr << "[nv-qt-shell] " << error << "\n";
      print_usage(argv[0]);
      return 2;
    case nv::host::LaunchParse::Run:
      break;
  }
  nv::host::apply_launch_theme_env(o);
  nv::host::resolve_launch_state(o, "nv-qt-shell-builtin");
#ifdef NV_HAS_UPDATER
  nv::updater::boot_and_log(o.dylib_path, "nv-qt-shell");
  nv::host::set_launch_interface_override(&nv::updater::load_ota_app_interface);
#endif
#ifndef NV_QT_HAS_QUICK
  if (o.quick) { std::cerr << "[nv-qt-shell] --quick needs a build with Qt6::Quick\n"; return 1; }
#else
  if (o.quick && !o.screenshot_path.empty()) QQuickWindow::setGraphicsApi(QSGRendererInterface::Software);
#endif
  QApplication qapp(argc, argv);
  const NvRuntimeApi* api = nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION);
  NvQtDirectModules direct_modules;
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
  (void)direct_modules.register_all(api, &nv_runtime_register_wire_bridge);
  auto shared_mod = nv::host::load_launch_module(api, o, "nv-qt-shell");
  const int status = o.screenshot_path.empty() ? run_shell(qapp, o, direct_modules, shared_mod) : run_screenshot(o, direct_modules, shared_mod);
  shared_mod.reset(); direct_modules.desktop_menu().shutdown(); direct_modules.unregister_all();
  return status;
}
