// Shared QImage pixel extraction helper for standalone C++20 Qt 6 module showcases.
#pragma once

#include <QImage>

#include <cstddef>
#include <cstdint>
#include <cstring>
#include <vector>

namespace nv::host::testing {

/// Converts `img` to tightly packed `RGBA8888` bytes without row padding.
[[nodiscard]] inline std::vector<uint8_t> qimage_to_tight_rgba(const QImage& img) {
  if (img.isNull() || img.width() <= 0 || img.height() <= 0) return {};
  const QImage rgba = img.format() == QImage::Format_RGBA8888 ? img : img.convertToFormat(QImage::Format_RGBA8888);
  const int w = rgba.width();
  const int h = rgba.height();
  std::vector<uint8_t> out(static_cast<size_t>(w) * static_cast<size_t>(h) * 4u);
  for (int y = 0; y < h; ++y) {
    std::memcpy(out.data() + static_cast<size_t>(y) * static_cast<size_t>(w) * 4u, rgba.constScanLine(y),
                static_cast<size_t>(w) * 4u);
  }
  return out;
}

}  // namespace nv::host::testing
