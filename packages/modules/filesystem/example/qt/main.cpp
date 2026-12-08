// Standalone Qt 6 Widgets showcase for `nativeview-filesystem` (`QtFilesystemHost`).
#include <cstring>
#include <filesystem>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include <QApplication>
#include <QFont>
#include <QHBoxLayout>
#include <QLabel>
#include <QMainWindow>
#include <QPlainTextEdit>
#include <QPointer>
#include <QPushButton>
#include <QVBoxLayout>
#include <QWidget>

#include <nv/filesystem/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::filesystem_qt::QtFilesystemHost;
namespace sc = nv::filesystem::showcase;

void safe_append_log(
    QPlainTextEdit* log_view, std::string_view prefix, const char* detail = nullptr) noexcept {
  if (log_view == nullptr) return;
  try {
    std::string line(prefix);
    if (detail != nullptr) {
      line += detail;
    }
    log_view->appendPlainText(QString::fromStdString(line));
  } catch (...) {
  }
}

void pump_qt(QApplication& app, int rounds = 8) {
  for (int i = 0; i < rounds; ++i) {
    app.processEvents();
  }
}

int run_self_test(int& argc, char** argv) {
  QApplication app(argc, argv);
  QtFilesystemHost host;

  // 1. Resolve all 6 StandardPathKind locations via QStandardPaths.
  std::string temp_dir;
  for (const auto& entry : sc::kStandardPaths) {
    const std::string resolved = host.standardPath(sc::kSurface, entry.kind);
    if (resolved.empty()) {
      std::cerr << "FAIL: standardPath(" << entry.label << ") returned empty string\n";
      return 1;
    }
    if (entry.kind == nv::hybrid::StandardPathKind::Temp) {
      temp_dir = resolved;
    }
  }

  // 2. Sandboxed write / read / list / delete round-trip under Temp (cleaned on scope exit).
  std::string detail;
  if (!sc::run_sandbox_file_roundtrip(std::filesystem::path(temp_dir), "qt", &detail)) {
    std::cerr << "FAIL: temp sandbox round-trip failed: " << detail << "\n";
    return 1;
  }

  // 3. Extension sanitization + generated C-ABI / wire validation probes.
  if (!sc::verify_extension_sanitization_probes(&detail)) {
    std::cerr << "FAIL: extension sanitization probe failed: " << detail << "\n";
    return 1;
  }
  if (!sc::verify_wire_and_enum_probes(host, &detail)) {
    std::cerr << "FAIL: wire/enum probe failed: " << detail << "\n";
    return 1;
  }

  // 4. Non-blocking pickFiles + cancel -> NV_MOD_CANCELLED.
  int32_t pick_status = 0;
  bool pick_done = false;
  host.pickFiles(sc::kSurface, 601u, sc::make_pick_options(temp_dir, true, false),
                 [&](int32_t st, std::vector<std::string>) {
                   pick_status = st;
                   pick_done = true;
                 });
  host.cancel(sc::kSurface, 601u);
  pump_qt(app);
  if (!pick_done || pick_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: pickFiles cancel returned status=" << pick_status << "\n";
    return 1;
  }

  // 5. Non-blocking saveFile + cancel -> NV_MOD_CANCELLED.
  int32_t save_status = 0;
  bool save_done = false;
  host.saveFile(sc::kSurface, 602u, sc::make_save_options(temp_dir),
                [&](int32_t st, std::optional<std::string>) {
                  save_status = st;
                  save_done = true;
                });
  host.cancel(sc::kSurface, 602u);
  pump_qt(app);
  if (!save_done || save_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: saveFile cancel returned status=" << save_status << "\n";
    return 1;
  }

  // 6. Duplicate request_id displacement cancels the prior pending picker cleanly.
  int32_t displaced_status = 0;
  int32_t replacement_status = 0;
  host.pickFiles(sc::kSurface, 603u, sc::make_pick_options(temp_dir, false, false),
                 [&](int32_t st, std::vector<std::string>) { displaced_status = st; });
  host.pickFiles(sc::kSurface, 603u, sc::make_pick_options(temp_dir, false, true),
                 [&](int32_t st, std::vector<std::string>) { replacement_status = st; });
  host.cancel(sc::kSurface, 603u);
  pump_qt(app);
  if (displaced_status != NV_MOD_CANCELLED || replacement_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: duplicate request_id displacement mismatch (" << displaced_status << ", "
              << replacement_status << ")\n";
    return 1;
  }

  std::cout << "PASS: filesystem_qt_self_test (" << detail << ")\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.setWindowTitle("NV Filesystem Qt 6 Showcase");
  window.resize(780, 520);

  QtFilesystemHost host(&window);
  auto* central = new QWidget(&window);
  auto* layout = new QVBoxLayout(central);

  layout->addWidget(new QLabel(
      "QtFilesystemHost: QStandardPaths (6 kinds) + non-blocking QFileDialog::open/cancel + probes",
      central));

  auto* paths_label = new QLabel(central);
  paths_label->setTextInteractionFlags(Qt::TextSelectableByMouse);
  QFont mono("monospace");
  mono.setStyleHint(QFont::TypeWriter);
  paths_label->setFont(mono);
  layout->addWidget(paths_label);

  auto* log_view = new QPlainTextEdit(central);
  log_view->setReadOnly(true);

  uint64_t next_request_id = 1u;
  auto active_request_id = std::make_shared<uint64_t>(0u);

  auto refresh_paths = [&]() {
    paths_label->setText(QString::fromStdString(sc::format_standard_paths(host)));
  };

  auto* row = new QHBoxLayout();
  auto* refresh_btn = new QPushButton("Refresh Paths", central);
  auto* sandbox_btn = new QPushButton("Temp File Round-Trip", central);
  auto* pick_btn = new QPushButton("Open File Picker", central);
  auto* save_btn = new QPushButton("Save File Dialog", central);
  auto* cancel_btn = new QPushButton("Cancel Active Dialog", central);
  auto* probes_btn = new QPushButton("Run Validation Probes", central);
  row->addWidget(refresh_btn);
  row->addWidget(sandbox_btn);
  row->addWidget(pick_btn);
  row->addWidget(save_btn);
  row->addWidget(cancel_btn);
  row->addWidget(probes_btn);
  layout->addLayout(row);
  layout->addWidget(log_view);
  window.setCentralWidget(central);

  QObject::connect(refresh_btn, &QPushButton::clicked, &window, [&]() {
    try {
      refresh_paths();
      log_view->appendPlainText("standardPath -> refreshed all 6 kinds");
    } catch (const std::exception& err) {
      safe_append_log(log_view, "standardPath -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "standardPath -> unknown error");
    }
  });

  QObject::connect(sandbox_btn, &QPushButton::clicked, &window, [&]() {
    try {
      const std::string temp_dir = host.standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Temp);
      std::string detail;
      const bool ok = sc::run_sandbox_file_roundtrip(std::filesystem::path(temp_dir), "qt_gui", &detail);
      log_view->appendPlainText(
          QString::fromStdString(std::string("sandbox -> ") + (ok ? "OK: " : "FAIL: ") + detail));
    } catch (const std::exception& err) {
      safe_append_log(log_view, "sandbox -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "sandbox -> unknown error");
    }
  });

  QObject::connect(pick_btn, &QPushButton::clicked, &window, [&]() {
    try {
      const std::string initial_dir =
          host.standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Documents);
      const uint64_t req = next_request_id++;
      *active_request_id = req;
      QPointer<QPlainTextEdit> safe_log(log_view);
      host.pickFiles(sc::kSurface, req, sc::make_pick_options(initial_dir, true, false),
                     [safe_log, active_request_id, req](int32_t status, std::vector<std::string> files) {
                       try {
                         if (*active_request_id == req) {
                           *active_request_id = 0u;
                         }
                         if (safe_log == nullptr) return;
                         std::string msg = "pickFiles(req=" + std::to_string(req) +
                                           ") -> status=" + std::to_string(status) +
                                           ", count=" + std::to_string(files.size());
                         for (const auto& f : files) msg += "\n  " + f;
                         safe_log->appendPlainText(QString::fromStdString(msg));
                       } catch (...) {
                       }
                     });
    } catch (const std::exception& err) {
      safe_append_log(log_view, "pickFiles -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "pickFiles -> unknown error");
    }
  });

  QObject::connect(save_btn, &QPushButton::clicked, &window, [&]() {
    try {
      const std::string initial_dir =
          host.standardPath(sc::kSurface, nv::hybrid::StandardPathKind::Documents);
      const uint64_t req = next_request_id++;
      *active_request_id = req;
      QPointer<QPlainTextEdit> safe_log(log_view);
      host.saveFile(sc::kSurface, req, sc::make_save_options(initial_dir),
                    [safe_log, active_request_id, req](int32_t status, std::optional<std::string> path) {
                      try {
                        if (*active_request_id == req) {
                          *active_request_id = 0u;
                        }
                        if (safe_log == nullptr) return;
                        const std::string msg =
                            "saveFile(req=" + std::to_string(req) +
                            ") -> status=" + std::to_string(status) +
                            ", path=" + (path.has_value() ? *path : std::string("(none)"));
                        safe_log->appendPlainText(QString::fromStdString(msg));
                      } catch (...) {
                      }
                    });
    } catch (const std::exception& err) {
      safe_append_log(log_view, "saveFile -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "saveFile -> unknown error");
    }
  });

  QObject::connect(cancel_btn, &QPushButton::clicked, &window, [&]() {
    try {
      if (*active_request_id != 0u) {
        const uint64_t req = *active_request_id;
        host.cancel(sc::kSurface, req);
        log_view->appendPlainText(QString::fromStdString("cancel -> req=" + std::to_string(req)));
        *active_request_id = 0u;
      } else {
        log_view->appendPlainText("cancel -> no active request");
      }
    } catch (const std::exception& err) {
      safe_append_log(log_view, "cancel -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "cancel -> unknown error");
    }
  });

  QObject::connect(probes_btn, &QPushButton::clicked, &window, [&]() {
    try {
      std::string detail;
      const bool ext_ok = sc::verify_extension_sanitization_probes(&detail);
      if (!ext_ok) {
        log_view->appendPlainText(QString::fromStdString("probes -> FAIL: " + detail));
        return;
      }
      const bool wire_ok = sc::verify_wire_and_enum_probes(host, &detail);
      log_view->appendPlainText(QString::fromStdString(
          wire_ok ? "probes -> PASS: extension sanitization + NV_MOD_INVALID_ARG/CODEC/UNSUPPORTED"
                  : ("probes -> FAIL: " + detail)));
    } catch (const std::exception& err) {
      safe_append_log(log_view, "probes -> ", err.what());
    } catch (...) {
      safe_append_log(log_view, "probes -> unknown error");
    }
  });

  refresh_paths();
  window.show();
  return app.exec();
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
