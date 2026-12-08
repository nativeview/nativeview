// Standalone Qt 6 Widgets showcase for `nativeview-clipboard` (`QtClipboardHost`).
#include <cstring>
#include <iostream>
#include <string>
#include <vector>

#include <QApplication>
#include <QHBoxLayout>
#include <QLabel>
#include <QLineEdit>
#include <QMainWindow>
#include <QPlainTextEdit>
#include <QPushButton>
#include <QVBoxLayout>
#include <QWidget>

#include <nv/clipboard/qt/host.hpp>
#include "../presets.hpp"

namespace {

using nv::clipboard_qt::QtClipboardHost;
namespace sc = nv::clipboard::showcase;

int run_self_test(int& argc, char** argv) {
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

  // 5. File list round-trip + clear.
  const auto files = sc::make_sample_files();
  host.writeFiles(sc::kSurface, files);
  const auto read_files = host.readFiles(sc::kSurface);
  if (!read_files.has_value() || *read_files != files) {
    std::cerr << "FAIL: readFiles mismatch\n";
    return 1;
  }
  host.clear(sc::kSurface);
  if (host.hasText(sc::kSurface)) {
    std::cerr << "FAIL: clipboard still reports text after clear\n";
    return 1;
  }

  std::cout << "PASS: clipboard_qt_self_test\n";
  return 0;
}

int run_gui(int& argc, char** argv) {
  QApplication app(argc, argv);
  QMainWindow window;
  window.setWindowTitle("NV Clipboard Qt 6 Showcase");
  window.resize(720, 480);

  QtClipboardHost host;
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

  auto run_action = [&](const char* label, auto&& fn) {
    try {
      const std::string detail = fn();
      log_view->appendPlainText(QString::fromStdString(std::string(label) + " -> " + detail));
    } catch (const nv::host::DirectError& err) {
      log_view->appendPlainText(QString::fromStdString(
          std::string(label) + " -> status=" + std::to_string(err.code())));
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
