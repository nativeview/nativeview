// Shared zero-allocation helpers for `NV_MASK_IMAGE_TAG_CUTOUT` masks across C++ hosts
// (GTK4, Qt Widgets/Quick, Windows Direct2D).
#pragma once

#include "../generated/nv_mask_image.generated.hpp"
#include "box_shape.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>

namespace nv::host {

[[nodiscard]] inline std::optional<MaskImageView> decode_cutout_mask(std::span<const uint8_t> bytes) noexcept {
  if (bytes.empty()) return std::nullopt;
  const auto m = decode_mask_image(bytes);
  if (m.has_value() && m->tag == NV_MASK_IMAGE_TAG_CUTOUT) return m;
  return std::nullopt;
}

[[nodiscard]] inline bool is_cutout_mask(std::span<const uint8_t> bytes) noexcept {
  return decode_cutout_mask(bytes).has_value();
}

[[nodiscard]] inline bool cutout_clip_to_box(const MaskImageView& m) noexcept {
  return (m.cutout_flags & NV_MASK_CUTOUT_FLAG_CLIP_TO_BOX) != 0u;
}

/// Hit-test helper for `NV_MASK_IMAGE_TAG_CUTOUT` masks (`true` when `(px, py)` survives).
[[nodiscard]] inline bool cutout_mask_contains_point(std::span<const uint8_t> bytes, float px, float py,
                                                     float w, float h) noexcept {
  const auto m = decode_cutout_mask(bytes);
  if (!m.has_value()) return true;
  if (cutout_clip_to_box(*m) && (px < 0.0f || py < 0.0f || px > w || py > h)) return false;
  for (uint32_t i = 0u; i < m->cutout_count; ++i) {
    if (box_shape_contains_point(m->cutout_shape_bytes(i), px, py, w, h)) return false;
  }
  return true;
}

/// Union `{x, y, width, height}` of `(ox, oy, w, h)` and all cutout shape vertices/control points.
[[nodiscard]] inline std::array<float, 4> cutout_shapes_bounds(const MaskImageView& m, float ox, float oy,
                                                               float w, float h) {
  float x0 = ox, y0 = oy, x1 = ox + w, y1 = oy + h;
  const auto include = [&](float px, float py) noexcept {
    if (std::isfinite(px) && std::isfinite(py)) {
      x0 = std::min(x0, px); y0 = std::min(y0, py);
      x1 = std::max(x1, px); y1 = std::max(y1, py);
    }
  };
  for (uint32_t i = 0u; i < m.cutout_count; ++i) {
    (void)resolve_box_shape(m.cutout_shape_bytes(i), ox, oy, w, h, 0.0f, [&](uint8_t verb, const float* c) {
      if (verb == NV_PATH_VERB_MOVE_TO || verb == NV_PATH_VERB_LINE_TO) include(c[0], c[1]);
      else if (verb == NV_PATH_VERB_CUBIC_TO) { include(c[0], c[1]); include(c[2], c[3]); include(c[4], c[5]); }
    });
  }
  if (x0 < ox || y0 < oy || x1 > ox + w || y1 > oy + h) {
    x0 -= 1.0f; y0 -= 1.0f; x1 += 1.0f; y1 += 1.0f;
  }
  return {x0, y0, std::max(0.0f, x1 - x0), std::max(0.0f, y1 - y0)};
}

}  // namespace nv::host
