// Shared 2D affine transforms, cubic-bezier easing, fit mapping, and vector path builders for
// `nv.lottie` C++20 hosts (Apple CoreGraphics, Windows Direct2D, GTK4 Cairo, Qt 6 QPainter).
#pragma once

#include <nv/lottie/nv_lottie_format_policy.generated.h>
#include <nv/lottie/nv_lottie_policy.generated.h>
#ifdef slots
#pragma push_macro("slots")
#undef slots
#define NV_LOTTIE_GEOMETRY_POP_SLOTS 1
#endif
#include <nv/lottie/nv_lottie_tables.generated.h>
#ifdef NV_LOTTIE_GEOMETRY_POP_SLOTS
#undef NV_LOTTIE_GEOMETRY_POP_SLOTS
#pragma pop_macro("slots")
#endif

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <vector>

namespace nv::lottie_cxx {

inline constexpr float kPi = 3.14159265358979323846f;
inline constexpr float kTau = 6.28318530717958647692f;
inline constexpr float kKappa = 0.5522848f;

enum class PathCmdKind : uint8_t {
  MoveTo = 0,
  LineTo = 1,
  CubicTo = 2,
  Close = 3,
};

struct PathCmd {
  PathCmdKind kind = PathCmdKind::MoveTo;
  float x1 = 0.0f;
  float y1 = 0.0f;
  float x2 = 0.0f;
  float y2 = 0.0f;
  float x3 = 0.0f;
  float y3 = 0.0f;

  static constexpr PathCmd move_to(float x, float y) noexcept {
    return PathCmd{PathCmdKind::MoveTo, x, y, 0.0f, 0.0f, 0.0f, 0.0f};
  }
  static constexpr PathCmd line_to(float x, float y) noexcept {
    return PathCmd{PathCmdKind::LineTo, x, y, 0.0f, 0.0f, 0.0f, 0.0f};
  }
  static constexpr PathCmd cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) noexcept {
    return PathCmd{PathCmdKind::CubicTo, c1x, c1y, c2x, c2y, x, y};
  }
  static constexpr PathCmd close() noexcept {
    return PathCmd{PathCmdKind::Close, 0.0f, 0.0f, 0.0f, 0.0f, 0.0f, 0.0f};
  }
};

struct Affine2D {
  float a = 1.0f;
  float b = 0.0f;
  float c = 0.0f;
  float d = 1.0f;
  float tx = 0.0f;
  float ty = 0.0f;

  static constexpr Affine2D identity() noexcept { return Affine2D{}; }

  static inline Affine2D from_lottie_transform(float ax, float ay, float px, float py,
                                               float sx_pct, float sy_pct, float rot_deg) noexcept {
    const float sx = sx_pct * 0.01f;
    const float sy = sy_pct * 0.01f;
    const float rad = rot_deg * (kPi / 180.0f);
    const float s = std::sin(rad);
    const float cs = std::cos(rad);
    const float ma = cs * sx;
    const float mb = s * sx;
    const float mc = -s * sy;
    const float md = cs * sy;
    return Affine2D{
        ma,
        mb,
        mc,
        md,
        px - (ma * ax + mc * ay),
        py - (mb * ax + md * ay),
    };
  }

  constexpr Affine2D mul(const Affine2D& rhs) const noexcept {
    return Affine2D{
        a * rhs.a + c * rhs.b,
        b * rhs.a + d * rhs.b,
        a * rhs.c + c * rhs.d,
        b * rhs.c + d * rhs.d,
        a * rhs.tx + c * rhs.ty + tx,
        b * rhs.tx + d * rhs.ty + ty,
    };
  }

  constexpr void transform_point(float x, float y, float& ox, float& oy) const noexcept {
    ox = a * x + c * y + tx;
    oy = b * x + d * y + ty;
  }

  inline float approx_scale() const noexcept {
    const float sx = std::sqrt(a * a + b * b);
    const float sy = std::sqrt(c * c + d * d);
    return 0.5f * (sx + sy);
  }
};

inline Affine2D compute_fit_transform(float comp_w, float comp_h, float dst_w, float dst_h,
                                      uint32_t fit_mode) noexcept {
  if (!std::isfinite(comp_w) || !std::isfinite(comp_h) || !std::isfinite(dst_w) ||
      !std::isfinite(dst_h) || comp_w <= 0.0f || comp_h <= 0.0f || dst_w <= 0.0f || dst_h <= 0.0f) {
    return Affine2D::identity();
  }
  const float rx = dst_w / comp_w;
  const float ry = dst_h / comp_h;
  if (fit_mode == NV_LOTTIE_FIT_FILL) {
    return Affine2D{rx, 0.0f, 0.0f, ry, 0.0f, 0.0f};
  }
  const float s = (fit_mode == NV_LOTTIE_FIT_COVER) ? std::max(rx, ry) : std::min(rx, ry);
  return Affine2D{s, 0.0f, 0.0f, s, (dst_w - comp_w * s) * 0.5f, (dst_h - comp_h * s) * 0.5f};
}

inline float solve_cubic_bezier_easing(float u, float ox, float oy, float ix, float iy) noexcept {
  if (u <= 0.0f) return 0.0f;
  if (u >= 1.0f) return 1.0f;
  if (std::fabs(ox - oy) < 1e-5f && std::fabs(ix - iy) < 1e-5f) return u;
  const float x1 = std::clamp(ox, 0.0f, 1.0f);
  const float x2 = std::clamp(ix, 0.0f, 1.0f);
  const float ax = 3.0f * x1 - 3.0f * x2 + 1.0f;
  const float bx = 3.0f * x2 - 6.0f * x1;
  const float cx = 3.0f * x1;

  float t = u;
  float lo = 0.0f;
  float hi = 1.0f;
  for (int iter = 0; iter < 8; ++iter) {
    const float x = ((ax * t + bx) * t + cx) * t - u;
    if (std::fabs(x) < 1e-5f) break;
    if (x < 0.0f) lo = t;
    else hi = t;
    const float dx = (3.0f * ax * t + 2.0f * bx) * t + cx;
    if (std::fabs(dx) > 1e-5f) {
      const float next = t - x / dx;
      if (next > lo && next < hi) {
        t = next;
        continue;
      }
    }
    t = 0.5f * (lo + hi);
  }
  const float ay = 3.0f * oy - 3.0f * iy + 1.0f;
  const float by = 3.0f * iy - 6.0f * oy;
  const float cy = 3.0f * oy;
  return ((ay * t + by) * t + cy) * t;
}

inline void emit_rect_cmds(float cx, float cy, float w, float h, float radius, bool ccw,
                           const Affine2D& xf, std::vector<PathCmd>& out) {
  const float hw = std::fabs(w) * 0.5f;
  const float hh = std::fabs(h) * 0.5f;
  if (hw <= 1e-5f || hh <= 1e-5f) return;
  const float r = std::min(std::max(radius, 0.0f), std::min(hw, hh));
  const float left = cx - hw;
  const float right = cx + hw;
  const float top = cy - hh;
  const float bottom = cy + hh;

  auto move_to = [&](float x, float y) {
    float tx, ty;
    xf.transform_point(x, y, tx, ty);
    out.push_back(PathCmd::move_to(tx, ty));
  };
  auto line_to = [&](float x, float y) {
    float tx, ty;
    xf.transform_point(x, y, tx, ty);
    out.push_back(PathCmd::line_to(tx, ty));
  };
  auto cubic_to = [&](float x1, float y1, float x2, float y2, float x3, float y3) {
    float p1x, p1y, p2x, p2y, p3x, p3y;
    xf.transform_point(x1, y1, p1x, p1y);
    xf.transform_point(x2, y2, p2x, p2y);
    xf.transform_point(x3, y3, p3x, p3y);
    out.push_back(PathCmd::cubic_to(p1x, p1y, p2x, p2y, p3x, p3y));
  };

  if (r <= 1e-4f) {
    if (ccw) {
      move_to(right, top);
      line_to(left, top);
      line_to(left, bottom);
      line_to(right, bottom);
    } else {
      move_to(right, top);
      line_to(right, bottom);
      line_to(left, bottom);
      line_to(left, top);
    }
    out.push_back(PathCmd::close());
    return;
  }

  const float k = r * (1.0f - kKappa);
  if (ccw) {
    move_to(right - r, top);
    line_to(left + r, top);
    cubic_to(left + k, top, left, top + k, left, top + r);
    line_to(left, bottom - r);
    cubic_to(left, bottom - k, left + k, bottom, left + r, bottom);
    line_to(right - r, bottom);
    cubic_to(right - k, bottom, right, bottom - k, right, bottom - r);
    line_to(right, top + r);
    cubic_to(right, top + k, right - k, top, right - r, top);
  } else {
    move_to(right, top + r);
    line_to(right, bottom - r);
    cubic_to(right, bottom - k, right - k, bottom, right - r, bottom);
    line_to(left + r, bottom);
    cubic_to(left + k, bottom, left, bottom - k, left, bottom - r);
    line_to(left, top + r);
    cubic_to(left, top + k, left + k, top, left + r, top);
    line_to(right - r, top);
    cubic_to(right - k, top, right, top + k, right, top + r);
  }
  out.push_back(PathCmd::close());
}

inline void emit_ellipse_cmds(float cx, float cy, float w, float h, bool ccw, const Affine2D& xf,
                              std::vector<PathCmd>& out) {
  const float rx = std::fabs(w) * 0.5f;
  const float ry = std::fabs(h) * 0.5f;
  if (rx <= 1e-5f || ry <= 1e-5f) return;
  const float kx = rx * kKappa;
  const float ky = ry * kKappa;

  float p0x, p0y;
  xf.transform_point(cx, cy - ry, p0x, p0y);
  out.push_back(PathCmd::move_to(p0x, p0y));

  auto cubic = [&](float x1, float y1, float x2, float y2, float x3, float y3) {
    float p1x, p1y, p2x, p2y, p3x, p3y;
    xf.transform_point(x1, y1, p1x, p1y);
    xf.transform_point(x2, y2, p2x, p2y);
    xf.transform_point(x3, y3, p3x, p3y);
    out.push_back(PathCmd::cubic_to(p1x, p1y, p2x, p2y, p3x, p3y));
  };

  if (ccw) {
    cubic(cx - kx, cy - ry, cx - rx, cy - ky, cx - rx, cy);
    cubic(cx - rx, cy + ky, cx - kx, cy + ry, cx, cy + ry);
    cubic(cx + kx, cy + ry, cx + rx, cy + ky, cx + rx, cy);
    cubic(cx + rx, cy - ky, cx + kx, cy - ry, cx, cy - ry);
  } else {
    cubic(cx + kx, cy - ry, cx + rx, cy - ky, cx + rx, cy);
    cubic(cx + rx, cy + ky, cx + kx, cy + ry, cx, cy + ry);
    cubic(cx - kx, cy + ry, cx - rx, cy + ky, cx - rx, cy);
    cubic(cx - rx, cy - ky, cx - kx, cy - ry, cx, cy - ry);
  }
  out.push_back(PathCmd::close());
}

inline void emit_polystar_cmds(bool is_star, float cx, float cy, float points, float rot_deg,
                               float inner_r, float outer_r, float inner_round_pct,
                               float outer_round_pct, const Affine2D& xf,
                               std::vector<PathCmd>& out) {
  const int n = static_cast<int>(std::clamp(std::floor(points), 3.0f, 128.0f));
  const int total = is_star ? (n * 2) : n;
  const float step = kTau / static_cast<float>(total);
  const float base_ang = (rot_deg - 90.0f) * (kPi / 180.0f);
  const float ir = std::max(inner_r, 0.0f);
  const float orad = std::max(outer_r, 0.0f);
  if (orad <= 1e-5f && ir <= 1e-5f) return;
  const bool has_round = std::fabs(inner_round_pct) > 1e-3f || std::fabs(outer_round_pct) > 1e-3f;

  auto vertex_at = [&](int idx, float& vx, float& vy, float& ang, float& rd) {
    ang = base_ang + static_cast<float>(idx) * step;
    const bool is_outer = !is_star || ((idx % 2) == 0);
    const float r = is_outer ? orad : ir;
    const float round = (is_outer ? outer_round_pct : inner_round_pct) * 0.01f;
    vx = cx + std::cos(ang) * r;
    vy = cy + std::sin(ang) * r;
    rd = round * r * 0.47829f;
  };

  float px, py, pa, prd;
  vertex_at(0, px, py, pa, prd);
  float p0x, p0y;
  xf.transform_point(px, py, p0x, p0y);
  out.push_back(PathCmd::move_to(p0x, p0y));

  for (int i = 1; i <= total; ++i) {
    float nx, ny, na, nrd;
    vertex_at(i % total, nx, ny, na, nrd);
    if (has_round && (std::fabs(prd) > 1e-4f || std::fabs(nrd) > 1e-4f)) {
      float c1x, c1y, c2x, c2y, ptx, pty;
      xf.transform_point(px - std::sin(pa) * prd, py + std::cos(pa) * prd, c1x, c1y);
      xf.transform_point(nx + std::sin(na) * nrd, ny - std::cos(na) * nrd, c2x, c2y);
      xf.transform_point(nx, ny, ptx, pty);
      out.push_back(PathCmd::cubic_to(c1x, c1y, c2x, c2y, ptx, pty));
    } else {
      float ptx, pty;
      xf.transform_point(nx, ny, ptx, pty);
      out.push_back(PathCmd::line_to(ptx, pty));
    }
    px = nx;
    py = ny;
    pa = na;
    prd = nrd;
  }
  out.push_back(PathCmd::close());
}

}  // namespace nv::lottie_cxx
