// Header-only C++20 media placement & scaling math shared by C++/Apple/GTK/Qt/Windows leaves.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <utility>

#include "nve/media_fit/nve_media_fit_values.generated.h"

namespace nve::media_fit {

struct ImagePlacement {
  float src_x = 0.0f;
  float src_y = 0.0f;
  float src_w = 0.0f;
  float src_h = 0.0f;
  float dst_x = 0.0f;
  float dst_y = 0.0f;
  float dst_w = 0.0f;
  float dst_h = 0.0f;
};

[[nodiscard]] inline constexpr std::pair<uint32_t, uint32_t> compute_scaled_dimensions(
    uint32_t nat_w, uint32_t nat_h, uint32_t max_edge) noexcept {
  if (max_edge == 0u || nat_w == 0u || nat_h == 0u) return {nat_w, nat_h};
  const uint32_t nat_max = nat_w >= nat_h ? nat_w : nat_h;
  if (nat_max <= max_edge) return {nat_w, nat_h};
  if (nat_w >= nat_h) {
    const uint64_t scaled_h = (static_cast<uint64_t>(nat_h) * max_edge + nat_w / 2u) / nat_w;
    return {max_edge, scaled_h == 0u ? 1u : static_cast<uint32_t>(scaled_h)};
  }
  const uint64_t scaled_w = (static_cast<uint64_t>(nat_w) * max_edge + nat_h / 2u) / nat_h;
  return {scaled_w == 0u ? 1u : static_cast<uint32_t>(scaled_w), max_edge};
}

[[nodiscard]] inline std::optional<std::array<float, 4>> unclipped_image_dest_rect(
    float dw, float dh, float nw, float nh, uint32_t fit) noexcept {
  if (!std::isfinite(dw) || !std::isfinite(dh) || !std::isfinite(nw) || !std::isfinite(nh) ||
      dw <= 0.0f || dh <= 0.0f || nw <= 0.0f || nh <= 0.0f) {
    return std::nullopt;
  }
  float w = dw;
  float h = dh;
  switch (fit) {
    case NVE_IMAGE_FIT_FILL:
      break;
    case NVE_IMAGE_FIT_CONTAIN: {
      const float s = std::min(dw / nw, dh / nh);
      w = nw * s;
      h = nh * s;
      break;
    }
    case NVE_IMAGE_FIT_COVER: {
      const float s = std::max(dw / nw, dh / nh);
      w = nw * s;
      h = nh * s;
      break;
    }
    case NVE_IMAGE_FIT_NONE:
      w = nw;
      h = nh;
      break;
    case NVE_IMAGE_FIT_SCALE_DOWN: {
      const float s = std::min(std::min(dw / nw, dh / nh), 1.0f);
      w = nw * s;
      h = nh * s;
      break;
    }
    default: {
      const float s = std::max(dw / nw, dh / nh);
      w = nw * s;
      h = nh * s;
      break;
    }
  }
  const std::array<float, 4> rect{(dw - w) * 0.5f, (dh - h) * 0.5f, w, h};
  for (float v : rect) {
    if (!std::isfinite(v)) return std::nullopt;
  }
  return rect;
}

[[nodiscard]] inline std::optional<ImagePlacement> compute_placement(
    float dst_x, float dst_y, float dst_w, float dst_h, uint32_t img_w, uint32_t img_h,
    uint32_t fit) noexcept {
  if (!std::isfinite(dst_x) || !std::isfinite(dst_y) || !std::isfinite(dst_w) ||
      !std::isfinite(dst_h) || dst_w <= 0.0f || dst_h <= 0.0f || img_w == 0u || img_h == 0u) {
    return std::nullopt;
  }
  const float iw = static_cast<float>(img_w);
  const float ih = static_cast<float>(img_h);
  uint32_t effective_fit = fit;
  if (fit == NVE_IMAGE_FIT_SCALE_DOWN) {
    effective_fit = (iw > dst_w || ih > dst_h) ? NVE_IMAGE_FIT_CONTAIN : NVE_IMAGE_FIT_NONE;
  }
  switch (effective_fit) {
    case NVE_IMAGE_FIT_FILL:
      return ImagePlacement{0.0f, 0.0f, iw, ih, dst_x, dst_y, dst_w, dst_h};
    case NVE_IMAGE_FIT_CONTAIN: {
      const float scale = std::min(dst_w / iw, dst_h / ih);
      const float out_w = std::max(0.0f, iw * scale);
      const float out_h = std::max(0.0f, ih * scale);
      return ImagePlacement{0.0f,
                            0.0f,
                            iw,
                            ih,
                            dst_x + (dst_w - out_w) * 0.5f,
                            dst_y + (dst_h - out_h) * 0.5f,
                            out_w,
                            out_h};
    }
    case NVE_IMAGE_FIT_NONE: {
      const float unclipped_x = dst_x + (dst_w - iw) * 0.5f;
      const float unclipped_y = dst_y + (dst_h - ih) * 0.5f;
      const float clip_x0 = std::max(unclipped_x, dst_x);
      const float clip_y0 = std::max(unclipped_y, dst_y);
      const float clip_x1 = std::min(unclipped_x + iw, dst_x + dst_w);
      const float clip_y1 = std::min(unclipped_y + ih, dst_y + dst_h);
      const float vis_w = clip_x1 - clip_x0;
      const float vis_h = clip_y1 - clip_y0;
      if (vis_w <= 0.0f || vis_h <= 0.0f) return std::nullopt;
      return ImagePlacement{std::clamp(clip_x0 - unclipped_x, 0.0f, iw),
                            std::clamp(clip_y0 - unclipped_y, 0.0f, ih),
                            std::min(vis_w, iw),
                            std::min(vis_h, ih),
                            clip_x0,
                            clip_y0,
                            vis_w,
                            vis_h};
    }
    case NVE_IMAGE_FIT_COVER:
    default: {
      const float scale = std::max(dst_w / iw, dst_h / ih);
      const float src_w = std::clamp(dst_w / scale, 0.0f, iw);
      const float src_h = std::clamp(dst_h / scale, 0.0f, ih);
      return ImagePlacement{(iw - src_w) * 0.5f,
                            (ih - src_h) * 0.5f,
                            src_w,
                            src_h,
                            dst_x,
                            dst_y,
                            dst_w,
                            dst_h};
    }
  }
}

}  // namespace nve::media_fit
