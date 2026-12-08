// Standalone Qt 6 Widgets showcase for `nativeview-desktop-menu` (`QtDesktopMenuHost`).
#include <cstdio>
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

#include <QApplication>
#include <QHBoxLayout>
#include <QLabel>
#include <QMainWindow>
#include <QMenuBar>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QVBoxLayout>
#include <QWidget>

#include <nv/desktop_menu/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::desktop_menu::QtDesktopMenuHost;
namespace sc = nv::desktop_menu::showcase;

struct EventCollector {
  std::vector<sc::DecodedEvent> events;
  QPlainTextEdit* log_view = nullptr;

  static int32_t on_direct_event(void* ctx, NvSurfaceToken, NvHostServiceId service_id,
                                 uint32_t event_id, uint32_t, const uint8_t* ptr, size_t len) {
    if (ctx == nullptr || service_id != NV_MOD_DESKTOP_MENU_SERVICE_ID) {
      return NV_MOD_OK;
    }
    auto* self = static_cast<EventCollector*>(ctx);
    auto decoded = sc::decode_wire_event(event_id, ptr, len);
    if (self->log_view != nullptr) {
      self->log_view->appendPlainText(QString::fromStdString(decoded.summary));
    }
    self->events.push_back(std::move(decoded));
    return NV_MOD_OK;
  }
};

int run_self_test(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.resize(640, 420);

  EventCollector collector{};
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  QtDesktopMenuHost host(sink);
  const NvSurfaceToken surface{sc::kSurfaceId, 1u};
  host.set_target_surface(surface);
  host.attach_window(sc::kSurfaceId, &window, window.menuBar());

  const auto caps = host.capabilities(surface);
  if (!caps.hasAppMenuBar || !caps.hasWindowMenuBar || !caps.hasNativeContextMenu) {
    std::cerr << "FAIL: unexpected QtDesktopMenuHost capabilities\n";
    host.shutdown();
    return 1;
  }

  host.setAppMenu(surface, sc::build_sample_app_menu());
  QAction* new_act = host.action_for_item(sc::kNewItemId);
  QAction* wrap_act = host.action_for_item(sc::kWordWrapItemId);
  QAction* light_act = host.action_for_item(sc::kThemeLightId);
  QAction* dark_act = host.action_for_item(sc::kThemeDarkId);
  if (new_act == nullptr || wrap_act == nullptr || light_act == nullptr || dark_act == nullptr) {
    std::cerr << "FAIL: expected QActions were not built\n";
    host.shutdown();
    return 1;
  }

  // Trigger real QAction and verify generated wire MenuActionEvent decoding.
  new_act->trigger();
  app.processEvents();
  if (collector.events.empty() || collector.events.back().item_id != sc::kNewItemId) {
    std::cerr << "FAIL: QAction trigger did not emit expected MenuActionEvent\n";
    host.shutdown();
    return 1;
  }

  // O(1) updateItem mutates label, enabled, and checked state in place.
  nv::hybrid::MenuItemPatch patch{};
  patch.itemId = sc::kWordWrapItemId;
  patch.label = "Soft Word Wrap";
  patch.checked = false;
  patch.enabled = false;
  host.updateItem(surface, patch);
  if (wrap_act->text().toStdString() != "Soft Word Wrap" || wrap_act->isChecked() ||
      wrap_act->isEnabled()) {
    std::cerr << "FAIL: updateItem did not mutate QAction in place\n";
    host.shutdown();
    return 1;
  }

  // Radio group mutual exclusion via real QActionGroup trigger.
  dark_act->trigger();
  app.processEvents();
  if (!dark_act->isChecked() || light_act->isChecked()) {
    std::cerr << "FAIL: radio group mutual exclusion failed\n";
    host.shutdown();
    return 1;
  }

  // Embedded NUL label must be rejected with exact NV_MOD_INVALID_ARG.
  bool rejected_nul = false;
  try {
    host.setAppMenu(surface, sc::build_embedded_nul_menu());
  } catch (const nv::host::DirectError& err) {
    rejected_nul = (err.code() == NV_MOD_INVALID_ARG);
  }
  if (!rejected_nul) {
    std::cerr << "FAIL: embedded NUL label was not rejected with NV_MOD_INVALID_ARG\n";
    host.shutdown();
    return 1;
  }

  // Non-blocking context menu creation & shutdown cleanup.
  nv::hybrid::ContextMenuRequest ctx_req{};
  ctx_req.requestId = 42u;
  ctx_req.surfaceId = sc::kSurfaceId;
  ctx_req.x = 64.0f;
  ctx_req.y = 48.0f;
  ctx_req.items = sc::build_sample_context_menu();
  host.showContextMenu(surface, ctx_req);
  app.processEvents();
  host.shutdown();
  app.processEvents();
  if (host.active_popup_count() != 0u) {
    std::cerr << "FAIL: active_popup_count non-zero after shutdown\n";
    return 1;
  }

  std::cout << "PASS: desktop_menu_qt_self_test (" << collector.events.size() << " wire events)\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.setWindowTitle("NV DesktopMenu Qt 6 Showcase");
  window.resize(720, 480);

  auto* central = new QWidget(&window);
  auto* layout = new QVBoxLayout(central);

  auto* header = new QLabel(
      "QtDesktopMenuHost: QMenuBar + O(1) updateItem + non-blocking QMenu::popup + QSystemTrayIcon",
      central);
  layout->addWidget(header);

  auto* log_view = new QPlainTextEdit(central);
  log_view->setReadOnly(true);

  EventCollector collector{};
  collector.log_view = log_view;
  NvDirectEventSink sink{&collector, &EventCollector::on_direct_event};
  QtDesktopMenuHost host(sink);
  const NvSurfaceToken surface{sc::kSurfaceId, 1u};
  host.set_target_surface(surface);
  host.attach_window(sc::kSurfaceId, &window, window.menuBar());
  host.setAppMenu(surface, sc::build_sample_app_menu());

  bool word_wrap = true;
  uint64_t next_ctx_id = 1u;

  auto* buttons = new QHBoxLayout();
  auto* toggle_btn = new QPushButton("Toggle Word Wrap (O(1))", central);
  auto* ctx_btn = new QPushButton("Show Context Menu", central);
  auto* tray_btn = new QPushButton("Install Tray Icon", central);
  auto* probe_btn = new QPushButton("Probe Embedded NUL", central);
  buttons->addWidget(toggle_btn);
  buttons->addWidget(ctx_btn);
  buttons->addWidget(tray_btn);
  buttons->addWidget(probe_btn);
  layout->addLayout(buttons);
  layout->addWidget(log_view);
  window.setCentralWidget(central);

  QObject::connect(toggle_btn, &QPushButton::clicked, &window, [&]() {
    word_wrap = !word_wrap;
    nv::hybrid::MenuItemPatch patch{};
    patch.itemId = sc::kWordWrapItemId;
    patch.checked = word_wrap;
    patch.label = word_wrap ? "Word Wrap (On)" : "Word Wrap (Off)";
    host.updateItem(surface, patch);
    log_view->appendPlainText(QString::fromStdString("updateItem -> " + *patch.label));
  });

  QObject::connect(ctx_btn, &QPushButton::clicked, &window, [&]() {
    nv::hybrid::ContextMenuRequest req{};
    req.requestId = next_ctx_id++;
    req.surfaceId = sc::kSurfaceId;
    req.x = 120.0f;
    req.y = 120.0f;
    req.items = sc::build_sample_context_menu();
    host.showContextMenu(surface, req);
  });

  QObject::connect(tray_btn, &QPushButton::clicked, &window, [&]() {
    try {
      host.setTrayIcon(surface, sc::build_sample_tray_spec());
      log_view->appendPlainText("setTrayIcon -> OK");
    } catch (const nv::host::DirectError& err) {
      log_view->appendPlainText(
          QString::fromStdString("setTrayIcon -> status=" + std::to_string(err.code())));
    }
  });

  QObject::connect(probe_btn, &QPushButton::clicked, &window, [&]() {
    try {
      host.setAppMenu(surface, sc::build_embedded_nul_menu());
      log_view->appendPlainText("probe -> UNEXPECTED OK");
    } catch (const nv::host::DirectError& err) {
      log_view->appendPlainText(
          QString::fromStdString("probe -> rejected status=" + std::to_string(err.code())));
    }
  });

  window.show();
  const int rc = app.exec();
  host.shutdown();
  return rc;
}

}  // namespace

int main(int argc, char** argv) {
  for (int i = 1; i < argc; ++i) {
    if (std::strcmp(argv[i], "--self-test") == 0) {
      return run_self_test(argc, argv);
    }
  }
  return run_gui(argc, argv);
}
