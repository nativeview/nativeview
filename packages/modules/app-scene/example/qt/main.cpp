// Standalone Qt 6 Widgets showcase for `nativeview-app-scene` (`nv::app_scene::QtAppSceneHost`).
#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <exception>
#include <functional>
#include <iostream>
#include <memory>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

#include <QApplication>
#include <QCloseEvent>
#include <QEvent>
#include <QHBoxLayout>
#include <QLabel>
#include <QMainWindow>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QTimer>
#include <QVBoxLayout>
#include <QWidget>

#include <nv/app_scene/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::app_scene::QtAppSceneHost;
using nv::app_scene::SceneHostCallbacks;
namespace sc = nv::app_scene::showcase;

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  QPlainTextEdit* log_view = nullptr;
  std::function<void(const sc::DecodedEvent&)> on_decoded;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                 uint32_t event_id, uint32_t, const uint8_t* ptr,
                                 size_t len) noexcept {
    try {
      if (ctx == nullptr || service_id != NV_MOD_APP_SCENE_SERVICE_ID) return NV_MOD_OK;
      auto* self = static_cast<EventCollector*>(ctx);
      auto decoded = sc::decode_wire_event(event_id, ptr, len);
      if (self->log_view != nullptr) {
        self->log_view->appendPlainText(QString::fromStdString("[wire] " + decoded.summary));
      }
      const auto cb = self->on_decoded;
      self->events.push_back(std::move(decoded));
      if (cb) cb(self->events.back());
      return NV_MOD_OK;
    } catch (...) {
      return NV_MOD_INTERNAL_ERROR;
    }
  }
};

class SurfaceWindow final : public QWidget {
 public:
  explicit SurfaceWindow(std::function<void(QCloseEvent*)> on_close)
      : QWidget(nullptr), on_close_(std::move(on_close)) {}

 protected:
  void closeEvent(QCloseEvent* event) override {
    if (on_close_) {
      on_close_(event);
      return;
    }
    QWidget::closeEvent(event);
  }

 private:
  std::function<void(QCloseEvent*)> on_close_;
};

class RootCloseFilter final : public QObject {
 public:
  explicit RootCloseFilter(std::function<void()> on_close) : on_close_(std::move(on_close)) {}

 protected:
  bool eventFilter(QObject* watched, QEvent* event) override {
    if (event != nullptr && event->type() == QEvent::Close && on_close_) {
      try {
        on_close_();
      } catch (...) {
      }
    }
    return QObject::eventFilter(watched, event);
  }

 private:
  std::function<void()> on_close_;
};

struct SurfaceWindowPool {
  std::unordered_map<uint32_t, std::unique_ptr<QWidget>> windows;
  std::function<void(uint32_t)> on_window_removed;

  void erase_window_deferred(uint32_t sid) {
    if (auto it = windows.find(sid); it != windows.end()) {
      QWidget* raw = it->second.release();
      windows.erase(it);
      if (raw != nullptr) {
        raw->hide();
        raw->deleteLater();
      }
      if (on_window_removed) on_window_removed(sid);
    }
  }

  void attach(QtAppSceneHost& host) {
    SceneHostCallbacks cb{};
    cb.on_realize_surface = [this, &host](uint32_t sid, const nv::hybrid::SurfaceOpenSpec& spec,
                                          const nv::hybrid::ScreenRect& b) {
      auto win = std::make_unique<SurfaceWindow>([this, &host, sid](QCloseEvent* ev) {
        try {
          if (host.handle_os_close_request(sid)) {
            if (ev != nullptr) ev->ignore();
            return;
          }
          if (ev != nullptr) ev->accept();
          host.notify_surface_closed_external(sid);
          erase_window_deferred(sid);
        } catch (...) {
          if (ev != nullptr) ev->accept();
          erase_window_deferred(sid);
        }
      });
      Qt::WindowFlags flags = Qt::Window;
      if (spec.role == nv::hybrid::SurfaceRole::AnchoredFlyout) {
        flags |= Qt::FramelessWindowHint | Qt::WindowStaysOnTopHint;
      } else if (spec.role == nv::hybrid::SurfaceRole::Sheet) {
        flags = Qt::Dialog;
        win->setWindowModality(Qt::WindowModal);
      }
      win->setWindowFlags(flags);
      win->setWindowTitle(QString::fromStdString(spec.title.empty() ? spec.surfaceKey : spec.title));
      win->setGeometry(static_cast<int>(std::lround(b.x)), static_cast<int>(std::lround(b.y)),
                       std::max(1, static_cast<int>(std::lround(b.width))),
                       std::max(1, static_cast<int>(std::lround(b.height))));
      auto* box = new QVBoxLayout(win.get());
      box->addWidget(new QLabel(
          QString::fromStdString("Surface #" + std::to_string(sid) + " (" + spec.surfaceKey + ")"),
          win.get()));
      win->show();
      windows[sid] = std::move(win);
    };
    cb.on_show_surface = [this](uint32_t sid, const nv::hybrid::ScreenRect& b) {
      if (auto it = windows.find(sid); it != windows.end() && it->second != nullptr) {
        it->second->setGeometry(static_cast<int>(std::lround(b.x)),
                                static_cast<int>(std::lround(b.y)),
                                std::max(1, static_cast<int>(std::lround(b.width))),
                                std::max(1, static_cast<int>(std::lround(b.height))));
        it->second->show();
        it->second->raise();
      }
    };
    cb.on_hibernate_surface = [this](uint32_t sid) {
      if (auto it = windows.find(sid); it != windows.end() && it->second != nullptr) {
        it->second->hide();
      }
    };
    cb.on_close_surface = [this](uint32_t sid) { erase_window_deferred(sid); };
    cb.on_focus_surface = [this](uint32_t sid) {
      if (auto it = windows.find(sid); it != windows.end() && it->second != nullptr) {
        if (it->second->isHidden()) it->second->show();
        it->second->raise();
        it->second->activateWindow();
      }
    };
    cb.on_set_title = [this](uint32_t sid, std::string_view title) {
      if (auto it = windows.find(sid); it != windows.end() && it->second != nullptr) {
        it->second->setWindowTitle(
            QString::fromUtf8(title.data(), static_cast<qsizetype>(title.size())));
      }
    };
    cb.on_set_bounds = [this](uint32_t sid, const nv::hybrid::ScreenRect& b) {
      if (auto it = windows.find(sid); it != windows.end() && it->second != nullptr) {
        it->second->setGeometry(static_cast<int>(std::lround(b.x)),
                                static_cast<int>(std::lround(b.y)),
                                std::max(1, static_cast<int>(std::lround(b.width))),
                                std::max(1, static_cast<int>(std::lround(b.height))));
      }
    };
    cb.on_set_state = [this](uint32_t sid, nv::hybrid::SceneState st) {
      auto it = windows.find(sid);
      if (it == windows.end() || it->second == nullptr) return;
      if (st == nv::hybrid::SceneState::Minimized) {
        it->second->showMinimized();
      } else if (st == nv::hybrid::SceneState::Maximized) {
        it->second->showMaximized();
      } else if (st == nv::hybrid::SceneState::Fullscreen) {
        it->second->showFullScreen();
      } else if (st == nv::hybrid::SceneState::Normal) {
        it->second->showNormal();
      }
    };
    host.set_callbacks(std::move(cb));
  }

  void clear() noexcept {
    try {
      for (auto& [_, w] : windows) {
        if (w != nullptr) w->hide();
      }
      windows.clear();
    } catch (...) {
    }
  }
};

int run_self_test(int& argc, char** argv) {
  // Isolate Qt QPA and Linux D-Bus/X11 in-process so direct `--self-test` invocations run
  // headlessly without CTest env vars and never touch a live desktop session bus.
  qputenv("QT_QPA_PLATFORM", "offscreen");
  qunsetenv("DBUS_SESSION_BUS_ADDRESS");
  qunsetenv("XDG_RUNTIME_DIR");
  qunsetenv("DISPLAY");

  QApplication app(argc, argv);
  QMainWindow root_win;
  root_win.resize(640, 400);

  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  QtAppSceneHost host;
  host.set_target_surface(sc::kSurface);
  host.set_event_sink(sink);
  host.register_root_surface(static_cast<uint8_t>(nv::hybrid::AppPresence::Standard), 640, 400,
                             "Root", /*open_in_wm=*/true);

  SurfaceWindowPool pool;
  pool.attach(host);

  // 1. Direct-FFI ops table + retained snapshots on set_event_sink.
  nv::hybrid::AppSceneHostRegistration reg(host);
  const auto* ops = reg.ops();
  if (ops == nullptr || ops->interface_id != NV_MOD_APP_SCENE_SERVICE_ID ||
      ops->schema_hash != NV_MOD_APP_SCENE_SCHEMA_HASH) {
    std::cerr << "FAIL: AppSceneHostRegistration ops mismatch\n";
    return 1;
  }
  if (!sc::has_event_id(collector.events, NV_MOD_APP_SCENE_EVENT_DISPLAYS_CHANGED) ||
      !sc::has_event_id(collector.events, NV_MOD_APP_SCENE_EVENT_PRESENCE_CHANGED)) {
    std::cerr << "FAIL: retained DisplaysChanged/PresenceChanged snapshots missing\n";
    return 1;
  }

  // 2. Capabilities + display enumeration.
  const auto caps = host.capabilities(sc::kSurface);
  if (!caps.supportsMultiSurface || !caps.supportsAccessoryMode || !caps.supportsAnchoredFlyout ||
      !caps.supportsSheet || !caps.supportsPip) {
    std::cerr << "FAIL: unexpected QtAppSceneHost capabilities\n";
    return 1;
  }
  const auto displays = host.listDisplays(sc::kSurface);
  if (displays.empty() || displays[0].scaleFactor <= 0.0f) {
    std::cerr << "FAIL: listDisplays returned invalid display list\n";
    return 1;
  }

  // 3. Secondary singleton window open, reuse, title, bounds, state, close-veto + respond.
  const uint32_t settings_id = host.openSurface(sc::kSurface, sc::make_secondary_spec());
  const uint32_t reused_id = host.openSurface(sc::kSurface, sc::make_secondary_spec());
  if (settings_id == 0u || reused_id != settings_id || !pool.windows.contains(settings_id)) {
    std::cerr << "FAIL: secondary singleton open/reuse mismatch\n";
    return 1;
  }
  host.setSurfaceTitle(sc::kSurface, settings_id, "Updated Qt Settings");
  if (pool.windows[settings_id]->windowTitle().toStdString() != "Updated Qt Settings") {
    std::cerr << "FAIL: setSurfaceTitle did not update realized QWidget\n";
    return 1;
  }
  host.setSurfaceBounds(sc::kSurface, settings_id, nv::hybrid::ScreenRect{40.0f, 50.0f, 480.0f, 340.0f});
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Minimized);
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Fullscreen);
  host.setSurfaceState(sc::kSurface, settings_id, nv::hybrid::SceneState::Normal);
  if (!sc::has_lifecycle_event(collector.events, settings_id, nv::hybrid::SurfaceLifecycleKind::Opened) ||
      !sc::has_lifecycle_event(collector.events, settings_id, nv::hybrid::SurfaceLifecycleKind::Focused) ||
      !sc::has_event_id(collector.events, NV_MOD_APP_SCENE_EVENT_SURFACE_BOUNDS_CHANGED) ||
      !sc::has_state_event(collector.events, settings_id, nv::hybrid::SceneState::Minimized) ||
      !sc::has_state_event(collector.events, settings_id, nv::hybrid::SceneState::Fullscreen)) {
    std::cerr << "FAIL: expected wire events missing for secondary surface lifecycle\n";
    return 1;
  }

  // Hidden realized window must be re-shown by singleton reuse (`on_focus_surface`).
  pool.windows[settings_id]->hide();
  if (host.openSurface(sc::kSurface, sc::make_secondary_spec()) != settings_id ||
      pool.windows[settings_id]->isHidden()) {
    std::cerr << "FAIL: on_focus_surface did not re-show hidden singleton window\n";
    return 1;
  }

  // OS close (`QEvent::Close`) invokes close-veto handshake and permits clean singleton reopen.
  pool.windows[settings_id]->close();
  if (!pool.windows.contains(settings_id) ||
      !sc::has_lifecycle_event(collector.events, settings_id,
                               nv::hybrid::SurfaceLifecycleKind::CloseRequested)) {
    std::cerr << "FAIL: OS close on secondary window did not emit CloseRequested\n";
    return 1;
  }
  host.respondCloseRequest(sc::kSurface, settings_id, /*allow=*/true);
  if (pool.windows.contains(settings_id) ||
      !sc::has_lifecycle_event(collector.events, settings_id, nv::hybrid::SurfaceLifecycleKind::Closed)) {
    std::cerr << "FAIL: respondCloseRequest(allow=true) did not close OS-closed secondary window\n";
    return 1;
  }
  const uint32_t reopened_settings_id = host.openSurface(sc::kSurface, sc::make_secondary_spec());
  if (reopened_settings_id == 0u || reopened_settings_id == settings_id ||
      !pool.windows.contains(reopened_settings_id) ||
      pool.windows[reopened_settings_id]->isHidden()) {
    std::cerr << "FAIL: singleton secondary window failed to reopen visibly after OS close\n";
    return 1;
  }

  // External OS close when no event sink vetoes (`handle_os_close_request` returns false) must
  // notify `AppSceneHostBase` before `on_window_removed` fires and erase the widget so singleton
  // reopen and status refresh both observe the updated surface count.
  const auto ext_spec = sc::make_secondary_spec("ext-close", "External Close Probe", true);
  const uint32_t ext_id = host.openSurface(sc::kSurface, ext_spec);
  const size_t open_before_ext_close = host.open_surface_count();
  size_t open_at_removed = open_before_ext_close;
  pool.on_window_removed = [&](uint32_t removed_sid) {
    if (removed_sid == ext_id) open_at_removed = host.open_surface_count();
  };
  host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
  pool.windows[ext_id]->close();
  pool.on_window_removed = nullptr;
  if (pool.windows.contains(ext_id) || open_at_removed + 1u != open_before_ext_close) {
    std::cerr << "FAIL: unvetoed OS close did not update host before on_window_removed\n";
    return 1;
  }
  host.set_event_sink(sink);
  const uint32_t ext_reopened = host.openSurface(sc::kSurface, ext_spec);
  if (ext_reopened == 0u || ext_reopened == ext_id || !pool.windows.contains(ext_reopened)) {
    std::cerr << "FAIL: singleton failed to reopen after unvetoed external OS close\n";
    return 1;
  }
  host.closeSurface(sc::kSurface, ext_reopened, /*force=*/true);

  // 4. Anchored flyout toggle -> reanchor -> hibernate -> wake -> outside dismiss.
  const auto flyout_spec = sc::make_flyout_spec();
  const auto flyout_opt = host.toggleSurface(sc::kSurface, flyout_spec);
  if (!flyout_opt.has_value() || !pool.windows.contains(*flyout_opt)) {
    std::cerr << "FAIL: toggleSurface did not open anchored flyout\n";
    return 1;
  }
  const uint32_t flyout_id = *flyout_opt;
  host.reanchorFlyout(
      sc::kSurface,
      sc::make_reanchor_spec(flyout_id, nv::hybrid::ScreenRect{520.0f, 0.0f, 24.0f, 24.0f}));
  if (host.toggleSurface(sc::kSurface, flyout_spec).has_value() ||
      !sc::has_state_event(collector.events, flyout_id, nv::hybrid::SceneState::Hibernated)) {
    std::cerr << "FAIL: second toggleSurface did not hibernate flyout\n";
    return 1;
  }
  const auto woken = host.toggleSurface(sc::kSurface, flyout_spec);
  if (!woken.has_value() || *woken != flyout_id ||
      !sc::has_lifecycle_event(collector.events, flyout_id, nv::hybrid::SurfaceLifecycleKind::Shown)) {
    std::cerr << "FAIL: third toggleSurface did not wake hibernated flyout\n";
    return 1;
  }
  host.notify_flyout_dismissed(flyout_id, nv::hybrid::SurfaceLifecycleKind::DismissedOutside);
  if (!sc::has_lifecycle_event(collector.events, flyout_id,
                               nv::hybrid::SurfaceLifecycleKind::DismissedOutside)) {
    std::cerr << "FAIL: DismissedOutside wire event missing\n";
    return 1;
  }

  // 5. Sheet open + non-forced close veto handshake.
  const uint32_t sheet_id = host.openSurface(sc::kSurface, sc::make_sheet_spec(reopened_settings_id));
  host.closeSurface(sc::kSurface, sheet_id, /*force=*/false);
  if (!sc::has_lifecycle_event(collector.events, sheet_id,
                               nv::hybrid::SurfaceLifecycleKind::CloseRequested)) {
    std::cerr << "FAIL: CloseRequested wire event missing\n";
    return 1;
  }
  host.respondCloseRequest(sc::kSurface, sheet_id, /*allow=*/true);
  if (pool.windows.contains(sheet_id) ||
      !sc::has_lifecycle_event(collector.events, sheet_id, nv::hybrid::SurfaceLifecycleKind::Closed)) {
    std::cerr << "FAIL: respondCloseRequest(allow=true) did not close sheet\n";
    return 1;
  }

  // 6. AppPresence residency toggle (`QApplication::quitOnLastWindowClosed`) + headless badge.
  host.setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Accessory);
  if (QApplication::quitOnLastWindowClosed() || host.should_exit_on_last_window_closed()) {
    std::cerr << "FAIL: Accessory presence did not disable quitOnLastWindowClosed\n";
    return 1;
  }
  host.setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Standard);
  if (!QApplication::quitOnLastWindowClosed()) {
    std::cerr << "FAIL: Standard presence did not restore quitOnLastWindowClosed\n";
    return 1;
  }

  std::string detail;
  if (!sc::expect_direct_error(
          NV_MOD_UNSUPPORTED, [&] { host.setAppBadge(sc::kSurface, std::string("3")); },
          "headless setAppBadge", &detail)) {
    std::cerr << "FAIL: " << detail << "\n";
    return 1;
  }

  // 7. Policy validation probes (all NV_MOD_INVALID_ARG).
  if (!sc::verify_policy_validation_probes(host, &detail)) {
    std::cerr << "FAIL: policy validation probe failed: " << detail << "\n";
    return 1;
  }

  host.closeSurface(sc::kSurface, flyout_id, /*force=*/true);
  host.closeSurface(sc::kSurface, reopened_settings_id, /*force=*/true);
  app.processEvents();
  host.shutdown();
  pool.clear();

  std::cout << "PASS: app_scene_qt_self_test (" << collector.events.size() << " wire events; "
            << detail << ")\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.setWindowTitle("NV AppScene Qt 6 Showcase");
  window.resize(820, 540);

  auto* central = new QWidget(&window);
  auto* layout = new QVBoxLayout(central);
  layout->addWidget(new QLabel(
      "QtAppSceneHost: capabilities, displays, AppPresence, secondary/flyout/sheet lifecycle, wire events",
      central));

  auto* status_label = new QLabel(central);
  status_label->setTextInteractionFlags(Qt::TextSelectableByMouse);
  layout->addWidget(status_label);

  auto* log_view = new QPlainTextEdit(central);
  log_view->setReadOnly(true);

  EventCollector collector{};
  collector.log_view = log_view;
  QtAppSceneHost host;
  SurfaceWindowPool pool;
  pool.attach(host);
  host.set_target_surface(sc::kSurface);
  host.set_event_sink(NvDirectEventSink{&collector, &EventCollector::on_direct_event});
  host.register_root_surface(static_cast<uint8_t>(nv::hybrid::AppPresence::Standard), 820, 540,
                             "NV AppScene Qt 6 Showcase", /*open_in_wm=*/true);

  uint32_t flyout_sid = 0u;
  bool reanchor_alt = false;
  bool gui_alive = true;

  auto refresh_status = [&]() {
    try {
      const auto caps = host.capabilities(sc::kSurface);
      const auto displays = host.listDisplays(sc::kSurface);
      status_label->setText(QString::fromStdString(
          "presence=" + std::string(sc::presence_name(host.effective_presence())) +
          " | open=" + std::to_string(host.open_surface_count()) + "\n" +
          sc::format_capabilities(caps) + "\n" + sc::format_displays(displays)));
    } catch (const std::exception& err) {
      log_view->appendPlainText(QString::fromStdString(std::string("status -> ") + err.what()));
    } catch (...) {
      log_view->appendPlainText("status -> unknown error");
    }
  };

  pool.on_window_removed = [&](uint32_t sid) {
    if (flyout_sid == sid) flyout_sid = 0u;
    if (gui_alive) refresh_status();
  };
  collector.on_decoded = [&](const sc::DecodedEvent& ev) {
    if (!gui_alive) return;
    if (ev.event_id == NV_MOD_APP_SCENE_EVENT_SURFACE_LIFECYCLE &&
        ev.surface_id != sc::kRootSurfaceId &&
        ev.lifecycle_kind == static_cast<uint8_t>(nv::hybrid::SurfaceLifecycleKind::CloseRequested)) {
      const uint32_t sid = ev.surface_id;
      QTimer::singleShot(0, &window, [&host, &gui_alive, &refresh_status, sid]() {
        if (!gui_alive) return;
        try {
          host.respondCloseRequest(sc::kSurface, sid, /*allow=*/true);
          refresh_status();
        } catch (...) {
        }
      });
    }
  };

  RootCloseFilter root_close_filter([&]() {
    gui_alive = false;
    if (host.effective_presence() != nv::hybrid::AppPresence::Standard) {
      host.setAppPresence(sc::kSurface, nv::hybrid::AppPresence::Standard);
    }
    pool.clear();
    QApplication::quit();
  });
  window.installEventFilter(&root_close_filter);

  auto* row = new QHBoxLayout();
  auto add_btn = [&](const char* label, auto fn) {
    auto* btn = new QPushButton(label, central);
    QObject::connect(btn, &QPushButton::clicked, &window, [log_view, &refresh_status, fn]() {
      try {
        fn();
        refresh_status();
      } catch (const nv::host::DirectError& err) {
        log_view->appendPlainText(QString::fromStdString(
            "error status=" + std::to_string(err.code()) + " (" + err.what() + ")"));
      } catch (const std::exception& err) {
        log_view->appendPlainText(QString::fromStdString(std::string("error: ") + err.what()));
      } catch (...) {
        log_view->appendPlainText("error: unknown exception");
      }
    });
    row->addWidget(btn);
  };

  add_btn("Open Settings", [&]() {
    const uint32_t sid = host.openSurface(sc::kSurface, sc::make_secondary_spec());
    log_view->appendPlainText(QString::fromStdString("openSurface(settings) -> sid=" + std::to_string(sid)));
  });
  add_btn("Toggle Flyout", [&]() {
    const auto res = host.toggleSurface(sc::kSurface, sc::make_flyout_spec());
    if (res.has_value()) {
      flyout_sid = *res;
      log_view->appendPlainText(QString::fromStdString("toggleSurface(popover) -> shown sid=" + std::to_string(*res)));
    } else {
      log_view->appendPlainText("toggleSurface(popover) -> hibernated/hidden");
    }
  });
  add_btn("Reanchor Flyout", [&]() {
    if (flyout_sid == 0u) {
      log_view->appendPlainText("reanchorFlyout -> open flyout first");
      return;
    }
    reanchor_alt = !reanchor_alt;
    const nv::hybrid::ScreenRect anchor =
        reanchor_alt ? nv::hybrid::ScreenRect{560.0f, 0.0f, 28.0f, 24.0f}
                     : nv::hybrid::ScreenRect{260.0f, 0.0f, 28.0f, 24.0f};
    host.reanchorFlyout(sc::kSurface, sc::make_reanchor_spec(flyout_sid, anchor));
  });
  add_btn("Cycle Presence", [&]() {
    const auto next = sc::next_presence(host.effective_presence());
    host.setAppPresence(sc::kSurface, next);
  });
  add_btn("Set Badge", [&]() { host.setAppBadge(sc::kSurface, std::string("4")); });
  add_btn("Probe Invalid", [&]() {
    std::string detail;
    const bool ok = sc::verify_policy_validation_probes(host, &detail);
    log_view->appendPlainText(
        QString::fromStdString(std::string("probes -> ") + (ok ? "PASS: " : "FAIL: ") + detail));
  });

  layout->addLayout(row);
  layout->addWidget(log_view);
  window.setCentralWidget(central);

  refresh_status();
  window.show();
  const int rc = app.exec();
  gui_alive = false;
  collector.on_decoded = nullptr;
  collector.log_view = nullptr;
  pool.on_window_removed = nullptr;
  host.shutdown();
  pool.clear();
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) return run_self_test(argc, argv);
  }
  return run_gui(argc, argv);
}
