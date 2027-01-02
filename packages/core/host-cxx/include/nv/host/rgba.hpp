#pragma once

#include <cstdint>

namespace nv::host {

/// Packs a color as RGBA8888 (`R | G<<8 | B<<16 | A<<24`), the layout of `nativeview_abi::ColorRgba`.
[[nodiscard]] constexpr uint32_t pack_rgba(uint8_t r, uint8_t g, uint8_t b, uint8_t a = 0xFFu) noexcept {
  return static_cast<uint32_t>(r) | (static_cast<uint32_t>(g) << 8u) | (static_cast<uint32_t>(b) << 16u) |
         (static_cast<uint32_t>(a) << 24u);
}

}  // namespace nv::host
