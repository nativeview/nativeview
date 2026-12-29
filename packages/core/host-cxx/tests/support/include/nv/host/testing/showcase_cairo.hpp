// Shared Cairo offscreen rasterization and pixel extraction helpers for standalone C++20 GTK4
// module showcases.
#pragma once

#include <cairo.h>

#include <nv/host/testing/showcase_pixels.hpp>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <vector>

namespace nv::host::testing {

using CairoSurfacePtr = std::unique_ptr<cairo_surface_t, decltype(&cairo_surface_destroy)>;
using CairoContextPtr = std::unique_ptr<cairo_t, decltype(&cairo_destroy)>;

/// Flushes a `CAIRO_FORMAT_ARGB32` image surface and returns tightly packed RGBA8: unpremultiplied
/// by default, or Cairo's premultiplied channels as stored.
[[nodiscard]] inline std::vector<uint8_t> extract_cairo_surface_rgba(cairo_surface_t* surface, int width, int height,
                                                                    Alpha alpha = Alpha::Straight) {
  if (surface == nullptr || width <= 0 || height <= 0) return {};
  if (cairo_surface_get_type(surface) != CAIRO_SURFACE_TYPE_IMAGE ||
      cairo_image_surface_get_format(surface) != CAIRO_FORMAT_ARGB32) {
    return {};
  }
  cairo_surface_flush(surface);
  const unsigned char* data = cairo_image_surface_get_data(surface);
  const int surf_w = cairo_image_surface_get_width(surface);
  const int surf_h = cairo_image_surface_get_height(surface);
  const int stride = cairo_image_surface_get_stride(surface);
  if (data == nullptr || surf_w < width || surf_h < height || stride < 0 ||
      static_cast<size_t>(stride) < static_cast<size_t>(width) * 4u) {
    return {};
  }
  std::vector<uint8_t> out(static_cast<size_t>(width) * static_cast<size_t>(height) * 4u);
  for (int y = 0; y < height; ++y) {
    const unsigned char* row_bytes = data + static_cast<size_t>(y) * static_cast<size_t>(stride);
    for (int x = 0; x < width; ++x) {
      uint32_t argb = 0u;
      std::memcpy(&argb, row_bytes + static_cast<size_t>(x) * 4u, sizeof(argb));
      const uint8_t a = static_cast<uint8_t>((argb >> 24u) & 0xFFu);
      uint8_t r = static_cast<uint8_t>((argb >> 16u) & 0xFFu);
      uint8_t g = static_cast<uint8_t>((argb >> 8u) & 0xFFu);
      uint8_t b = static_cast<uint8_t>(argb & 0xFFu);
      if (alpha == Alpha::Straight && a > 0u && a < 255u) {
        r = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(r) * 255u + a / 2u) / a));
        g = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(g) * 255u + a / 2u) / a));
        b = static_cast<uint8_t>(std::min<uint32_t>(255u, (static_cast<uint32_t>(b) * 255u + a / 2u) / a));
      }
      const size_t dst = (static_cast<size_t>(y) * static_cast<size_t>(width) + static_cast<size_t>(x)) * 4u;
      out[dst + 0u] = r;
      out[dst + 1u] = g;
      out[dst + 2u] = b;
      out[dst + 3u] = a;
    }
  }
  return out;
}

/// Allocates a transparent `ARGB32` offscreen surface, invokes `draw(cr)`, and returns straight RGBA8.
template <class DrawFn>
[[nodiscard]] inline std::vector<uint8_t> render_cairo_offscreen(int width, int height, DrawFn&& draw) {
  if (width <= 0 || height <= 0) return {};
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  if (!cr || cairo_status(cr.get()) != CAIRO_STATUS_SUCCESS) return {};
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_CLEAR);
  cairo_paint(cr.get());
  cairo_set_operator(cr.get(), CAIRO_OPERATOR_OVER);
  draw(cr.get());
  cr.reset();
  return extract_cairo_surface_rgba(surface.get(), width, height);
}

/// Allocates an `ARGB32` panel filled with `(bg_r, bg_g, bg_b)`, invokes `draw(cr)` returning
/// `bool`, and extracts straight RGBA8 (empty when `draw` returns `false`).
template <class DrawFn>
[[nodiscard]] inline std::vector<uint8_t> rasterize_cairo_panel(int width, int height, uint8_t bg_r, uint8_t bg_g,
                                                                uint8_t bg_b, DrawFn&& draw) {
  if (width <= 0 || height <= 0) return {};
  CairoSurfacePtr surface(cairo_image_surface_create(CAIRO_FORMAT_ARGB32, width, height), &cairo_surface_destroy);
  if (!surface || cairo_surface_status(surface.get()) != CAIRO_STATUS_SUCCESS) return {};
  CairoContextPtr cr(cairo_create(surface.get()), &cairo_destroy);
  cairo_set_source_rgb(cr.get(), bg_r / 255.0, bg_g / 255.0, bg_b / 255.0);
  cairo_paint(cr.get());
  const bool drawn = draw(cr.get());
  cr.reset();
  if (!drawn) return {};
  return extract_cairo_surface_rgba(surface.get(), width, height);
}

}  // namespace nv::host::testing
