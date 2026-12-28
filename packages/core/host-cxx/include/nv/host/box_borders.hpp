// Zero-copy validator/decoder and geometry resolver for `nv.res.box_borders` (`Visual::box_borders`),
// `BorderStyle` (`Solid | Dashed | Dotted | Double | None`), `CornerShapeKind`, and decoupled
// focus-ring / CSS outline geometry shared across every C++ host (Apple, GTK, Qt, Windows).
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <initializer_list>
#include <optional>
#include <span>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "api.h"
#include "box_shape.hpp"
#include "core_resources.hpp"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kBoxBordersKind = Key64(NV_TABLE_VISUAL_BOX_BORDERS_RESOURCE_KIND);

/// Default Tailwind v4 focus ring color (`rgba(59, 130, 246, 128)`) used when `ring` / `ring-2`
/// is authored without an explicit `ring-<color>`.
inline constexpr uint32_t kDefaultRingColorRgba = 0x80F6823Bu;

/// Minimum border/outline width in logical pixels (`1.5px`) required to render twin lines for
/// `BorderStyle::Double` (thinner widths fall back to a solid stroke).
inline constexpr float kBorderDoubleMinWidth =
    static_cast<float>(NV_BORDER_DOUBLE_MIN_WIDTH_TENTHS) * 0.1f;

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

/// Decoded stack-resident `nv.res.box_borders` payload (0 heap allocations).
struct BoxBorders {
  uint8_t side_width_mask = 0u;
  uint8_t side_color_mask = 0u;
  uint8_t side_style_mask = 0u;
  bool logical_inline = false;
  std::array<float, 4> widths{0.0f, 0.0f, 0.0f, 0.0f};
  std::array<uint32_t, 4> colors{0u, 0u, 0u, 0u};
  std::array<uint8_t, 4> styles{
      static_cast<uint8_t>(NV_BORDER_STYLE_SOLID),
      static_cast<uint8_t>(NV_BORDER_STYLE_SOLID),
      static_cast<uint8_t>(NV_BORDER_STYLE_SOLID),
      static_cast<uint8_t>(NV_BORDER_STYLE_SOLID),
  };
  uint32_t ring_flags = 0u;
  float ring_width = 0.0f;
  uint32_t ring_color = 0u;
  float ring_offset_width = 0.0f;
  uint32_t ring_offset_color = 0u;
  bool ring_inset = false;
  bool has_dash = false;
  DashPattern dash{};

  [[nodiscard]] bool has_sides() const noexcept {
    return (side_width_mask | side_color_mask | side_style_mask) != 0u;
  }
  [[nodiscard]] bool has_ring() const noexcept { return (ring_flags & NV_BOX_BORDERS_RING_ANY_MASK) != 0u; }
  bool operator==(const BoxBorders&) const = default;
};

/// Resolved border properties of a single physical box edge (`Top=0, Right=1, Bottom=2, Left=3`).
struct ResolvedSideBorder {
  float width = 0.0f;
  uint32_t color = 0u;
  uint8_t style = static_cast<uint8_t>(NV_BORDER_STYLE_SOLID);

  [[nodiscard]] bool visible() const noexcept {
    return width > 0.0f && style != static_cast<uint8_t>(NV_BORDER_STYLE_NONE) && (color >> 24) > 0u;
  }
  bool operator==(const ResolvedSideBorder&) const = default;
};

/// Resolved layout-neutral focus/accent ring parameters (`width == 0.0f` => absent).
struct ResolvedRing {
  float width = 0.0f;
  uint32_t color = 0u;
  float offset_width = 0.0f;
  uint32_t offset_color = 0u;
  bool inset = false;

  [[nodiscard]] bool active() const noexcept { return width > 0.0f; }
  [[nodiscard]] bool visible() const noexcept { return width > 0.0f && (color >> 24) > 0u; }
  [[nodiscard]] float outset_extent() const noexcept {
    if (inset || !std::isfinite(width) || !(width > 0.0f)) return 0.0f;
    const float off = (std::isfinite(offset_width) && offset_width > 0.0f) ? offset_width : 0.0f;
    const float total = off + width;
    return (std::isfinite(total) && total > 0.0f) ? total : 0.0f;
  }
  bool operator==(const ResolvedRing&) const = default;
};

/// Fully resolved physical per-side borders (`[Top, Right, Bottom, Left]`), optional focus ring,
/// and optional custom dash pattern.
struct ResolvedBoxBorders {
  std::array<ResolvedSideBorder, 4> sides{};
  ResolvedRing ring{};
  bool has_dash = false;
  DashPattern dash{};

  [[nodiscard]] bool is_uniform_border() const noexcept {
    return sides[1] == sides[0] && sides[2] == sides[0] && sides[3] == sides[0];
  }
  [[nodiscard]] bool has_visible_border() const noexcept {
    return sides[0].visible() || sides[1].visible() || sides[2].visible() || sides[3].visible();
  }
  [[nodiscard]] bool has_ring() const noexcept { return ring.active(); }
  [[nodiscard]] bool has_visible_ring() const noexcept { return ring.visible(); }
  /// Effective uniform border width (`BorderStyle::None -> 0.0f`); for non-uniform sides returns
  /// the minimum side width so inset geometry never clips into thinner edges.
  [[nodiscard]] float uniform_width() const noexcept {
    const auto eff = [](const ResolvedSideBorder& s) noexcept {
      return (s.style == static_cast<uint8_t>(NV_BORDER_STYLE_NONE) || !std::isfinite(s.width) || !(s.width > 0.0f))
                 ? 0.0f
                 : s.width;
    };
    return std::min({eff(sides[0]), eff(sides[1]), eff(sides[2]), eff(sides[3])});
  }
  bool operator==(const ResolvedBoxBorders&) const = default;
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

/// Validates and decodes an `nv.res.box_borders` payload with zero heap allocations.
/// Returns `std::nullopt` on malformed alignment, unknown flag bits, non-finite/negative/`-0.0`
/// widths, out-of-range `BorderStyle` discriminants, invalid semantic slots, or wrong word count.
[[nodiscard]] inline std::optional<BoxBorders> decode_box_borders(std::span<const uint8_t> bytes) noexcept {
  if ((bytes.size() & 3u) != 0u || bytes.size() < NV_BOX_BORDERS_HEADER_WORDS * 4u) return std::nullopt;
  const auto word = [&](size_t i) noexcept { return nv_load_u32_le(bytes.data() + i * 4u); };
  const size_t words = bytes.size() / 4u;
  const uint32_t flags = word(0u);
  const bool has_sides = (flags & NV_BOX_BORDERS_ANY_SIDE_MASK) != 0u;
  const bool has_ring = (flags & NV_BOX_BORDERS_RING_ANY_MASK) != 0u;
  const bool has_sem = (flags & NV_BOX_BORDERS_FLAG_HAS_SEMANTIC_SLOTS) != 0u;
  if ((flags & NV_BOX_BORDERS_FLAG_RING_INSET) != 0u &&
      (flags & NV_BOX_BORDERS_FLAG_RING_INSET_SET) == 0u) {
    return std::nullopt;
  }
  if ((flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0u && !has_sides) return std::nullopt;

  const uint32_t ss = (flags >> NV_BOX_BORDERS_SIDE_STYLE_SHIFT) & 0x0Fu;
  for (uint32_t i = 0u; i < 4u; ++i) {
    const uint32_t st =
        (flags >> (NV_BOX_BORDERS_STYLE_BITS_SHIFT + i * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE)) &
        NV_BOX_BORDERS_STYLE_MASK;
    if ((ss & (1u << i)) != 0u) {
      if (st > NV_BOX_BORDERS_BORDER_STYLE_MAX) return std::nullopt;
    } else if (st != 0u) {
      return std::nullopt;
    }
  }

  const size_t base_words = size_t{NV_BOX_BORDERS_HEADER_WORDS} +
                            (has_sides ? size_t{NV_BOX_BORDERS_SIDES_WORDS} : 0u) +
                            (has_ring ? size_t{NV_BOX_BORDERS_RING_WORDS} : 0u) +
                            (has_sem ? size_t{NV_BOX_BORDERS_SEMANTIC_WORDS} : 0u);
  const bool has_dash = words == base_words + size_t{NV_BOX_BORDERS_DASH_WORDS};
  if ((words != base_words && !has_dash) || words > size_t{NV_BOX_BORDERS_MAX_WORDS}) return std::nullopt;
  if (!has_sides && !has_ring && !has_dash) return std::nullopt;

  BoxBorders out{};
  const uint32_t sw = (flags >> NV_BOX_BORDERS_SIDE_WIDTH_SHIFT) & 0x0Fu;
  const uint32_t sc = (flags >> NV_BOX_BORDERS_SIDE_COLOR_SHIFT) & 0x0Fu;
  out.side_width_mask = static_cast<uint8_t>(sw);
  out.side_color_mask = static_cast<uint8_t>(sc);
  out.side_style_mask = static_cast<uint8_t>(ss);
  out.logical_inline = (flags & NV_BOX_BORDERS_FLAG_LOGICAL_INLINE) != 0u;
  out.ring_flags = flags & NV_BOX_BORDERS_RING_ANY_MASK;
  out.ring_inset = (flags & NV_BOX_BORDERS_FLAG_RING_INSET) != 0u;

  constexpr uint32_t kNegZero = 0x80000000u;
  size_t cursor = NV_BOX_BORDERS_HEADER_WORDS;
  if (has_sides) {
    for (size_t i = 0u; i < 4u; ++i) {
      const uint32_t raw_w = word(cursor + i);
      if ((sw & (1u << i)) != 0u) {
        if (raw_w == kNegZero) return std::nullopt;
        const float w = std::bit_cast<float>(raw_w);
        if (!std::isfinite(w) || w < 0.0f) return std::nullopt;
        out.widths[i] = w;
      } else if (raw_w != 0u) {
        return std::nullopt;
      }
      const uint32_t raw_c = word(cursor + 4u + i);
      if ((sc & (1u << i)) != 0u) {
        out.colors[i] = raw_c;
      } else if (raw_c != 0u) {
        return std::nullopt;
      }
      if ((ss & (1u << i)) != 0u) {
        const uint32_t st =
            (flags >> (NV_BOX_BORDERS_STYLE_BITS_SHIFT +
                       static_cast<uint32_t>(i) * NV_BOX_BORDERS_STYLE_BITS_PER_SIDE)) &
            NV_BOX_BORDERS_STYLE_MASK;
        out.styles[i] = static_cast<uint8_t>(st);
      }
    }
    cursor += NV_BOX_BORDERS_SIDES_WORDS;
  }

  if (has_ring) {
    const uint32_t raw_rw = word(cursor);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_WIDTH) != 0u) {
      if (raw_rw == kNegZero) return std::nullopt;
      const float rw = std::bit_cast<float>(raw_rw);
      if (!std::isfinite(rw) || rw < 0.0f) return std::nullopt;
      out.ring_width = rw;
    } else if (raw_rw != 0u) {
      return std::nullopt;
    }
    const uint32_t raw_rc = word(cursor + 1u);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0u) {
      out.ring_color = raw_rc;
    } else if (raw_rc != 0u) {
      return std::nullopt;
    }
    const uint32_t raw_ow = word(cursor + 2u);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0u) {
      if (raw_ow == kNegZero) return std::nullopt;
      const float ow = std::bit_cast<float>(raw_ow);
      if (!std::isfinite(ow) || ow < 0.0f) return std::nullopt;
      out.ring_offset_width = ow;
    } else if (raw_ow != 0u) {
      return std::nullopt;
    }
    const uint32_t raw_oc = word(cursor + 3u);
    if ((flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0u) {
      out.ring_offset_color = raw_oc;
    } else if (raw_oc != 0u) {
      return std::nullopt;
    }
    cursor += NV_BOX_BORDERS_RING_WORDS;
  }

  if (has_sem) {
    const std::array<uint16_t, 6> sem_slots = {
        static_cast<uint16_t>(word(cursor) & 0xFFFFu),
        static_cast<uint16_t>(word(cursor) >> 16),
        static_cast<uint16_t>(word(cursor + 1u) & 0xFFFFu),
        static_cast<uint16_t>(word(cursor + 1u) >> 16),
        static_cast<uint16_t>(word(cursor + 2u) & 0xFFFFu),
        static_cast<uint16_t>(word(cursor + 2u) >> 16),
    };
    const std::array<bool, 6> present = {
        (sc & (1u << 0)) != 0u,
        (sc & (1u << 1)) != 0u,
        (sc & (1u << 2)) != 0u,
        (sc & (1u << 3)) != 0u,
        (flags & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0u,
        (flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0u,
    };
    bool any_bound = false;
    for (size_t i = 0u; i < 6u; ++i) {
      const uint16_t raw = sem_slots[i];
      if (raw == static_cast<uint16_t>(NV_SEMANTIC_SLOT_NONE_RAW)) continue;
      if (!present[i]) return std::nullopt;
      if ((raw & NV_SEMANTIC_SLOT_ROLE_MASK) >= NV_SEMANTIC_COLOR_COUNT) return std::nullopt;
      if ((raw & NV_SEMANTIC_SLOT_ALPHA_FLAG) == 0u && (raw >> 8) != 0u) return std::nullopt;
      any_bound = true;
    }
    if (!any_bound) return std::nullopt;
    cursor += NV_BOX_BORDERS_SEMANTIC_WORDS;
  }

  if (has_dash) {
    const uint32_t raw_on = word(cursor);
    const uint32_t raw_off = word(cursor + 1u);
    const uint32_t meta = word(cursor + 2u);
    if (raw_on == kNegZero || raw_off == kNegZero) return std::nullopt;
    const float on = std::bit_cast<float>(raw_on);
    const float off = std::bit_cast<float>(raw_off);
    if (!std::isfinite(on) || on < 0.0f || !std::isfinite(off) || off < 0.0f) return std::nullopt;
    const float period = on + off;
    if (!std::isfinite(period) || !(period > 0.0f)) return std::nullopt;
    constexpr uint32_t kUsedMask =
        NV_BOX_BORDERS_DASH_CAP_MASK | (NV_BOX_BORDERS_DASH_ALIGN_MASK << NV_BOX_BORDERS_DASH_ALIGN_SHIFT);
    if ((meta & ~kUsedMask) != 0u) return std::nullopt;
    const uint32_t cap = meta & NV_BOX_BORDERS_DASH_CAP_MASK;
    const uint32_t align = (meta >> NV_BOX_BORDERS_DASH_ALIGN_SHIFT) & NV_BOX_BORDERS_DASH_ALIGN_MASK;
    if (cap > NV_STROKE_CAP_MAX || align > NV_DASH_ALIGN_MAX) return std::nullopt;
    out.has_dash = true;
    out.dash = DashPattern{on, off, static_cast<uint8_t>(cap), static_cast<uint8_t>(align)};
  }

  return out;
}

/// Resolves complete physical per-side borders (`[Top, Right, Bottom, Left]`) and optional focus
/// ring against scalar `Visual::{border_width, border_color, border_style}` and `is_rtl`.
[[nodiscard]] inline ResolvedBoxBorders resolve_box_borders(float base_width, uint32_t base_color,
                                                            uint8_t base_style,
                                                            const BoxBorders* borders,
                                                            bool is_rtl) noexcept {
  const auto clean_non_neg = [](float v) noexcept { return (std::isfinite(v) && v > 0.0f) ? v : 0.0f; };
  const uint8_t eff_base_style =
      base_style <= static_cast<uint8_t>(NV_BOX_BORDERS_BORDER_STYLE_MAX)
          ? base_style
          : static_cast<uint8_t>(NV_BORDER_STYLE_SOLID);
  const float raw_base = clean_non_neg(base_width);
  const float eff_base_w =
      eff_base_style == static_cast<uint8_t>(NV_BORDER_STYLE_NONE) ? 0.0f : raw_base;
  const ResolvedSideBorder def{eff_base_w, base_color, eff_base_style};
  ResolvedBoxBorders out{{def, def, def, def}, {}};
  if (borders == nullptr) return out;

  if (borders->has_sides()) {
    for (size_t phys = 0u; phys < 4u; ++phys) {
      const size_t slot =
          (borders->logical_inline && is_rtl) ? (phys == 1u ? 3u : (phys == 3u ? 1u : phys)) : phys;
      const uint8_t bit = static_cast<uint8_t>(1u << slot);
      const uint8_t st = (borders->side_style_mask & bit) != 0u ? borders->styles[slot] : eff_base_style;
      const float w = st == static_cast<uint8_t>(NV_BORDER_STYLE_NONE)
                          ? 0.0f
                          : ((borders->side_width_mask & bit) != 0u ? clean_non_neg(borders->widths[slot])
                                                                    : raw_base);
      const uint32_t c = (borders->side_color_mask & bit) != 0u ? borders->colors[slot] : base_color;
      out.sides[phys] = ResolvedSideBorder{w, c, st};
    }
  }

  if ((borders->ring_flags & NV_BOX_BORDERS_FLAG_RING_WIDTH) != 0u &&
      std::isfinite(borders->ring_width) && borders->ring_width > 0.0f) {
    out.ring.width = borders->ring_width;
    out.ring.color = (borders->ring_flags & NV_BOX_BORDERS_FLAG_RING_COLOR) != 0u
                         ? borders->ring_color
                         : kDefaultRingColorRgba;
    out.ring.offset_width = (borders->ring_flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_WIDTH) != 0u
                                ? clean_non_neg(borders->ring_offset_width)
                                : 0.0f;
    out.ring.offset_color = (borders->ring_flags & NV_BOX_BORDERS_FLAG_RING_OFFSET_COLOR) != 0u
                                ? borders->ring_offset_color
                                : 0u;
    out.ring.inset =
        (borders->ring_flags & NV_BOX_BORDERS_FLAG_RING_INSET_SET) != 0u && borders->ring_inset;
  }

  if (borders->has_dash) {
    out.has_dash = true;
    out.dash = borders->dash;
  }

  return out;
}

/// Resolved centerline stroke geometry for a layout-neutral CSS `outline` or focus ring band
/// around `(x, y, w, h)`.
struct OutlineShape {
  float x = 0.0f, y = 0.0f, width = 0.0f, height = 0.0f, radius = 0.0f, stroke_width = 0.0f;
  [[nodiscard]] bool empty() const noexcept {
    return !(width > 0.0f) || !(height > 0.0f) || !(stroke_width > 0.0f);
  }
};

/// Computes the centerline stroke rect + corner radius for a CSS `outline` + `outline-offset`
/// (or outset/inset focus ring band) around border box `(x, y, w, h)` with `border_radius`.
/// Returns an empty shape when invisible, non-finite, or collapsed.
[[nodiscard]] inline OutlineShape outline_stroke_shape(float x, float y, float w, float h, float border_radius,
                                                       float outline_width, float outline_offset) noexcept {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) || !(w > 0.0f) ||
      !(h > 0.0f) || !std::isfinite(outline_width) || !(outline_width > 0.0f)) {
    return {};
  }
  const float off = std::isfinite(outline_offset) ? outline_offset : 0.0f;
  const float outset = off + outline_width;
  const float mid = off + 0.5f * outline_width;
  const float ox = x - mid;
  const float oy = y - mid;
  const float sw = w + 2.0f * mid;
  const float sh = h + 2.0f * mid;
  if (!std::isfinite(outset) || !std::isfinite(x - outset) || !std::isfinite(y - outset) ||
      !std::isfinite(w + 2.0f * outset) || !std::isfinite(h + 2.0f * outset) || !std::isfinite(mid) ||
      !std::isfinite(ox) || !std::isfinite(oy) || !std::isfinite(sw) || !std::isfinite(sh) || !(sw > 0.0f) ||
      !(sh > 0.0f)) {
    return {};
  }
  const float br = std::clamp((std::isfinite(border_radius) && border_radius > 0.0f) ? border_radius : 0.0f,
                              0.0f, 0.5f * std::min(w, h));
  const float sr = br > 0.0f ? std::clamp(br + mid, 0.0f, 0.5f * std::min(sw, sh)) : 0.0f;
  if (!std::isfinite(sr)) return {};
  return OutlineShape{ox, oy, sw, sh, sr, outline_width};
}

/// Computes the centerline stroke rect for a focus ring's offset band (when `ring.offset_width > 0`
/// and `ring.offset_color` has non-zero alpha) around `(x, y, w, h)`.
[[nodiscard]] inline OutlineShape ring_offset_band_shape(float x, float y, float w, float h,
                                                         float border_radius,
                                                         const ResolvedRing& ring) noexcept {
  if (!(ring.offset_width > 0.0f) || (ring.offset_color >> 24) == 0u) return {};
  const float offset = ring.inset ? -ring.offset_width : 0.0f;
  return outline_stroke_shape(x, y, w, h, border_radius, ring.offset_width, offset);
}

/// Computes the centerline stroke rect for a focus ring's main stroke around `(x, y, w, h)`.
[[nodiscard]] inline OutlineShape ring_stroke_shape(float x, float y, float w, float h, float border_radius,
                                                    const ResolvedRing& ring) noexcept {
  if (!ring.visible()) return {};
  const float offset = ring.inset ? -(ring.offset_width + ring.width) : ring.offset_width;
  return outline_stroke_shape(x, y, w, h, border_radius, ring.width, offset);
}

/// Computes `[Top, Right, Bottom, Left]` border widths for content-box layout inset.
[[nodiscard]] inline std::array<float, 4> resolve_border_widths(float base_width, uint8_t base_style,
                                                                std::span<const uint8_t> box_borders_bytes,
                                                                bool is_rtl) noexcept {
  const float raw = (std::isfinite(base_width) && base_width > 0.0f) ? base_width : 0.0f;
  if (!box_borders_bytes.empty()) {
    if (const auto bb = decode_box_borders(box_borders_bytes); bb.has_value()) {
      const auto r = resolve_box_borders(raw, 0u, base_style, &*bb, is_rtl);
      return {r.sides[0].width, r.sides[1].width, r.sides[2].width, r.sides[3].width};
    }
  }
  const float w = base_style == static_cast<uint8_t>(NV_BORDER_STYLE_NONE) ? 0.0f : raw;
  return {w, w, w, w};
}

}  // namespace nv::host
