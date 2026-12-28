// Header-only C++20 media placement & scaling math shared by C++/Apple/GTK/Qt/Windows leaves.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <utility>

#include "nv/media_fit/placement_c.h"

namespace nv::media_fit {

/// Where framed content lands in its box (mirror of Rust `ImagePlacement`): draw `src_*` into
/// `dst_*`, or the whole image into `image_*` clipped to `dst_*`.
struct ImagePlacement {
  float src_x = 0.0f;
  float src_y = 0.0f;
  float src_w = 0.0f;
  float src_h = 0.0f;
  float dst_x = 0.0f;
  float dst_y = 0.0f;
  float dst_w = 0.0f;
  float dst_h = 0.0f;
  float image_x = 0.0f;
  float image_y = 0.0f;
  float image_w = 0.0f;
  float image_h = 0.0f;
};

/// Alignment fractions of fitted content in its box (CSS `object-position`).
struct ObjectPosition {
  float x = 0.5f;
  float y = 0.5f;

  friend bool operator==(const ObjectPosition&, const ObjectPosition&) = default;
};

/// Framed part of the content as fractions of its natural size (CSS `object-view-box`).
struct ViewBox {
  float x = 0.0f;
  float y = 0.0f;
  float w = 1.0f;
  float h = 1.0f;

  friend bool operator==(const ViewBox&, const ViewBox&) = default;

  [[nodiscard]] bool is_finite() const noexcept {
    return std::isfinite(x) && std::isfinite(y) && std::isfinite(w) && std::isfinite(h);
  }
  [[nodiscard]] bool is_full() const noexcept {
    return (x == 0.0f && y == 0.0f && w == 1.0f && h == 1.0f) || !is_finite();
  }
  /// Framed pixel rect `{x, y, w, h}` of `(nat_w, nat_h)` content; empty when it frames nothing.
  [[nodiscard]] std::optional<std::array<float, 4>> resolve(float nat_w, float nat_h) const noexcept {
    const ViewBox vb = is_finite() ? *this : ViewBox{};
    const std::array<float, 4> r{vb.x * nat_w, vb.y * nat_h, vb.w * nat_w, vb.h * nat_h};
    for (float v : r) {
      if (!std::isfinite(v)) return std::nullopt;
    }
    if (!(r[2] > 0.0f && r[3] > 0.0f)) return std::nullopt;
    return r;
  }
  /// Decoder target so the framed part fills `(dst_w, dst_h)` at full resolution.
  [[nodiscard]] std::pair<float, float> decode_target(float dst_w, float dst_h) const noexcept {
    if (is_full() || !(w > 0.0f && h > 0.0f)) return {dst_w, dst_h};
    return {dst_w / std::min(w, 1.0f), dst_h / std::min(h, 1.0f)};
  }
};

/// Fit + position + view box (mirror of Rust `Framing`); converts from a bare `NV_IMAGE_FIT_*`.
struct Framing {
  uint32_t fit = NV_IMAGE_FIT_COVER;
  ObjectPosition position{};
  ViewBox view_box{};

  constexpr Framing() noexcept = default;
  // NOLINTNEXTLINE(google-explicit-constructor): a bare fit is a plain framing.
  constexpr Framing(uint32_t f) noexcept : fit(f) {}
  constexpr Framing(uint32_t f, ObjectPosition p, ViewBox v) noexcept : fit(f), position(p), view_box(v) {}

  friend bool operator==(const Framing&, const Framing&) = default;

  [[nodiscard]] ObjectPosition sanitized_position() const noexcept {
    return {std::isfinite(position.x) ? position.x : 0.5f, std::isfinite(position.y) ? position.y : 0.5f};
  }
  /// Whole content, centered: expressible by a platform's built-in scale mode alone.
  [[nodiscard]] bool is_plain() const noexcept {
    const ObjectPosition p = sanitized_position();
    return view_box.is_full() && p.x == 0.5f && p.y == 0.5f;
  }
  [[nodiscard]] std::pair<float, float> fitted_size(float bw, float bh, float cw, float ch) const noexcept {
    switch (fit) {
      case NV_IMAGE_FIT_FILL: return {bw, bh};
      case NV_IMAGE_FIT_CONTAIN: {
        const float s = std::min(bw / cw, bh / ch);
        return {cw * s, ch * s};
      }
      case NV_IMAGE_FIT_NONE: return {cw, ch};
      case NV_IMAGE_FIT_SCALE_DOWN: {
        const float s = std::min(std::min(bw / cw, bh / ch), 1.0f);
        return {cw * s, ch * s};
      }
      case NV_IMAGE_FIT_COVER:
      default: {
        const float s = std::max(bw / cw, bh / ch);
        return {cw * s, ch * s};
      }
    }
  }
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

/// Smallest visible extent `compute_placement` draws (mirror of Rust `MIN_VISIBLE`).
inline constexpr float kMinVisible = NV_MEDIA_FIT_MIN_VISIBLE;

/// Frames an `(img_w, img_h)` image into `(dst_x, dst_y, dst_w, dst_h)` (mirror of Rust
/// `compute_placement`), delegating to the shared C11 `nv_media_fit_compute_placement`.
[[nodiscard]] inline std::optional<ImagePlacement> compute_placement(
    float dst_x, float dst_y, float dst_w, float dst_h, float img_w, float img_h,
    const Framing& framing) noexcept {
  const NvMediaFitFraming c_framing{
      framing.fit,
      framing.position.x,
      framing.position.y,
      framing.view_box.x,
      framing.view_box.y,
      framing.view_box.w,
      framing.view_box.h,
  };
  NvMediaFitPlacement out{};
  if (!nv_media_fit_compute_placement(dst_x, dst_y, dst_w, dst_h, img_w, img_h, c_framing, &out)) {
    return std::nullopt;
  }
  return ImagePlacement{
      out.src_x, out.src_y, out.src_w, out.src_h,
      out.dst_x, out.dst_y, out.dst_w, out.dst_h,
      out.image_x, out.image_y, out.image_w, out.image_h,
  };
}

/// `compute_placement` for a downscaled `(dec_w, dec_h)` texture of a `(nat_w, nat_h)` image:
/// layout uses the natural size, `src_*` decoded texture pixels.
[[nodiscard]] inline std::optional<ImagePlacement> compute_placement_scaled(
    float dst_x, float dst_y, float dst_w, float dst_h, uint32_t nat_w, uint32_t nat_h,
    uint32_t dec_w, uint32_t dec_h, const Framing& framing) noexcept {
  if (dec_w == 0u || dec_h == 0u) return std::nullopt;
  auto placement = compute_placement(dst_x, dst_y, dst_w, dst_h, static_cast<float>(nat_w),
                                     static_cast<float>(nat_h), framing);
  if (!placement.has_value()) return std::nullopt;
  if (dec_w != nat_w || dec_h != nat_h) {
    const float dw = static_cast<float>(dec_w);
    const float dh = static_cast<float>(dec_h);
    const float sx = dw / static_cast<float>(nat_w);
    const float sy = dh / static_cast<float>(nat_h);
    placement->src_x = std::fmin(placement->src_x * sx, dw);
    placement->src_y = std::fmin(placement->src_y * sy, dh);
    placement->src_w = std::fmin(placement->src_w * sx, dw - placement->src_x);
    placement->src_h = std::fmin(placement->src_h * sy, dh - placement->src_y);
  }
  return placement;
}

enum class ResolvedSampling : uint8_t {
  Nearest = 0u,
  Linear = 1u,
  Trilinear = 2u,
  Cubic = 3u,
};

[[nodiscard]] inline constexpr ResolvedSampling resolve_sampling_mode(
    uint32_t sampling, bool is_exact, bool is_minifying) noexcept {
  if (sampling == NV_IMAGE_SAMPLING_NEAREST) return ResolvedSampling::Nearest;
  if (sampling == NV_IMAGE_SAMPLING_LINEAR) return ResolvedSampling::Linear;
  if (is_exact) return ResolvedSampling::Nearest;
  if (is_minifying) return ResolvedSampling::Trilinear;
  return (sampling == NV_IMAGE_SAMPLING_HIGH) ? ResolvedSampling::Cubic : ResolvedSampling::Linear;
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

}  // namespace nv::media_fit
