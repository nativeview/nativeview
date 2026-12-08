// Standalone Qt 6 Widgets + POSIX AF_UNIX IPC showcase for `nativeview-linking`
// (`LinuxLinkingHost`, `QtFileOpenBridge`, and `nv_linking_linux_*` inbound IPC).
#include <atomic>
#include <cstdio>
#include <cstring>
#include <exception>
#include <iostream>
#include <memory>
#include <string>
#include <unistd.h>

#include <QApplication>
#include <QFileOpenEvent>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QMainWindow>
#include <QMetaObject>
#include <QPlainTextEdit>
#include <QPointer>
#include <QPushButton>
#include <QUrl>
#include <QVBoxLayout>
#include <QWidget>

#include <nv/linking/linux/core.h>
#include <nv/linking/linux/host.hpp>
#include <nv/linking/qt/file_open.hpp>

#include "self_test.hpp"

namespace {

using linking_qt_showcase::HookGuard;
using linking_qt_showcase::kSurfaceA;
using linking_qt_showcase::LinuxLinkingHost;
using linking_qt_showcase::on_direct_event;
using linking_qt_showcase::QtFileOpenBridge;
using linking_qt_showcase::run_self_test;
using linking_qt_showcase::WakeCounter;

struct GuiBridgeState {
  QCoreApplication* app = nullptr;
  WakeCounter wakes;
  LinuxLinkingHost host;
  QPointer<QPlainTextEdit> log_view;
  QPointer<QLabel> status_label;
  std::shared_ptr<std::atomic<bool>> alive = std::make_shared<std::atomic<bool>>(true);
  std::string channel;
  bool ipc_bound = false;

  void update_status() {
    if (status_label.isNull()) return;
    status_label->setText(QString::fromStdString(
        "url_received wakes: " + std::to_string(wakes.count.load(std::memory_order_acquire)) +
        " | IPC channel: " + channel + (ipc_bound ? " (listening)" : " (bind failed)")));
  }

  void log(const std::string& line) {
    if (log_view != nullptr) {
      log_view->appendPlainText(QString::fromStdString(line));
    }
    update_status();
  }

  void log_cstr_safe(const char* line) noexcept {
    if (line == nullptr) return;
    try {
      if (log_view != nullptr) {
        log_view->appendPlainText(QString::fromUtf8(line));
      }
      update_status();
    } catch (...) {
    }
  }

  void log_safe_status(const char* op, int32_t code) noexcept {
    char buf[256];
    if (std::snprintf(buf, sizeof(buf), "%s -> status=%d", op ? op : "op", static_cast<int>(code)) >
        0) {
      log_cstr_safe(buf);
    }
  }

  void log_safe_error(const char* op, const char* msg) noexcept {
    char buf[256];
    if (std::snprintf(buf, sizeof(buf), "%s -> error: %s", op ? op : "op", msg ? msg : "unknown") >
        0) {
      log_cstr_safe(buf);
    }
  }

  void log_safe_unknown(const char* op) noexcept {
    char buf[256];
    if (std::snprintf(buf, sizeof(buf), "%s -> unknown error", op ? op : "op") > 0) {
      log_cstr_safe(buf);
    }
  }
};

void on_gui_ipc_url(void* ctx, const uint8_t* ptr, size_t len) noexcept {
  try {
    auto* st = static_cast<GuiBridgeState*>(ctx);
    if (st == nullptr || ptr == nullptr || len == 0u) return;
    const auto alive = st->alive;
    if (alive == nullptr || !alive->load(std::memory_order_acquire)) return;
    QCoreApplication* app = st->app;
    if (app == nullptr) return;
    const std::string copy(reinterpret_cast<const char*>(ptr), len);
    const int32_t rc = st->host.deliver_incoming_url(copy);
    if (!alive->load(std::memory_order_acquire)) return;
    QMetaObject::invokeMethod(
        app,
        [alive, st, copy, rc]() noexcept {
          try {
            if (alive == nullptr || !alive->load(std::memory_order_acquire)) {
              return;
            }
            st->log("AF_UNIX IPC inbound -> " + copy + " (status=" + std::to_string(rc) + ")");
          } catch (const nv::host::DirectError& err) {
            std::fprintf(stderr, "GUI IPC queued callback DirectError: status=%d\n",
                         static_cast<int>(err.code()));
          } catch (const std::exception& err) {
            std::fprintf(stderr, "GUI IPC queued callback exception: %s\n", err.what());
          } catch (...) {
            std::fprintf(stderr, "GUI IPC queued callback unknown exception\n");
          }
        },
        Qt::QueuedConnection);
  } catch (const nv::host::DirectError& err) {
    std::fprintf(stderr, "on_gui_ipc_url DirectError: status=%d\n", static_cast<int>(err.code()));
  } catch (const std::exception& err) {
    std::fprintf(stderr, "on_gui_ipc_url exception: %s\n", err.what());
  } catch (...) {
    std::fprintf(stderr, "on_gui_ipc_url unknown exception\n");
  }
}

int run_gui(int& argc, char** argv) {
  try {
    QApplication app(argc, argv);

    GuiBridgeState state{};
    state.app = &app;
    state.channel = "nv-linking-qt-gui-" + std::to_string(static_cast<long>(::getpid()));
    state.host.set_event_sink(NvDirectEventSink{&state.wakes, &on_direct_event});

    QMainWindow window;
    window.setWindowTitle("NV Linking Qt 6 Showcase");
    window.resize(780, 520);

    QtFileOpenBridge file_open_bridge(state.host);
    file_open_bridge.install();

    auto* central = new QWidget(&window);
    auto* layout = new QVBoxLayout(central);

    layout->addWidget(new QLabel(
        "LinuxLinkingHost + QtFileOpenBridge (QEvent::FileOpen) + POSIX AF_UNIX single-instance IPC",
        central));

    state.status_label = new QLabel(central);
    layout->addWidget(state.status_label);

    auto* input = new QLineEdit("nvdemo://docs/getting-started", central);
    layout->addWidget(input);

    state.log_view = new QPlainTextEdit(central);
    state.log_view->setReadOnly(true);

    auto* row = new QHBoxLayout();
    auto* can_btn = new QPushButton("Can Open", central);
    auto* open_btn = new QPushButton("Open URL", central);
    auto* qt_ev_btn = new QPushButton("Simulate QFileOpen", central);
    auto* ipc_btn = new QPushButton("Forward AF_UNIX", central);
    auto* drain_btn = new QPushButton("Drain Pending", central);
    auto* probe_btn = new QPushButton("Probe Invalid", central);
    row->addWidget(can_btn);
    row->addWidget(open_btn);
    row->addWidget(qt_ev_btn);
    row->addWidget(ipc_btn);
    row->addWidget(drain_btn);
    row->addWidget(probe_btn);
    layout->addLayout(row);
    layout->addWidget(state.log_view);
    window.setCentralWidget(central);

    QObject::connect(can_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        const bool can = state.host.canOpenUrl(kSurfaceA, input->text().toStdString());
        state.log(std::string("canOpenUrl -> ") + (can ? "true" : "false"));
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("canOpenUrl", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("canOpenUrl", err.what());
      } catch (...) {
        state.log_safe_unknown("canOpenUrl");
      }
    });
    QObject::connect(open_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        state.host.openUrl(kSurfaceA, input->text().toStdString());
        state.log("openUrl -> OK");
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("openUrl", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("openUrl", err.what());
      } catch (...) {
        state.log_safe_unknown("openUrl");
      }
    });
    QObject::connect(qt_ev_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        QFileOpenEvent ev(QUrl(input->text()));
        QCoreApplication::sendEvent(&app, &ev);
        state.log("Dispatched QFileOpenEvent -> " + input->text().toStdString());
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("QFileOpenEvent", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("QFileOpenEvent", err.what());
      } catch (...) {
        state.log_safe_unknown("QFileOpenEvent");
      }
    });
    QObject::connect(ipc_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        const std::string url = input->text().toStdString();
        const int32_t rc = nv_linking_linux_forward_url(
            state.channel.c_str(), reinterpret_cast<const uint8_t*>(url.data()), url.size());
        state.log("forward_url -> status=" + std::to_string(rc));
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("forward_url", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("forward_url", err.what());
      } catch (...) {
        state.log_safe_unknown("forward_url");
      }
    });
    QObject::connect(drain_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        const auto next = state.host.takePendingUrl(kSurfaceA);
        state.log("takePendingUrl -> " + (next.has_value() ? *next : "(empty)"));
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("takePendingUrl", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("takePendingUrl", err.what());
      } catch (...) {
        state.log_safe_unknown("takePendingUrl");
      }
    });
    QObject::connect(probe_btn, &QPushButton::clicked, &window, [&]() noexcept {
      try {
        try {
          (void)state.host.canOpenUrl(kSurfaceA, "javascript:alert(1)");
          state.log("probe(canOpenUrl javascript:) -> UNEXPECTED OK");
        } catch (const nv::host::DirectError& err) {
          state.log_safe_status("probe(canOpenUrl javascript:)", err.code());
        }
        const int32_t rc = state.host.deliver_incoming_url("not a valid url");
        state.log("probe(incoming syntax) -> status=" + std::to_string(rc));
      } catch (const nv::host::DirectError& err) {
        state.log_safe_status("probe", err.code());
      } catch (const std::exception& err) {
        state.log_safe_error("probe", err.what());
      } catch (...) {
        state.log_safe_unknown("probe");
      }
    });

    HookGuard ipc_guard(
        nv_linking_linux_install_inbound_hook(state.channel.c_str(), &on_gui_ipc_url, &state),
        state.alive);
    state.ipc_bound = (ipc_guard.hook != nullptr);
    state.update_status();
    if (ipc_guard.hook == nullptr) {
      state.log("WARNING: failed to bind AF_UNIX IPC channel '" + state.channel +
                "' (another instance may own it or runtime dir unavailable)");
    }

    window.show();
    const int rc = app.exec();
    if (state.alive != nullptr) {
      state.alive->store(false, std::memory_order_release);
    }
    ipc_guard.reset();
    file_open_bridge.remove();
    state.host.set_event_sink(NvDirectEventSink{nullptr, nullptr});
    return rc;
  } catch (const nv::host::DirectError& err) {
    std::cerr << "FAIL: unhandled DirectError in GUI: status=" << err.code() << "\n";
    return 1;
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unhandled exception in GUI: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unhandled unknown exception in GUI\n";
    return 1;
  }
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
