// Helpers shared by the Direct2D renderer, shadow cache, and host window.
#pragma once

#include <nv/windows/host_window.hpp>

namespace nv::win::d2d_internal {

[[nodiscard]] inline D2D1_RECT_F to_d2d(const Rect& r) noexcept { return D2D1::RectF(r.x, r.y, r.right(), r.bottom()); }

/// Packed RGBA8888 (`r | g<<8 | b<<16 | a<<24`) with its alpha scaled by `alpha`.
[[nodiscard]] inline D2D1_COLOR_F to_d2d(uint32_t rgba, float alpha = 1.0f) noexcept {
  const auto ch = [rgba](uint32_t shift) { return static_cast<float>((rgba >> shift) & 0xFFu) / 255.0f; };
  return D2D1::ColorF(ch(0u), ch(8u), ch(16u), ch(24u) * alpha);
}

/// Wide-gamut / HDR `WideColor` as a `D2D1_COLOR_F`: extended linear sRGB (`scRGB`) on
/// `DXGI_FORMAT_R16G16B16A16_FLOAT` targets (preserving HDR > 1.0 and Display P3 primaries),
/// else OKLab perceptually gamut-mapped sRGB on 8-bit UNORM targets.
[[nodiscard]] inline D2D1_COLOR_F to_d2d_wide(const host::WideColor& c, bool scrgb_linear = false,
                                              float alpha = 1.0f) noexcept {
  if (scrgb_linear) {
    const host::WideColor lin = host::wide_color_to_linear_srgb(c);
    return D2D1::ColorF(lin.r, lin.g, lin.b, lin.a * alpha);
  }
  const auto srgb = host::wide_color_to_srgb_gamut_mapped(c);
  return D2D1::ColorF(srgb[0], srgb[1], srgb[2], srgb[3] * alpha);
}

}  // namespace nv::win::d2d_internal
