// nve-qt-shell: runs an NVE app (built-in counter demo, a shared `AppModule` cdylib, or a
// paired `nve dev` server) in native Qt 6 windows (`QWidget` or `--quick` Qt Quick) via `AppScene`.
#include "NveQtDirectModules.hpp"
#include "NveQtWidget.hpp"
#include "NveQtWindowManager.hpp"

#ifdef NVE_QT_HAS_QUICK
#include "NveQtQuickItem.hpp"

#include <QQmlComponent>
#include <QQuickView>
#endif

#include <nve/host/demo_counter_app.hpp>
#include <nve/host/launch_options.hpp>
#include <nve/host/shell_session.hpp>
#include <nve/os_modules/app_scene_wm_wiring.hpp>

#include <QApplication>
#include <QEvent>
#include <QObject>
#include <QSocketNotifier>
#include <QWindow>

#if defined(__unix__) || defined(__APPLE__)
#include <csignal>
#include <sys/socket.h>
#include <unistd.h>
#endif

#include <iostream>
#include <memory>
#include <optional>
#include <string>

extern "C" int32_t nve_runtime_register_wire_bridge(
    NveInterfaceId interface_id, uint64_t schema_hash, NveDirectWireBridgeFn bridge_fn);

namespace {

using nve::qt::NveQtDirectModules;
using nve::qt::NveQtStatePersister;
using nve::qt::NveQtWindowManager;
using nve::qt::QtHost;
using nve::qt::QtWindowSpec;

struct LaunchOptions : nve::host::LaunchOptions {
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

#ifdef NVE_QT_HAS_QUICK
nve::qt::NveQtQuickItem* create_quick_view_item(
    QQuickView& view, uint32_t sid, int w, int h, bool translucent) {
  view.setResizeMode(QQuickView::SizeRootObjectToView);
  if (translucent) view.setColor(Qt::transparent);
  QQmlComponent comp(view.engine());
  comp.setData(QByteArrayLiteral("import Nve 1.0\nNveSurface {}\n"), QUrl());
  std::unique_ptr<QObject> root(comp.create(view.rootContext()));
  auto* surface = qobject_cast<nve::qt::NveQtQuickItem*>(root.get());
  if (surface == nullptr) return nullptr;
  if (sid != 1u) surface->setSurfaceId(sid);
  view.setContent(QUrl(), &comp, root.release());
  surface->setSize(QSizeF(w, h));
  return surface;
}
#endif

int run_shell(QApplication& qapp, LaunchOptions& o, NveQtDirectModules& direct_modules,
              const std::optional<nve::host::AppModule>& shared_mod) {
  NveQtWindowManager wm;
  NveQtStatePersister persister(wm, o);
  auto& app_scene = direct_modules.app_scene();
  const char* base_title = o.quick ? "NVE Qt Quick Host Shell" : "NVE Qt 6 Host Shell";

  nve::os_modules::wire_qt_wm_to_app_scene(
      app_scene, direct_modules.desktop_menu(), wm,
      [&wm, &persister]() {
        persister.persistUnlessSaved("quit");
        wm.closeAllWindows();
        QApplication::quit();
      },
      [&](uint32_t sid, const nve::hybrid::SurfaceOpenSpec& spec,
          const nve::hybrid::ScreenRect& bounds) {
        const auto p = nve::app_scene::to_shell_params(sid, spec, bounds, base_title);
        auto ws = nve::app_scene::convert_shell_params<QtWindowSpec>(
            p, [](const std::string& t) { return QString::fromStdString(t); });
        ws.always_on_top = p.always_on_top;
        ws.preferred_edge = p.preferred_edge;
        QtHost* host = nullptr;
#ifdef NVE_QT_HAS_QUICK
        if (o.quick) {
          auto* view = new QQuickView();
          auto* surface = create_quick_view_item(*view, sid, p.width, p.height, ws.borderless_flyout);
          if (surface == nullptr ||
              !wm.attachQuickWindow(
                  ws, view, &surface->host(), [view] { view->releaseResources(); },
                  true, false, false)) {
            delete view;
            return;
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
        (void)nve::host::attach_launch_app(
            *host, o, shared_mod, "nve-qt-shell", spec.surfaceKey, spec.initialProps);
        if (ws.intrinsic_sizing) (void)wm.measureAndResizeFlyout(sid, NveWmRect{});
        (void)wm.showWindow(sid, std::nullopt, false);
      },
      [&direct_modules](uint32_t sid) { direct_modules.detach_menu_window(sid); },
      [](std::string_view t) { return QString::fromUtf8(t.data(), static_cast<qsizetype>(t.size())); },
      [](int x, int y, int w, int h) { return QRect(x, y, w, h); });
  wm.setOnAllWindowsClosedCallback([]() { QApplication::quit(); });

  app_scene.setAppPresence(
      NveSurfaceToken{0u, 0u}, static_cast<nve::hybrid::AppPresence>(o.presence));

  const bool headlessRoot = (o.presence == 2u || o.presence == 3u);
  QtHost* root_host = nullptr;
  QObject* close_target = nullptr;
#ifdef NVE_QT_HAS_QUICK
  std::unique_ptr<QQuickView> quick_view;
  if (o.quick) {
    nve::qt::NveQtQuickItem::registerQmlType();
    quick_view = std::make_unique<QQuickView>();
    auto* surface = create_quick_view_item(
        *quick_view, 1u, headlessRoot ? 1 : o.width, headlessRoot ? 1 : o.height, false);
    if (surface == nullptr) {
      app_scene.bind_window_manager(nullptr, nullptr);
      return 1;
    }
    (void)wm.attachQuickWindow(
        QtWindowSpec{
            .surface_id = 1u,
            .title = headlessRoot ? QStringLiteral("controller") : QString::fromUtf8(base_title),
            .width = headlessRoot ? 1 : o.width,
            .height = headlessRoot ? 1 : o.height,
        },
        quick_view.get(), &surface->host(),
        [v = quick_view.get()] { v->releaseResources(); },
        false, headlessRoot);
    if (!headlessRoot) {
      direct_modules.attach_menu_qwindow(1u, quick_view.get());
      quick_view->show();
    }
    root_host = &surface->host();
    close_target = quick_view.get();
  }
#endif
  if (root_host == nullptr) {
    auto* primary = headlessRoot
                        ? wm.openHeadlessController(1u)
                        : wm.openWindow(
                              QtWindowSpec{
                                  .surface_id = 1u,
                                  .title = QString::fromUtf8(base_title),
                                  .width = o.width,
                                  .height = o.height,
                              },
                              true);
    if (primary == nullptr) {
      app_scene.bind_window_manager(nullptr, nullptr);
      return 1;
    }
    if (!headlessRoot) {
      direct_modules.set_parent_widget(primary);
      direct_modules.attach_menu_window(1u, primary);
    }
    root_host = &primary->host();
    close_target = primary;
  }
  app_scene.register_root_surface(o.presence, o.width, o.height, base_title, false);

  const bool loaded = nve::host::attach_launch_app(
      *root_host, o, shared_mod, "nve-qt-shell", headlessRoot ? "controller" : "main");
  if (!loaded) (void)root_host->attach_interface(&nve::host::demo::CounterApp::get_interface);
  if (root_host->is_paired()) {
    (void)wm.setTitle(
        1u, QString::fromUtf8(base_title) + QStringLiteral(" (paired: ") +
                QString::fromStdString(o.pair_uri) + QStringLiteral(")"));
  }
  nve::host::apply_launch_state(*root_host, o, loaded, "nve-qt-shell");

  close_target->installEventFilter(&persister);
#if defined(__unix__) || defined(__APPLE__)
  const auto signal_notifier = install_signal_handlers();
#endif
  const int status = qapp.exec();
  persister.persistUnlessSaved("shutdown");
  app_scene.set_callbacks({});
  wm.setFlyoutPlacementHooks({});
  direct_modules.set_parent_widget(nullptr);
  wm.closeAllWindows();
  app_scene.bind_window_manager(nullptr, nullptr);
  return status;
}

void print_usage(const char* argv0) {
  std::cout << "Usage: " << argv0 << " [--quick] " << nve::host::kLaunchUsage << "\n"
            << nve::host::kLaunchEnvUsage << "\n";
}

}  // namespace

int main(int argc, char* argv[]) {
  QApplication qapp(argc, argv);
  LaunchOptions o;
  std::string error;
  const auto quick_flag = [&o](std::string_view f, const char*) {
    if (f != "--quick") return 0;
    o.quick = true;
    return 1;
  };
  switch (nve::host::parse_launch_args(argc, argv, o, &error, quick_flag)) {
    case nve::host::LaunchParse::Help:
      print_usage(argv[0]);
      return 0;
    case nve::host::LaunchParse::Error:
      std::cerr << "[nve-qt-shell] " << error << "\n";
      print_usage(argv[0]);
      return 2;
    case nve::host::LaunchParse::Run:
      break;
  }
  nve::host::resolve_launch_state(o, "nve-qt-shell-builtin");
#ifndef NVE_QT_HAS_QUICK
  if (o.quick) {
    std::cerr << "[nve-qt-shell] --quick needs a build with Qt6::Quick\n";
    return 1;
  }
#endif
  const NveRuntimeApi* api = nve_runtime_get_interface(NVE_RUNTIME_ABI_VERSION);
  NveQtDirectModules direct_modules;
  if (!o.launch_url.empty()) direct_modules.linking().deliver_incoming_url(o.launch_url);
  (void)direct_modules.register_all(api, &nve_runtime_register_wire_bridge);
  auto shared_mod = nve::host::load_launch_module(api, o, "nve-qt-shell");
  const int status = run_shell(qapp, o, direct_modules, shared_mod);
  shared_mod.reset();
  direct_modules.desktop_menu().shutdown();
  direct_modules.unregister_all();
  return status;
}
