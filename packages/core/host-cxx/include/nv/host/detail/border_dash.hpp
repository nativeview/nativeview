// Dash pattern geometry, rounded-rectangle perimeter quadrature, and CSS linear-gradient line
// helpers shared by `box_borders.hpp` across every C++ host (Apple, GTK, Qt, Windows).
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>

#include "../../generated/nv_runtime_abi.generated.h"
#include "../../generated/nv_tables.generated.h"
#include "../box_shape.hpp"
#include "../core_resources.hpp"

namespace nv::host {

/// Custom visual dash geometry carried optionally in the trailing 3 words of `nv.res.box_borders`.
struct DashPattern {
  float on = 0.0f;
  float off = 0.0f;
  uint8_t cap = static_cast<uint8_t>(NV_STROKE_CAP_BUTT);
  uint8_t align = static_cast<uint8_t>(NV_DASH_ALIGN_RAW);
  bool operator==(const DashPattern&) const = default;
};

/// Path-level dash intervals and endcap ready for rasterizer stroke APIs.
struct ResolvedDash {
  float on = 0.0f;
  float off = 0.0f;
  uint8_t cap = static_cast<uint8_t>(NV_STROKE_CAP_BUTT);
  bool operator==(const ResolvedDash&) const = default;
};

/// Stroke dash pattern `(on_px, off_px)` matching Skia/Web for `Dashed` and `Dotted` styles.
/// `Dotted` uses `(0.01, 2*w)` with round caps so each circular dot has a full `w` gap.
/// Returns `{0, 0}` for `Solid`, `Double`, or `None`.
[[nodiscard]] constexpr std::array<float, 2> border_dash_pattern(uint8_t style, float stroke_width) noexcept {
  const float w = stroke_width > 1.0f ? stroke_width : 1.0f;
  if (style == static_cast<uint8_t>(NV_BORDER_STYLE_DASHED)) return {3.0f * w, 2.0f * w};
  if (style == static_cast<uint8_t>(NV_BORDER_STYLE_DOTTED)) return {0.01f, 2.0f * w};
  return {0.0f, 0.0f};
}

/// Resolves a border's `BorderStyle` and optional custom `DashPattern` into path-level
/// `ResolvedDash` intervals matching Rust `nativeview_engine::resolve_dash_pattern` bit-for-bit,
/// preserving `path_on + path_off == v_on + v_off` under round/square cap compensation.
[[nodiscard]] inline std::optional<ResolvedDash> resolve_dash_pattern(
    uint8_t border_style, float stroke_width, float perimeter_px,
    bool has_dash = false, const DashPattern& pattern = {}) noexcept {
  if (!std::isfinite(stroke_width) || !(stroke_width > 0.0f)) return std::nullopt;
  if (border_style != static_cast<uint8_t>(NV_BORDER_STYLE_DASHED) &&
      border_style != static_cast<uint8_t>(NV_BORDER_STYLE_DOTTED)) {
    return std::nullopt;
  }
  const auto finite_non_neg = [](float v) noexcept { return (std::isfinite(v) && v > 0.0f) ? v : 0.0f; };
  float v_on = 0.0f;
  float v_off = 0.0f;
  uint8_t cap = static_cast<uint8_t>(NV_STROKE_CAP_BUTT);
  uint8_t align = static_cast<uint8_t>(NV_DASH_ALIGN_RAW);
  if (has_dash) {
    v_on = finite_non_neg(pattern.on);
    v_off = finite_non_neg(pattern.off);
    cap = pattern.cap <= static_cast<uint8_t>(NV_STROKE_CAP_MAX)
              ? pattern.cap
              : static_cast<uint8_t>(NV_STROKE_CAP_BUTT);
    align = pattern.align <= static_cast<uint8_t>(NV_DASH_ALIGN_MAX)
                ? pattern.align
                : static_cast<uint8_t>(NV_DASH_ALIGN_RAW);
  } else if (border_style == static_cast<uint8_t>(NV_BORDER_STYLE_DASHED)) {
    v_on = std::max(stroke_width * 3.0f, 3.0f);
    v_off = std::max(stroke_width * 2.0f, 2.0f);
    cap = static_cast<uint8_t>(NV_STROKE_CAP_BUTT);
    align = static_cast<uint8_t>(NV_DASH_ALIGN_RAW);
  } else {
    const float step = std::max(stroke_width * 2.0f, 2.0f);
    v_on = stroke_width;
    v_off = std::max(step - stroke_width, stroke_width);
    cap = static_cast<uint8_t>(NV_STROKE_CAP_ROUND);
    align = static_cast<uint8_t>(NV_DASH_ALIGN_RAW);
  }

  if (!(v_off > 0.0f)) return std::nullopt;
  const float raw_period = v_on + v_off;
  if (!std::isfinite(raw_period) || !(raw_period > 0.0f)) return std::nullopt;

  if (align == static_cast<uint8_t>(NV_DASH_ALIGN_EVEN) && std::isfinite(perimeter_px) && perimeter_px > 0.0f) {
    const float count = std::max(std::round(perimeter_px / raw_period), 1.0f);
    if (std::isfinite(count) && count > 0.0f) {
      const float target_period = perimeter_px / count;
      if (std::isfinite(target_period) && target_period > 0.0f) {
        const float scale = target_period / raw_period;
        v_on *= scale;
        v_off *= scale;
      }
    }
  }

  const float period = v_on + v_off;
  if (!std::isfinite(period) || !(period > 0.0f)) return std::nullopt;

  float on = v_on;
  float off = v_off;
  if (cap != static_cast<uint8_t>(NV_STROKE_CAP_BUTT)) {
    on = std::max(v_on - stroke_width, 0.0f);
    off = std::max(period - on, 0.0f);
  }
  if (!std::isfinite(on) || !std::isfinite(off) || !(off > 0.0f)) return std::nullopt;
  return ResolvedDash{on, off, cap};
}

/// Resolves `BorderStyle` + optional `DashPattern` with period-preserving round-dot epsilon.
[[nodiscard]] inline std::optional<ResolvedDash> resolve_dash_with_dot_eps(
    uint8_t border_style, float stroke_width, float perimeter_px,
    bool has_dash = false, const DashPattern& pattern = {}) noexcept {
  auto r = resolve_dash_pattern(border_style, stroke_width, perimeter_px, has_dash, pattern);
  if (r && r->on <= 0.0f && r->cap != static_cast<uint8_t>(NV_STROKE_CAP_BUTT)) {
    const float eps = std::min(0.01f, r->off * 0.25f);
    r->on = eps;
    r->off = std::max(r->off - eps, eps);
  }
  return r;
}

namespace detail {
/// 5-point Gauss-Legendre quadrature on `[0, 1]` for cubic Bezier arc length (0 allocations).
[[nodiscard]] inline float cubic_arc_length(float p0x, float p0y, float p1x, float p1y,
                                            float p2x, float p2y, float p3x, float p3y) noexcept {
  static constexpr float kNodes[5] = {0.04691008f, 0.23076534f, 0.5f, 0.76923466f, 0.95308992f};
  static constexpr float kWeights[5] = {0.11846344f, 0.23931434f, 0.28444444f, 0.23931434f, 0.11846344f};
  const float ax = p1x - p0x, ay = p1y - p0y;
  const float bx = p2x - p1x, by = p2y - p1y;
  const float cx = p3x - p2x, cy = p3y - p2y;
  float sum = 0.0f;
  for (int i = 0; i < 5; ++i) {
    const float t = kNodes[i];
    const float mt = 1.0f - t;
    const float dx = 3.0f * mt * mt * ax + 6.0f * mt * t * bx + 3.0f * t * t * cx;
    const float dy = 3.0f * mt * mt * ay + 6.0f * mt * t * by + 3.0f * t * t * cy;
    sum += kWeights[i] * std::hypot(dx, dy);
  }
  return sum;
}
}  // namespace detail

/// Zero-allocation path perimeter accumulator for `NV_PATH_VERB_*` emitters (`resolve_box_shape`).
struct PathPerimeter {
  float sx = 0.0f, sy = 0.0f, cx = 0.0f, cy = 0.0f, total = 0.0f;
  bool open = false;
  void feed(uint8_t verb, const float* c) noexcept {
    switch (verb) {
      case NV_PATH_VERB_MOVE_TO:
        sx = cx = c[0]; sy = cy = c[1]; open = true;
        break;
      case NV_PATH_VERB_LINE_TO:
        total += std::hypot(c[0] - cx, c[1] - cy); cx = c[0]; cy = c[1];
        break;
      case NV_PATH_VERB_CUBIC_TO:
        total += detail::cubic_arc_length(cx, cy, c[0], c[1], c[2], c[3], c[4], c[5]);
        cx = c[4]; cy = c[5];
        break;
      case NV_PATH_VERB_CLOSE:
        if (open) { total += std::hypot(sx - cx, sy - cy); cx = sx; cy = sy; open = false; }
        break;
      default: break;
    }
  }
};

/// Computes total perimeter of an `nv.res.box_shape` anchored at `(x, y, w, h)` with `inset_px`.
[[nodiscard]] inline float box_shape_perimeter(std::span<const uint8_t> bytes, float x, float y,
                                               float w, float h, float inset_px) {
  PathPerimeter perim;
  (void)resolve_box_shape(bytes, x, y, w, h, inset_px, [&](uint8_t verb, const float* c) { perim.feed(verb, c); });
  return perim.total;
}

/// Exact perimeter in logical pixels of a rounded rectangle `(w x h)` with uniform circular radius `r`.
[[nodiscard]] inline float rrect_circular_perimeter(float w, float h, float r) noexcept {
  if (!std::isfinite(w) || !std::isfinite(h) || !(w > 0.0f) || !(h > 0.0f)) return 0.0f;
  const float rc = (std::isfinite(r) && r > 0.0f) ? std::min({r, 0.5f * w, 0.5f * h}) : 0.0f;
  if (!(rc > 0.0f)) return 2.0f * (w + h);
  constexpr float kPi = 3.14159265358979323846f;
  return 2.0f * (w + h) - (8.0f - 2.0f * kPi) * rc;
}

/// Exact perimeter in logical pixels of a rounded rectangle `(w x h)` with uniform corner radius `r`
/// and curvature `corner_curve` (`NV_CORNER_CURVE_CIRCULAR` or `NV_CORNER_CURVE_CONTINUOUS`,
/// single-sourced through `nv_box_shape_resolve`).
[[nodiscard]] inline float rrect_perimeter(float w, float h, float r, uint8_t corner_curve) {
  if (!std::isfinite(w) || !std::isfinite(h) || !(w > 0.0f) || !(h > 0.0f)) return 0.0f;
  const float rc = (std::isfinite(r) && r > 0.0f) ? std::min({r, 0.5f * w, 0.5f * h}) : 0.0f;
  if (!(rc > 0.0f)) return 2.0f * (w + h);
  if (corner_curve == static_cast<uint8_t>(NV_CORNER_CURVE_CONTINUOUS)) {
    alignas(4) const auto shape = encode_continuous_rrect_box_shape(rc);
    return box_shape_perimeter(shape, 0.0f, 0.0f, w, h, 0.0f);
  }
  return rrect_circular_perimeter(w, h, rc);
}

/// CSS linear-gradient line endpoints `{x0, y0, x1, y1}` across `(x, y, w, h)` for `angle_deg`.
[[nodiscard]] inline std::array<float, 4> gradient_line_endpoints(float x, float y, float w, float h,
                                                                  float angle_deg) noexcept {
  constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
  const double rad = static_cast<double>(std::isfinite(angle_deg) ? angle_deg : 180.0f) * kDegToRad;
  const double dx = std::sin(rad), dy = -std::cos(rad);
  const double half = 0.5 * (std::fabs(dx) * static_cast<double>(w) + std::fabs(dy) * static_cast<double>(h));
  const double cx = static_cast<double>(x) + 0.5 * static_cast<double>(w);
  const double cy = static_cast<double>(y) + 0.5 * static_cast<double>(h);
  return {static_cast<float>(cx - dx * half), static_cast<float>(cy - dy * half),
          static_cast<float>(cx + dx * half), static_cast<float>(cy + dy * half)};
}

}  // namespace nv::host
