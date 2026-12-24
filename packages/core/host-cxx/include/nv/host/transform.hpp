// NV host runtime: a node's `nv.transform` row and its 2D affine / 4x4 projective 3D matrices.
//
// Mirrors `Transform2D` and `Mat4` (`packages/core/tables/src/transform.rs`) exactly, so every
// C++ / Objective-C++ host paints and hit-tests the same matrix as Skia, Flutter and the Web:
//
//   M = T(origin) * P_self * T(tx, ty, tz) * S(sx, sy, 1) * Rz(deg) * Rx(rx) * Ry(ry) * T(-origin)
//
// in the node's border-box coordinates (`0..width`, `0..height`, Y down, clockwise Z degrees),
// with `origin = (origin_x * width, origin_y * height)`. When `has_perspective() && !has_transform_ops()`,
// the node is a perspective stage (`child_perspective_matrix`), not a self-transform.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <numbers>

#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"

namespace nv::host {

/// Reduces `deg` modulo `180°` into `(-90°, 90°]` and clamps to `[-89.9, 89.9]` away from `±90°` singularities.
[[nodiscard]] inline float safe_skew_deg(float deg) noexcept {
  constexpr float kEps = 1e-6f;
  constexpr float kMax = 89.9f;
  if (!std::isfinite(deg) || std::fabs(deg) <= kEps) return 0.0f;
  float r = std::fmod(deg, 180.0f);
  if (r > 90.0f) r -= 180.0f;
  else if (r < -90.0f) r += 180.0f;
  const float clamped = std::clamp(r, -kMax, kMax);
  return std::fabs(clamped) <= kEps ? 0.0f : clamped;
}

/// Evaluates `tan(safe_skew_deg(deg))` in radians, guaranteed strictly finite.
[[nodiscard]] inline float safe_skew_tan(float deg) noexcept {
  const float d = safe_skew_deg(deg);
  return d == 0.0f ? 0.0f : std::tan(d * (std::numbers::pi_v<float> / 180.0f));
}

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

/// Column-major 4x4 projective matrix (`m[col * 4 + row]`), matching `nativeview_tables::Mat4`,
/// Core Animation `CATransform3D`, Skia `M44`, and Direct2D `D2D1_MATRIX_4X4_F`.
struct Mat4 {
  std::array<float, 16> m{
      1.0f, 0.0f, 0.0f, 0.0f,  // col 0
      0.0f, 1.0f, 0.0f, 0.0f,  // col 1
      0.0f, 0.0f, 1.0f, 0.0f,  // col 2
      0.0f, 0.0f, 0.0f, 1.0f,  // col 3
  };

  [[nodiscard]] bool operator==(const Mat4&) const noexcept = default;

  [[nodiscard]] static constexpr Mat4 identity() noexcept { return Mat4{}; }

  [[nodiscard]] static constexpr Mat4 from_affine_2d(const Affine2D& a) noexcept {
    return Mat4{{
        a.a,  a.b,  0.0f, 0.0f,  //
        a.c,  a.d,  0.0f, 0.0f,  //
        0.0f, 0.0f, 1.0f, 0.0f,  //
        a.tx, a.ty, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static constexpr Mat4 translation(float tx, float ty, float tz = 0.0f) noexcept {
    return Mat4{{
        1.0f, 0.0f, 0.0f, 0.0f,  //
        0.0f, 1.0f, 0.0f, 0.0f,  //
        0.0f, 0.0f, 1.0f, 0.0f,  //
        tx,   ty,   tz,   1.0f,  //
    }};
  }

  [[nodiscard]] static constexpr Mat4 scale(float sx, float sy, float sz = 1.0f) noexcept {
    return Mat4{{
        sx,   0.0f, 0.0f, 0.0f,  //
        0.0f, sy,   0.0f, 0.0f,  //
        0.0f, 0.0f, sz,   0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 rotate_x(float deg) noexcept {
    const float rad = deg * (std::numbers::pi_v<float> / 180.0f);
    const float s = std::sin(rad), c = std::cos(rad);
    return Mat4{{
        1.0f, 0.0f, 0.0f, 0.0f,  //
        0.0f, c,    s,    0.0f,  //
        0.0f, -s,   c,    0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 rotate_y(float deg) noexcept {
    const float rad = deg * (std::numbers::pi_v<float> / 180.0f);
    const float s = std::sin(rad), c = std::cos(rad);
    return Mat4{{
        c,    0.0f, -s,   0.0f,  //
        0.0f, 1.0f, 0.0f, 0.0f,  //
        s,    0.0f, c,    0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 rotate_z(float deg) noexcept {
    const float rad = deg * (std::numbers::pi_v<float> / 180.0f);
    const float s = std::sin(rad), c = std::cos(rad);
    return Mat4{{
        c,    s,    0.0f, 0.0f,  //
        -s,   c,    0.0f, 0.0f,  //
        0.0f, 0.0f, 1.0f, 0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 skew_x(float deg) noexcept {
    const float t = safe_skew_tan(deg);
    return Mat4{{
        1.0f, 0.0f, 0.0f, 0.0f,  //
        t,    1.0f, 0.0f, 0.0f,  //
        0.0f, 0.0f, 1.0f, 0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 skew_y(float deg) noexcept {
    const float t = safe_skew_tan(deg);
    return Mat4{{
        1.0f, t,    0.0f, 0.0f,  //
        0.0f, 1.0f, 0.0f, 0.0f,  //
        0.0f, 0.0f, 1.0f, 0.0f,  //
        0.0f, 0.0f, 0.0f, 1.0f,  //
    }};
  }

  [[nodiscard]] static Mat4 perspective(float d) noexcept {
    if (!std::isfinite(d) || d <= 1e-6f) return identity();
    return Mat4{{
        1.0f, 0.0f, 0.0f, 0.0f,       //
        0.0f, 1.0f, 0.0f, 0.0f,       //
        0.0f, 0.0f, 1.0f, -1.0f / d,  //
        0.0f, 0.0f, 0.0f, 1.0f,       //
    }};
  }

  [[nodiscard]] static Mat4 perspective_about(float d, float cx, float cy) noexcept {
    if (!std::isfinite(d) || d <= 1e-6f) return identity();
    return translation(cx, cy, 0.0f) * perspective(d) * translation(-cx, -cy, 0.0f);
  }

  [[nodiscard]] Mat4 operator*(const Mat4& rhs) const noexcept {
    Mat4 out{};
    for (size_t col = 0; col < 4; ++col) {
      const float b0 = rhs.m[col * 4], b1 = rhs.m[col * 4 + 1], b2 = rhs.m[col * 4 + 2], b3 = rhs.m[col * 4 + 3];
      out.m[col * 4]     = m[0] * b0 + m[4] * b1 + m[8] * b2 + m[12] * b3;
      out.m[col * 4 + 1] = m[1] * b0 + m[5] * b1 + m[9] * b2 + m[13] * b3;
      out.m[col * 4 + 2] = m[2] * b0 + m[6] * b1 + m[10] * b2 + m[14] * b3;
      out.m[col * 4 + 3] = m[3] * b0 + m[7] * b1 + m[11] * b2 + m[15] * b3;
    }
    return out;
  }

  /// Re-expresses `*this` around pivot `(px, py)`: `T(-px, -py) * M * T(px, py)`.
  [[nodiscard]] Mat4 about(float px, float py) const noexcept {
    return translation(-px, -py, 0.0f) * *this * translation(px, py, 0.0f);
  }

  /// Zeros the Z input column (`self * diag(1, 1, 0, 1)`) for `transform-style: flat`.
  [[nodiscard]] constexpr Mat4 flatten_z() const noexcept {
    Mat4 r = *this;
    r.m[8] = r.m[9] = r.m[10] = r.m[11] = 0.0f;
    return r;
  }

  [[nodiscard]] bool is_identity() const noexcept { return *this == identity(); }

  [[nodiscard]] bool is_2d_affine() const noexcept {
    constexpr float kEps = 1e-6f;
    return std::fabs(m[2]) <= kEps && std::fabs(m[3]) <= kEps && std::fabs(m[6]) <= kEps && std::fabs(m[7]) <= kEps &&
           std::fabs(m[8]) <= kEps && std::fabs(m[9]) <= kEps && std::fabs(m[10] - 1.0f) <= kEps &&
           std::fabs(m[11]) <= kEps && std::fabs(m[14]) <= kEps && std::fabs(m[15] - 1.0f) <= kEps;
  }

  [[nodiscard]] constexpr Affine2D to_affine_2d() const noexcept {
    return Affine2D{m[0], m[1], m[4], m[5], m[12], m[13]};
  }

  /// Projects `(x, y, 0, 1)` to `(out_x, out_y)`; `false` if behind the camera (`w <= 1e-6`).
  [[nodiscard]] bool map_point_2d(float x, float y, float& out_x, float& out_y) const noexcept {
    const float w = m[3] * x + m[7] * y + m[15];
    if (!std::isfinite(w) || w <= 1e-6f) return false;
    const float inv_w = 1.0f / w;
    out_x = (m[0] * x + m[4] * y + m[12]) * inv_w;
    out_y = (m[1] * x + m[5] * y + m[13]) * inv_w;
    return std::isfinite(out_x) && std::isfinite(out_y);
  }

  /// Exact 3x3 projective homography unprojection for hit-testing (`z = 0` plane).
  [[nodiscard]] bool unproject_2d(float px, float py, float& out_x, float& out_y) const noexcept {
    const double h00 = m[0], h01 = m[4], h02 = m[12];
    const double h10 = m[1], h11 = m[5], h12 = m[13];
    const double h20 = m[3], h21 = m[7], h22 = m[15];
    const double c00 = h11 * h22 - h12 * h21;
    const double c01 = -(h01 * h22 - h02 * h21);
    const double c02 = h01 * h12 - h02 * h11;
    const double c10 = -(h10 * h22 - h12 * h20);
    const double c11 = h00 * h22 - h02 * h20;
    const double c12 = -(h00 * h12 - h02 * h10);
    const double c20 = h10 * h21 - h11 * h20;
    const double c21 = -(h00 * h21 - h01 * h20);
    const double c22 = h00 * h11 - h01 * h10;
    const double det = h00 * c00 + h01 * c10 + h02 * c20;
    if (!std::isfinite(det) || std::fabs(det) < 1e-10) return false;
    const double rw = c20 * px + c21 * py + c22;
    if (!std::isfinite(rw) || std::fabs(rw) < 1e-10) return false;
    const double lx = (c00 * px + c01 * py + c02) / rw;
    const double ly = (c10 * px + c11 * py + c12) / rw;
    const double w_fwd = h20 * lx + h21 * ly + h22;
    if (!std::isfinite(lx) || !std::isfinite(ly) || !std::isfinite(w_fwd) || w_fwd <= 1e-6) return false;
    out_x = static_cast<float>(lx);
    out_y = static_cast<float>(ly);
    return std::isfinite(out_x) && std::isfinite(out_y);
  }

  /// CSS Transforms Level 2 backface check (`Mat4::is_backface` in `packages/core/tables`).
  [[nodiscard]] bool is_backface(float cx, float cy) const noexcept {
    const double w_center = static_cast<double>(m[3]) * cx + static_cast<double>(m[7]) * cy + static_cast<double>(m[15]);
    if (!std::isfinite(w_center) || w_center <= 1e-6) return true;
    const double h00 = m[0], h01 = m[4], h02 = m[12];
    const double h10 = m[1], h11 = m[5], h12 = m[13];
    const double h20 = m[3], h21 = m[7], h22 = m[15];
    const double c22 = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) + h02 * (h10 * h21 - h11 * h20);
    // 4x4 determinant via 2x2 minors
    const double s0 = double(m[0]) * m[5] - double(m[1]) * m[4];
    const double s1 = double(m[0]) * m[6] - double(m[2]) * m[4];
    const double s2 = double(m[0]) * m[7] - double(m[3]) * m[4];
    const double s3 = double(m[1]) * m[6] - double(m[2]) * m[5];
    const double s4 = double(m[1]) * m[7] - double(m[3]) * m[5];
    const double s5 = double(m[2]) * m[7] - double(m[3]) * m[6];
    const double c5 = double(m[10]) * m[15] - double(m[11]) * m[14];
    const double c4 = double(m[9]) * m[15] - double(m[11]) * m[13];
    const double c3 = double(m[9]) * m[14] - double(m[10]) * m[13];
    const double c2 = double(m[8]) * m[15] - double(m[11]) * m[12];
    const double c1 = double(m[8]) * m[14] - double(m[10]) * m[12];
    const double c0 = double(m[8]) * m[13] - double(m[9]) * m[12];
    const double det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
    if (!std::isfinite(det) || std::fabs(det) < 1e-10) {
      return !std::isfinite(c22) || c22 <= 1e-6;
    }
    const double inv_22 = c22 / det;
    return !std::isfinite(inv_22) || inv_22 <= 1e-6;
  }
};

/// One node's sealed `nv.transform` row (identity when the node has none).
struct Transform2D {
  float translate_x = 0.0f, translate_y = 0.0f;
  float scale_x = 1.0f, scale_y = 1.0f;
  float rotate_deg = 0.0f;
  float origin_x = 0.5f, origin_y = 0.5f;
  float rotate_x = 0.0f, rotate_y = 0.0f;
  float translate_z = 0.0f;
  float perspective = 0.0f;
  float perspective_origin_x = 0.5f, perspective_origin_y = 0.5f;
  uint8_t transform_style = NV_TRANSFORM_STYLE_FLAT;
  uint8_t backface_visibility = NV_BACKFACE_VISIBILITY_VISIBLE;
  float skew_x = 0.0f, skew_y = 0.0f;

  [[nodiscard]] bool operator==(const Transform2D&) const noexcept = default;

  /// Reads `r` (table defaults when the node has no row), sealing non-finite values to identity
  /// and clamping origins to `0..=1`, as `Transform2D::from_ref` does.
  [[nodiscard]] static Transform2D read(const RowRef& r) noexcept {
    if (!r.present()) return {};
    const auto fin = [&](NvFieldSpec f, float fallback) {
      const float v = r.f32(f);
      return std::isfinite(v) ? v : fallback;
    };
    const float persp = fin(NV_TABLE_TRANSFORM_PERSPECTIVE, 0.0f);
    Transform2D out{};
    out.translate_x = fin(NV_TABLE_TRANSFORM_TRANSLATE_X, 0.0f);
    out.translate_y = fin(NV_TABLE_TRANSFORM_TRANSLATE_Y, 0.0f);
    out.scale_x = fin(NV_TABLE_TRANSFORM_SCALE_X, 1.0f);
    out.scale_y = fin(NV_TABLE_TRANSFORM_SCALE_Y, 1.0f);
    out.rotate_deg = fin(NV_TABLE_TRANSFORM_ROTATE_DEG, 0.0f);
    out.origin_x = std::clamp(fin(NV_TABLE_TRANSFORM_ORIGIN_X, 0.5f), 0.0f, 1.0f);
    out.origin_y = std::clamp(fin(NV_TABLE_TRANSFORM_ORIGIN_Y, 0.5f), 0.0f, 1.0f);
    out.rotate_x = fin(NV_TABLE_TRANSFORM_ROTATE_X, 0.0f);
    out.rotate_y = fin(NV_TABLE_TRANSFORM_ROTATE_Y, 0.0f);
    out.translate_z = fin(NV_TABLE_TRANSFORM_TRANSLATE_Z, 0.0f);
    out.perspective = persp > 1e-6f ? persp : 0.0f;
    out.perspective_origin_x = std::clamp(fin(NV_TABLE_TRANSFORM_PERSPECTIVE_ORIGIN_X, 0.5f), 0.0f, 1.0f);
    out.perspective_origin_y = std::clamp(fin(NV_TABLE_TRANSFORM_PERSPECTIVE_ORIGIN_Y, 0.5f), 0.0f, 1.0f);
    out.transform_style =
        static_cast<uint8_t>(r.opt_u32(NV_TABLE_TRANSFORM_TRANSFORM_STYLE).value_or(NV_TRANSFORM_STYLE_FLAT));
    out.backface_visibility = static_cast<uint8_t>(
        r.opt_u32(NV_TABLE_TRANSFORM_BACKFACE_VISIBILITY).value_or(NV_BACKFACE_VISIBILITY_VISIBLE));
    out.skew_x = fin(NV_TABLE_TRANSFORM_SKEW_X, 0.0f);
    out.skew_y = fin(NV_TABLE_TRANSFORM_SKEW_Y, 0.0f);
    return out;
  }

  [[nodiscard]] bool has_perspective() const noexcept { return std::isfinite(perspective) && perspective > 1e-6f; }
  [[nodiscard]] bool is_preserve_3d() const noexcept { return transform_style == NV_TRANSFORM_STYLE_PRESERVE3D; }
  [[nodiscard]] bool is_backface_hidden() const noexcept { return backface_visibility == NV_BACKFACE_VISIBILITY_HIDDEN; }

  [[nodiscard]] bool has_transform_ops() const noexcept {
    constexpr float kEps = 1e-6f;
    return std::fabs(translate_x) > kEps || std::fabs(translate_y) > kEps || std::fabs(translate_z) > kEps ||
           std::fabs(scale_x - 1.0f) > kEps || std::fabs(scale_y - 1.0f) > kEps || std::fabs(rotate_deg) > kEps ||
           std::fabs(rotate_x) > kEps || std::fabs(rotate_y) > kEps ||
           std::fabs(safe_skew_deg(skew_x)) > kEps || std::fabs(safe_skew_deg(skew_y)) > kEps;
  }

  [[nodiscard]] bool has_3d() const noexcept {
    constexpr float kEps = 1e-6f;
    return std::fabs(rotate_x) > kEps || std::fabs(rotate_y) > kEps || std::fabs(translate_z) > kEps ||
           has_perspective() || is_preserve_3d() || is_backface_hidden();
  }

  /// `true` when this transform row is a complete no-op (`Flat`, `Visible`, no ops, no perspective).
  [[nodiscard]] bool is_identity() const noexcept {
    return !has_transform_ops() && !has_perspective() && !is_preserve_3d() && !is_backface_hidden();
  }

  /// The 2D affine matrix in the node's border-box coordinates for a `width` x `height` box.
  [[nodiscard]] Affine2D matrix(float width, float height) const noexcept {
    constexpr float kEps = 1e-6f;
    const float kx = safe_skew_tan(skew_x), ky = safe_skew_tan(skew_y);
    if (std::fabs(translate_x) <= kEps && std::fabs(translate_y) <= kEps && std::fabs(scale_x - 1.0f) <= kEps &&
        std::fabs(scale_y - 1.0f) <= kEps && std::fabs(rotate_deg) <= kEps && kx == 0.0f && ky == 0.0f) {
      return {};
    }
    float sin_r = 0.0f, cos_r = 1.0f;
    if (std::fabs(rotate_deg) > kEps) {
      const float rad = rotate_deg * (std::numbers::pi_v<float> / 180.0f);
      sin_r = std::sin(rad);
      cos_r = std::cos(rad);
    }
    const float w = std::isfinite(width) ? std::max(width, 0.0f) : 0.0f;
    const float h = std::isfinite(height) ? std::max(height, 0.0f) : 0.0f;
    const float a0 = scale_x * cos_r, b0 = scale_y * sin_r, c0 = -scale_x * sin_r, d0 = scale_y * cos_r;
    const float s00 = 1.0f + kx * ky;
    const float a = a0 * s00 + c0 * ky, b = b0 * s00 + d0 * ky;
    const float c = a0 * kx + c0, d = b0 * kx + d0;
    const float ox = origin_x * w, oy = origin_y * h;
    return Affine2D{a, b, c, d, ox + translate_x - (a * ox + c * oy), oy + translate_y - (b * ox + d * oy)};
  }

  /// This node's own 4x4 projective matrix in surface coordinates for `(rect_x, rect_y, width, height)`.
  /// Returns `Mat4::identity()` when `!has_transform_ops()` (stage perspective uses `child_perspective_matrix`).
  [[nodiscard]] Mat4 surface_matrix_3d(float rect_x, float rect_y, float width, float height) const noexcept {
    constexpr float kEps = 1e-6f;
    if (!has_transform_ops()) return Mat4::identity();
    if (!has_3d()) {
      const float rx = std::isfinite(rect_x) ? rect_x : 0.0f;
      const float ry = std::isfinite(rect_y) ? rect_y : 0.0f;
      return Mat4::from_affine_2d(matrix(width, height).about(-rx, -ry));
    }
    const float w = std::isfinite(width) ? std::max(width, 0.0f) : 0.0f;
    const float h = std::isfinite(height) ? std::max(height, 0.0f) : 0.0f;
    const float rx = std::isfinite(rect_x) ? rect_x : 0.0f;
    const float ry = std::isfinite(rect_y) ? rect_y : 0.0f;
    const float ox = rx + origin_x * w, oy = ry + origin_y * h;

    Mat4 out = Mat4::translation(ox, oy, 0.0f);
    if (has_perspective()) out = out * Mat4::perspective(perspective);
    if (std::fabs(translate_x) > kEps || std::fabs(translate_y) > kEps || std::fabs(translate_z) > kEps) {
      out = out * Mat4::translation(translate_x, translate_y, translate_z);
    }
    if (std::fabs(scale_x - 1.0f) > kEps || std::fabs(scale_y - 1.0f) > kEps) {
      out = out * Mat4::scale(scale_x, scale_y, 1.0f);
    }
    if (std::fabs(rotate_deg) > kEps) out = out * Mat4::rotate_z(rotate_deg);
    if (std::fabs(rotate_x) > kEps) out = out * Mat4::rotate_x(rotate_x);
    if (std::fabs(rotate_y) > kEps) out = out * Mat4::rotate_y(rotate_y);
    if (std::fabs(safe_skew_deg(skew_x)) > kEps) out = out * Mat4::skew_x(skew_x);
    if (std::fabs(safe_skew_deg(skew_y)) > kEps) out = out * Mat4::skew_y(skew_y);
    return out * Mat4::translation(-ox, -oy, 0.0f);
  }

  /// Element-local 4x4 projective matrix over `(0..width, 0..height)`.
  [[nodiscard]] Mat4 matrix_3d(float width, float height) const noexcept {
    return surface_matrix_3d(0.0f, 0.0f, width, height);
  }

  /// Writes the child-only stage perspective matrix into `out` and returns `true` when
  /// `has_perspective() && !has_transform_ops()`.
  [[nodiscard]] bool child_perspective_matrix(float rect_x, float rect_y, float width, float height,
                                              Mat4& out) const noexcept {
    if (!has_perspective() || has_transform_ops()) return false;
    const float w = std::isfinite(width) ? std::max(width, 0.0f) : 0.0f;
    const float h = std::isfinite(height) ? std::max(height, 0.0f) : 0.0f;
    const float rx = std::isfinite(rect_x) ? rect_x : 0.0f;
    const float ry = std::isfinite(rect_y) ? rect_y : 0.0f;
    out = Mat4::perspective_about(perspective, rx + perspective_origin_x * w, ry + perspective_origin_y * h);
    return true;
  }
};

}  // namespace nv::host
