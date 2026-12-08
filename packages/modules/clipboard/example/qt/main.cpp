// Standalone Qt 6 Widgets showcase for `nativeview-clipboard` (`QtClipboardHost`).
#include <cstdint>
#include <cstring>
#include <exception>
#include <iostream>
#include <optional>
#include <string>
#include <vector>

#include <QApplication>
#include <QCoreApplication>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QMainWindow>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QVBoxLayout>
#include <QWidget>
#include <QtGlobal>

#include <nv/clipboard/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::clipboard_qt::QtClipboardHost;
namespace sc = nv::clipboard::showcase;

int run_self_test_impl(int& argc, char** argv) {
  // Isolate `--self-test` from the user's live desktop pasteboard when launched directly.
  if (qEnvironmentVariableIsEmpty("QT_QPA_PLATFORM")) {
    qputenv("QT_QPA_PLATFORM", "offscreen");
  }

  QApplication app(argc, argv);
  QtClipboardHost host;

  // 1. Plain text round-trip.
  host.writeText(sc::kSurface, "NativeView Qt6 Clipboard");
  if (!host.hasText(sc::kSurface) ||
      !host.hasFormat(sc::kSurface, nv::hybrid::ClipboardFormat::PlainText)) {
    std::cerr << "FAIL: hasText/hasFormat(PlainText) false after writeText\n";
    return 1;
  }
  const auto text = host.readText(sc::kSurface);
  if (!text.has_value() || *text != "NativeView Qt6 Clipboard") {
    std::cerr << "FAIL: readText mismatch\n";
    return 1;
  }

  // 2. Validation probes must reject with NV_MOD_INVALID_ARG and preserve prior clipboard text.
  if (!sc::expect_status([&] { host.writeText(sc::kSurface, sc::make_nul_text()); },
                         NV_MOD_INVALID_ARG, "nul_text")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeImagePng(sc::kSurface, sc::make_invalid_png()); },
                         NV_MOD_INVALID_ARG, "bad_png")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeFiles(sc::kSurface, {}); },
                         NV_MOD_INVALID_ARG, "empty_files")) {
    return 1;
  }
  if (!sc::expect_status([&] { host.writeFiles(sc::kSurface, sc::make_over_cap_files()); },
                         NV_MOD_INVALID_ARG, "over_cap_files")) {
    return 1;
  }
  if (!sc::expect_status(
          [&] { host.writeRich(sc::kSurface, nv::hybrid::RichClipboardPayload{}); },
          NV_MOD_INVALID_ARG, "empty_rich")) {
    return 1;
  }
  const auto preserved = host.readText(sc::kSurface);
  if (!preserved.has_value() || *preserved != "NativeView Qt6 Clipboard") {
    std::cerr << "FAIL: failed validation probe mutated prior clipboard contents\n";
    return 1;
  }

  // 3. Rich text round-trip.
  const auto rich = sc::make_sample_rich_payload();
  host.writeRich(sc::kSurface, rich);
  const auto read_rich = host.readRich(sc::kSurface);
  if (!read_rich.has_value() || read_rich->plainText != rich.plainText ||
      read_rich->html != rich.html) {
    std::cerr << "FAIL: readRich mismatch\n";
    return 1;
  }

  // 4. PNG image round-trip.
  const auto png = sc::make_valid_1x1_png();
  host.writeImagePng(sc::kSurface, png);
  const auto read_png = host.readImagePng(sc::kSurface);
  if (!read_png.has_value() || read_png->size() < NV_CLIPBOARD_PNG_SIGNATURE_COUNT ||
      std::memcmp(read_png->data(), NV_CLIPBOARD_PNG_SIGNATURE,
                  NV_CLIPBOARD_PNG_SIGNATURE_COUNT) != 0) {
    std::cerr << "FAIL: readImagePng mismatch or missing PNG header\n";
    return 1;
  }

  // 5. File list round-trip.
  const auto files = sc::make_sample_files();
  host.writeFiles(sc::kSurface, files);
  const auto read_files = host.readFiles(sc::kSurface);
  if (!read_files.has_value() || *read_files != files) {
    std::cerr << "FAIL: readFiles mismatch\n";
    return 1;
  }

  // 6. Async write/read round-trip and cancellation (pre-cancel tombstone + in-flight cancel).
  int32_t async_write_status = NV_MOD_INTERNAL_ERROR;
  bool async_write_done = false;
  host.writeTextAsync(sc::kSurface, 101u, "NativeView Qt6 Async", [&](int32_t status) {
    async_write_status = status;
    async_write_done = true;
  });
  QCoreApplication::processEvents();
  if (!async_write_done || async_write_status != NV_MOD_OK) {
    std::cerr << "FAIL: writeTextAsync done=" << async_write_done
              << " status=" << async_write_status << "\n";
    return 1;
  }

  int32_t async_read_status = NV_MOD_INTERNAL_ERROR;
  bool async_read_done = false;
  std::optional<std::string> async_read_value;
  host.readTextAsync(sc::kSurface, 102u,
                     [&](int32_t status, std::optional<std::string> value) {
                       async_read_status = status;
                       async_read_value = std::move(value);
                       async_read_done = true;
                     });
  QCoreApplication::processEvents();
  if (!async_read_done || async_read_status != NV_MOD_OK || !async_read_value.has_value() ||
      *async_read_value != "NativeView Qt6 Async") {
    std::cerr << "FAIL: readTextAsync done=" << async_read_done
              << " status=" << async_read_status << "\n";
    return 1;
  }

  int32_t async_nul_status = NV_MOD_OK;
  host.writeTextAsync(sc::kSurface, 105u, sc::make_nul_text(),
                      [&](int32_t status) { async_nul_status = status; });
  QCoreApplication::processEvents();
  if (async_nul_status != NV_MOD_INVALID_ARG) {
    std::cerr << "FAIL: writeTextAsync(NUL) returned status=" << async_nul_status << "\n";
    return 1;
  }

  int32_t pre_cancel_write_status = NV_MOD_OK;
  host.cancel(sc::kSurface, 103u);
  host.writeTextAsync(sc::kSurface, 103u, "pre-cancelled",
                      [&](int32_t status) { pre_cancel_write_status = status; });
  QCoreApplication::processEvents();
  if (pre_cancel_write_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: pre-cancelled writeTextAsync returned status=" << pre_cancel_write_status
              << "\n";
    return 1;
  }

  int32_t pre_cancel_read_status = NV_MOD_OK;
  bool pre_cancel_read_done = false;
  host.cancel(sc::kSurface, 104u);
  host.readTextAsync(sc::kSurface, 104u, [&](int32_t status, std::optional<std::string>) {
    pre_cancel_read_status = status;
    pre_cancel_read_done = true;
  });
  QCoreApplication::processEvents();
  if (!pre_cancel_read_done || pre_cancel_read_status != NV_MOD_CANCELLED) {
    std::cerr << "FAIL: pre-cancelled readTextAsync done=" << pre_cancel_read_done
              << " status=" << pre_cancel_read_status << "\n";
    return 1;
  }

  // 7. Clear clipboard.
  host.clear(sc::kSurface);
  if (host.hasText(sc::kSurface)) {
    std::cerr << "FAIL: clipboard still reports text after clear\n";
    return 1;
  }

  std::cout << "PASS: clipboard_qt_self_test\n";
  return 0;
}

int run_self_test(int& argc, char** argv) noexcept {
  try {
    return run_self_test_impl(argc, argv);
  } catch (const nv::host::DirectError& err) {
    std::cerr << "FAIL: unexpected DirectError status=" << err.code() << " (" << err.what()
              << ")\n";
    return 1;
  } catch (const std::exception& err) {
    std::cerr << "FAIL: unexpected exception: " << err.what() << "\n";
    return 1;
  } catch (...) {
    std::cerr << "FAIL: unexpected unknown exception\n";
    return 1;
  }
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  // Declare `host` before `window` so `window` tears down its signal lambdas before `host` destructs.
  QtClipboardHost host;
  QMainWindow window;
  window.setWindowTitle("NV Clipboard Qt 6 Showcase");
  window.resize(720, 480);

  auto* central = new QWidget(&window);
  auto* layout = new QVBoxLayout(central);

  layout->addWidget(
      new QLabel("QtClipboardHost: plain text, rich HTML, PNG, file URIs, and NvClipboardPolicy",
                 central));

  auto* input = new QLineEdit("Hello from NativeView Qt 6!", central);
  layout->addWidget(input);

  auto* log_view = new QPlainTextEdit(central);
  log_view->setReadOnly(true);

  auto* row = new QHBoxLayout();
  auto* write_btn = new QPushButton("Write Text", central);
  auto* read_btn = new QPushButton("Read Text", central);
  auto* rich_btn = new QPushButton("Write Rich", central);
  auto* png_btn = new QPushButton("Write PNG", central);
  auto* files_btn = new QPushButton("Write Files", central);
  auto* probe_btn = new QPushButton("Probe Bad PNG", central);
  auto* clear_btn = new QPushButton("Clear", central);
  row->addWidget(write_btn);
  row->addWidget(read_btn);
  row->addWidget(rich_btn);
  row->addWidget(png_btn);
  row->addWidget(files_btn);
  row->addWidget(probe_btn);
  row->addWidget(clear_btn);
  layout->addLayout(row);
  layout->addWidget(log_view);
  window.setCentralWidget(central);

  auto safe_append = [log_view](const std::string& line) noexcept {
    try {
      log_view->appendPlainText(QString::fromStdString(line));
    } catch (...) {
      std::cerr << line << "\n";
    }
  };

  auto run_action = [safe_append](const char* label, auto&& fn) noexcept {
    try {
      const std::string detail = fn();
      safe_append(std::string(label) + " -> " + detail);
    } catch (const nv::host::DirectError& err) {
      try {
        safe_append(std::string(label) + " -> status=" + std::to_string(err.code()));
      } catch (...) {
        std::cerr << label << " -> status=" << err.code() << "\n";
      }
    } catch (const std::exception& err) {
      try {
        safe_append(std::string(label) + " -> error: " + err.what());
      } catch (...) {
        std::cerr << label << " -> error: " << err.what() << "\n";
      }
    } catch (...) {
      try {
        safe_append(std::string(label) + " -> unknown error");
      } catch (...) {
        std::cerr << label << " -> unknown error\n";
      }
    }
  };

  QObject::connect(write_btn, &QPushButton::clicked, &window, [&]() {
    run_action("writeText", [&]() -> std::string {
      host.writeText(sc::kSurface, input->text().toStdString());
      return "OK";
    });
  });
  QObject::connect(read_btn, &QPushButton::clicked, &window, [&]() {
    run_action("readText", [&]() -> std::string {
      const auto val = host.readText(sc::kSurface);
      return val.has_value() ? *val : "(empty)";
    });
  });
  QObject::connect(rich_btn, &QPushButton::clicked, &window, [&]() {
    run_action("writeRich", [&]() -> std::string {
      host.writeRich(sc::kSurface, sc::make_sample_rich_payload());
      return "OK";
    });
  });
  QObject::connect(png_btn, &QPushButton::clicked, &window, [&]() {
    run_action("writeImagePng", [&]() -> std::string {
      host.writeImagePng(sc::kSurface, sc::make_valid_1x1_png());
      return "OK";
    });
  });
  QObject::connect(files_btn, &QPushButton::clicked, &window, [&]() {
    run_action("writeFiles", [&]() -> std::string {
      host.writeFiles(sc::kSurface, sc::make_sample_files());
      return "OK";
    });
  });
  QObject::connect(probe_btn, &QPushButton::clicked, &window, [&]() {
    run_action("probeBadPng", [&]() -> std::string {
      host.writeImagePng(sc::kSurface, sc::make_invalid_png());
      return "UNEXPECTED OK";
    });
  });
  QObject::connect(clear_btn, &QPushButton::clicked, &window, [&]() {
    run_action("clear", [&]() -> std::string {
      host.clear(sc::kSurface);
      return "OK";
    });
  });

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
