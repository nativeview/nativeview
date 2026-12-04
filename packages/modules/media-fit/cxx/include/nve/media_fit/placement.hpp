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

[[nodiscard]] inline bool is_finite_placement(const ImagePlacement& p) noexcept {
  return std::isfinite(p.src_x) && std::isfinite(p.src_y) && std::isfinite(p.src_w) &&
         std::isfinite(p.src_h) && std::isfinite(p.dst_x) && std::isfinite(p.dst_y) &&
         std::isfinite(p.dst_w) && std::isfinite(p.dst_h);
}

[[nodiscard]] inline std::optional<ImagePlacement> compute_placement_f(
    float dst_x, float dst_y, float dst_w, float dst_h, float iw, float ih,
    uint32_t fit) noexcept {
  if (!std::isfinite(dst_x) || !std::isfinite(dst_y) || !std::isfinite(dst_w) ||
      !std::isfinite(dst_h) || !std::isfinite(iw) || !std::isfinite(ih) || dst_w <= 0.0f ||
      dst_h <= 0.0f || iw <= 0.0f || ih <= 0.0f) {
    return std::nullopt;
  }
  uint32_t effective_fit = fit;
  if (fit == NVE_IMAGE_FIT_SCALE_DOWN) {
    effective_fit = (iw > dst_w || ih > dst_h) ? NVE_IMAGE_FIT_CONTAIN : NVE_IMAGE_FIT_NONE;
  }
  ImagePlacement p{};
  switch (effective_fit) {
    case NVE_IMAGE_FIT_FILL:
      p = ImagePlacement{0.0f, 0.0f, iw, ih, dst_x, dst_y, dst_w, dst_h};
      break;
    case NVE_IMAGE_FIT_CONTAIN: {
      const float scale = std::min(dst_w / iw, dst_h / ih);
      const float out_w = std::max(0.0f, iw * scale);
      const float out_h = std::max(0.0f, ih * scale);
      p = ImagePlacement{0.0f,
                         0.0f,
                         iw,
                         ih,
                         dst_x + (dst_w - out_w) * 0.5f,
                         dst_y + (dst_h - out_h) * 0.5f,
                         out_w,
                         out_h};
      break;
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
      if (!(vis_w > 0.0f && vis_h > 0.0f) || !std::isfinite(vis_w) || !std::isfinite(vis_h)) {
        return std::nullopt;
      }
      p = ImagePlacement{std::clamp(clip_x0 - unclipped_x, 0.0f, iw),
                         std::clamp(clip_y0 - unclipped_y, 0.0f, ih),
                         std::min(vis_w, iw),
                         std::min(vis_h, ih),
                         clip_x0,
                         clip_y0,
                         vis_w,
                         vis_h};
      break;
    }
    case NVE_IMAGE_FIT_COVER:
    default: {
      const float scale = std::max(dst_w / iw, dst_h / ih);
      const float src_w = std::clamp(dst_w / scale, 0.0f, iw);
      const float src_h = std::clamp(dst_h / scale, 0.0f, ih);
      p = ImagePlacement{(iw - src_w) * 0.5f,
                         (ih - src_h) * 0.5f,
                         src_w,
                         src_h,
                         dst_x,
                         dst_y,
                         dst_w,
                         dst_h};
      break;
    }
  }
  return is_finite_placement(p) ? std::optional<ImagePlacement>{p} : std::nullopt;
}

[[nodiscard]] inline std::optional<ImagePlacement> compute_placement(
    float dst_x, float dst_y, float dst_w, float dst_h, uint32_t img_w, uint32_t img_h,
    uint32_t fit) noexcept {
  if (img_w == 0u || img_h == 0u) return std::nullopt;
  return compute_placement_f(dst_x, dst_y, dst_w, dst_h, static_cast<float>(img_w),
                             static_cast<float>(img_h), fit);
}

[[nodiscard]] inline std::optional<ImagePlacement> compute_placement_scaled(
    float dst_x, float dst_y, float dst_w, float dst_h, uint32_t nat_w, uint32_t nat_h,
    uint32_t dec_w, uint32_t dec_h, uint32_t fit) noexcept {
  if (dec_w == 0u || dec_h == 0u) return std::nullopt;
  auto placement = compute_placement(dst_x, dst_y, dst_w, dst_h, nat_w, nat_h, fit);
  if (!placement.has_value()) return std::nullopt;
  if (dec_w != nat_w || dec_h != nat_h) {
    const float dw = static_cast<float>(dec_w);
    const float dh = static_cast<float>(dec_h);
    const float sx = dw / static_cast<float>(nat_w);
    const float sy = dh / static_cast<float>(nat_h);
    placement->src_x = std::clamp(placement->src_x * sx, 0.0f, dw);
    placement->src_y = std::clamp(placement->src_y * sy, 0.0f, dh);
    placement->src_w = std::clamp(placement->src_w * sx, 0.0f, dw - placement->src_x);
    placement->src_h = std::clamp(placement->src_h * sy, 0.0f, dh - placement->src_y);
  }
  return is_finite_placement(*placement) ? placement : std::nullopt;
}

enum class ResolvedSampling : uint8_t {
  Nearest = 0u,
  Linear = 1u,
  Trilinear = 2u,
  Cubic = 3u,
};

[[nodiscard]] inline constexpr ResolvedSampling resolve_sampling_mode(
    uint32_t sampling, bool is_exact, bool is_minifying) noexcept {
  if (sampling == NVE_IMAGE_SAMPLING_NEAREST) return ResolvedSampling::Nearest;
  if (sampling == NVE_IMAGE_SAMPLING_LINEAR) return ResolvedSampling::Linear;
  if (is_exact) return ResolvedSampling::Nearest;
  if (is_minifying) return ResolvedSampling::Trilinear;
  return (sampling == NVE_IMAGE_SAMPLING_HIGH) ? ResolvedSampling::Cubic : ResolvedSampling::Linear;
}

[[nodiscard]] inline std::pair<bool, bool> compute_matrix_sampling_flags(
    float m00, float m10, float m01, float m11, float m30, float m31, float m33,
    float dst_w, float dst_h, float src_w, float src_h, bool allow_exact) noexcept {
  const float dst_phys_w = dst_w * std::hypot(m00, m10);
  const float dst_phys_h = dst_h * std::hypot(m01, m11);
  if (!std::isfinite(dst_phys_w) || !std::isfinite(dst_phys_h) ||
      dst_phys_w <= 1e-4f || dst_phys_h <= 1e-4f) {
    return {false, false};
  }
  const bool no_persp = std::abs(m30) < 1e-4f && std::abs(m31) < 1e-4f && std::abs(m33 - 1.0f) < 1e-4f;
  const bool axis_pos = no_persp && std::abs(m10) < 1e-4f && std::abs(m01) < 1e-4f && m00 > 0.0f && m11 > 0.0f;
  const bool is_exact = allow_exact && axis_pos &&
                        std::abs(dst_phys_w - src_w) < 0.01f &&
                        std::abs(dst_phys_h - src_h) < 0.01f;
  bool is_minifying = (dst_phys_w + 0.5f < src_w) || (dst_phys_h + 0.5f < src_h);
  if (!is_minifying && src_w > 0.0f && src_h > 0.0f) {
    const float sx = dst_w / src_w;
    const float sy = dst_h / src_h;
    const float ux = m00 * sx;
    const float uy = m10 * sx;
    const float vx = m01 * sy;
    const float vy = m11 * sy;
    const float dot = ux * vx + uy * vy;
    if (std::abs(dot) > 1e-4f) {
      const float a = ux * ux + uy * uy;
      const float b = vx * vx + vy * vy;
      const float disc = std::sqrt((a - b) * (a - b) + 4.0f * dot * dot);
      const float sigma_min = std::sqrt(std::max(0.0f, 0.5f * (a + b - disc)));
      const float min_src = std::min(src_w, src_h);
      is_minifying = (sigma_min * min_src + 0.5f) < min_src;
    }
  }
  return {is_exact, is_minifying};
}

}  // namespace nve::media_fit
