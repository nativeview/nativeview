// Shared Qt 6 helpers for standalone C++20 module showcases: QImage pixel extraction, event
// spinning, and a crash-free log view append.
#pragma once

#include <QCoreApplication>
#include <QEvent>
#include <QEventLoop>
#include <QImage>
#include <QPlainTextEdit>
#include <QString>

#include <nv/host/testing/showcase_pixels.hpp>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <string>
#include <string_view>
#include <vector>

namespace nv::host::testing {

/// Converts `img` to tightly packed RGBA8 bytes without row padding (`alpha`: straight
/// `RGBA8888` by default, or `RGBA8888_Premultiplied`).
[[nodiscard]] inline std::vector<uint8_t> qimage_to_tight_rgba(const QImage& img, Alpha alpha = Alpha::Straight) {
  if (img.isNull() || img.width() <= 0 || img.height() <= 0) return {};
  const QImage::Format format =
      alpha == Alpha::Straight ? QImage::Format_RGBA8888 : QImage::Format_RGBA8888_Premultiplied;
  const QImage rgba = img.format() == format ? img : img.convertToFormat(format);
  const int w = rgba.width();
  const int h = rgba.height();
  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  for (int y = 0; y < h; ++y) {
    std::memcpy(out.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u, rgba.constScanLine(y),
                static_cast<size_t>(w) * 4u);
  }
  return out;
}

/// Runs `rounds` passes of deferred deletes plus all pending events.
inline void spin_qt_events(int rounds = 6) {
  for (int i = 0; i < rounds; ++i) {
    QCoreApplication::sendPostedEvents(nullptr, QEvent::DeferredDelete);
    QCoreApplication::processEvents(QEventLoop::AllEvents);
  }
}

/// Appends `prefix` + `detail` as one line to `log_view` (no-op when null); never throws.
inline void append_log_line(QPlainTextEdit* log_view, std::string_view prefix, const char* detail = nullptr) noexcept {
  if (log_view == nullptr) return;
  try {
    std::string line(prefix);
    if (detail != nullptr) line += detail;
    log_view->appendPlainText(QString::fromStdString(line));
  } catch (...) {
  }
}

}  // namespace nv::host::testing
