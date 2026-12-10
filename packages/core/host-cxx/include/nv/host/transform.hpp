// NV host runtime: a node's `nv.transform` row and its 2D affine paint matrix.
//
// Mirrors `Transform2D::to_matrix_2d` (`packages/core/tables/src/transform.rs`) exactly, so every
// C++ / Objective-C++ host paints the same matrix as Skia, Flutter and the Web:
//
//   M = T(origin) * T(translate) * S(scale) * R(rotate_deg) * T(-origin)
//
// in the node's border-box coordinates (`0..width`, `0..height`, Y down, clockwise degrees), with
// `origin = (origin_x * width, origin_y * height)`. Nested views compose their parents' matrices
// natively, so a host applies each node's local matrix to its own view only.
#pragma once

#include <algorithm>
#include <cmath>
#include <numbers>

#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"

namespace nv::host {

/// 2D affine matrix `[a, b, c, d, tx, ty]`: `x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`
/// (CSS `matrix(a, b, c, d, tx, ty)`).
struct Affine2D {
  float a = 1.0f, b = 0.0f, c = 0.0f, d = 1.0f, tx = 0.0f, ty = 0.0f;

  [[nodiscard]] bool operator==(const Affine2D&) const noexcept = default;
  [[nodiscard]] bool is_identity() const noexcept { return *this == Affine2D{}; }
  /// `*this` applied after `inner` (`map(outer * inner, p) == map(outer, map(inner, p))`).
  [[nodiscard]] Affine2D operator*(const Affine2D& inner) const noexcept {
    return Affine2D{a * inner.a + c * inner.b,         b * inner.a + d * inner.b,
                    a * inner.c + c * inner.d,         b * inner.c + d * inner.d,
                    a * inner.tx + c * inner.ty + tx,  b * inner.tx + d * inner.ty + ty};
  }
  /// The point mapping to `(x, y)` (`affine_inverse_map_point`): `false` for a singular matrix
  /// (a zero scale), which hit-tests nothing.
  [[nodiscard]] bool inverse_map(float x, float y, float& out_x, float& out_y) const noexcept {
    const float det = a * d - b * c;
    if (!std::isfinite(det) || std::fabs(det) < 1e-8f) return false;
    const float dx = x - tx, dy = y - ty;
    out_x = (d * dx - c * dy) / det;
    out_y = (-b * dx + a * dy) / det;
    return std::isfinite(out_x) && std::isfinite(out_y);
  }
  [[nodiscard]] static Affine2D translation(float x, float y) noexcept { return Affine2D{1.0f, 0.0f, 0.0f, 1.0f, x, y}; }
  /// The same mapping expressed around pivot `(px, py)` instead of the box origin:
  /// `T(-p) * M * T(p)` (a `CALayer` / `QQuickItem` transform applied about its anchor).
  [[nodiscard]] Affine2D about(float px, float py) const noexcept {
    return translation(-px, -py) * *this * translation(px, py);
  }
};

/// One node's sealed `nv.transform` row (identity when the node has none).
struct Transform2D {
  float translate_x = 0.0f, translate_y = 0.0f;
  float scale_x = 1.0f, scale_y = 1.0f;
  float rotate_deg = 0.0f;
  float origin_x = 0.5f, origin_y = 0.5f;

  [[nodiscard]] bool operator==(const Transform2D&) const noexcept = default;

  /// Reads `r` (table defaults when the node has no row), sealing non-finite values to identity
  /// and clamping the origin to `0..=1`, as `Transform2D::to_matrix_2d` does.
  [[nodiscard]] static Transform2D read(const RowRef& r) noexcept {
    if (!r.present()) return {};
    const auto fin = [&](NvFieldSpec f, float fallback) {
      const float v = r.f32(f);
      return std::isfinite(v) ? v : fallback;
    };
    return Transform2D{fin(NV_TABLE_TRANSFORM_TRANSLATE_X, 0.0f), fin(NV_TABLE_TRANSFORM_TRANSLATE_Y, 0.0f),
                       fin(NV_TABLE_TRANSFORM_SCALE_X, 1.0f),     fin(NV_TABLE_TRANSFORM_SCALE_Y, 1.0f),
                       fin(NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f),
                       std::clamp(fin(NV_TABLE_TRANSFORM_ORIGIN_X, 0.5f), 0.0f, 1.0f),
                       std::clamp(fin(NV_TABLE_TRANSFORM_ORIGIN_Y, 0.5f), 0.0f, 1.0f)};
  }

  /// `true` when the transform maps every point to itself (origin irrelevant), within the
  /// reference's `1e-6` epsilon.
  [[nodiscard]] bool is_identity() const noexcept {
    constexpr float kEps = 1e-6f;
    return std::fabs(translate_x) <= kEps && std::fabs(translate_y) <= kEps && std::fabs(scale_x - 1.0f) <= kEps &&
           std::fabs(scale_y - 1.0f) <= kEps && std::fabs(rotate_deg) <= kEps;
  }

  /// The matrix in the node's border-box coordinates for a `width` x `height` box.
  [[nodiscard]] Affine2D matrix(float width, float height) const noexcept {
    if (is_identity()) return {};
    float sin_r = 0.0f, cos_r = 1.0f;
    if (std::fabs(rotate_deg) > 1e-6f) {
      const float rad = rotate_deg * (std::numbers::pi_v<float> / 180.0f);
      sin_r = std::sin(rad);
      cos_r = std::cos(rad);
    }
    const float w = std::isfinite(width) ? std::max(width, 0.0f) : 0.0f;
    const float h = std::isfinite(height) ? std::max(height, 0.0f) : 0.0f;
    const float a = scale_x * cos_r, b = scale_y * sin_r, c = -scale_x * sin_r, d = scale_y * cos_r;
    const float ox = origin_x * w, oy = origin_y * h;
    return Affine2D{a, b, c, d, ox + translate_x - (a * ox + c * oy), oy + translate_y - (b * ox + d * oy)};
  }
};

}  // namespace nv::host
