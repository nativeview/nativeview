// NV host runtime: decoders (and encoders, for C++ apps / fixtures) of the core `FlatResource`
// kinds a native view host renders, word-identical to `nativeview_tables::tables::resources`:
//
//   nv.res.box_shadows     u32 count (<= 4096); per shadow 6 u32 words:
//                           f32 offset_x, offset_y, blur, spread, u32 RGBA, u32 inset (0 | 1)
//   nv.res.aria_relations  4 u32 byte lengths (controls, labelled_by, described_by, active_descendant)
//                           followed by concatenated UTF-8 bytes, zero-padded to 4 B
//
// Decoders return views into the given bytes (no allocation except the shadow list) and reject
// unaligned lengths, trailing bytes, over-limit counts, and invalid UTF-8 exactly like Rust.
#pragma once

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>
#include <string_view>
#include <utility>
#include <vector>

#include "api.h"
#include "detail/background_fill.hpp"
#include "font_variations.hpp"
#include "utf8.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kBoxShadowsKind = Key64::of("nv.res.box_shadows");
inline constexpr Key64 kAriaRelationsKind = Key64::of("nv.res.aria_relations");
inline constexpr Key64 kClipPathKind = Key64::of("nv.res.clip_path");
inline constexpr Key64 kBoxShapeKind = Key64::of("nv.res.box_shape");

namespace detail {
class ResourceCursor {
 public:
  explicit ResourceCursor(std::span<const uint8_t> b) noexcept : b_(b) {}
  [[nodiscard]] std::optional<std::span<const uint8_t>> take(size_t n) noexcept {
    if (n > b_.size() - at_) return std::nullopt;
    const auto s = b_.subspan(at_, n);
    at_ += n;
    return s;
  }
  [[nodiscard]] std::optional<uint32_t> u32() noexcept {
    const auto s = take(4u);
    return s ? std::optional<uint32_t>(nv_load_u32_le(s->data())) : std::nullopt;
  }
  [[nodiscard]] std::optional<float> f32() noexcept {
    const auto v = u32();
    return v ? std::optional<float>(std::bit_cast<float>(*v)) : std::nullopt;
  }
  [[nodiscard]] std::optional<uint32_t> count(uint32_t max) noexcept {
    const auto n = u32();
    return n && *n <= max ? n : std::nullopt;
  }
  [[nodiscard]] bool done() const noexcept { return at_ == b_.size(); }

 private:
  std::span<const uint8_t> b_;
  size_t at_ = 0u;
};

inline void put_u32(std::vector<uint8_t>& out, uint32_t v) {
  for (uint32_t s = 0; s < 32u; s += 8u) out.push_back(static_cast<uint8_t>(v >> s));
}

inline void pad4(std::vector<uint8_t>& out) {
  while ((out.size() & 3u) != 0u) out.push_back(0u);
}
}  // namespace detail

struct BoxShadow {
  float offset_x = 0.0f;
  float offset_y = 0.0f;
  float blur_radius = 0.0f;
  float spread_radius = 0.0f;
  uint32_t color = 0u;  // packed RGBA8888
  bool inset = false;
  friend bool operator==(const BoxShadow&, const BoxShadow&) noexcept = default;
};

/// CSS Backgrounds 3 `box-shadow`: the blur radius is twice the standard deviation of the
/// Gaussian that blurs the shadow's edge (`sigma = blur * kBoxShadowSigmaPerBlur`).
inline constexpr float kBoxShadowSigmaPerBlur = 0.5f;
/// How far a blur spreads a shadow's edge outwards: 3 sigma (the coverage left beyond is
/// below 0.14 %), the bound every host paints and damages.
inline constexpr float kBoxShadowExtentPerBlur = 3.0f * kBoxShadowSigmaPerBlur;
/// Bounds `decode_box_shadows` seals: an authored `blur(1e6)` or a huge offset / spread stays a
/// small finite raster and effect (Chromium caps too; sigma 128 is within Direct2D's 250).
inline constexpr float kMaxBoxShadowBlur = 256.0f;
inline constexpr float kMaxBoxShadowReach = 4096.0f;  // |offset|, |spread|

/// The shape a shadow casts, relative to its box's origin: the box (for `inset`: the padding box,
/// the hole) moved by the offset and grown by the spread (shrunk, for `inset`). Corner radii follow
/// CSS Backgrounds 3 (§ 7.2): grown by the spread, floored at 0, and when the radius is below the
/// growth the growth first scales by `1 + (r / growth - 1)^3`, so sharp corners stay sharp.
struct BoxShadowShape {
  float x = 0.0f, y = 0.0f, width = 0.0f, height = 0.0f, radius = 0.0f;
  [[nodiscard]] bool empty() const noexcept { return !(width > 0.0f) || !(height > 0.0f); }
};

/// `s`'s shape for a `width` x `height` box rounded by `radius` (clamped to half its shorter side).
[[nodiscard]] inline BoxShadowShape box_shadow_shape(const BoxShadow& s, float width, float height,
                                                     float radius) noexcept {
  const float r = std::clamp(radius, 0.0f, 0.5f * std::max(0.0f, std::min(width, height)));
  const float grow = s.inset ? -s.spread_radius : s.spread_radius;
  float corner_grow = grow;
  if (grow > 0.0f && r < grow) {
    const float t = r / grow - 1.0f;
    corner_grow *= 1.0f + t * t * t;
  }
  return {s.offset_x - grow, s.offset_y - grow, width + 2.0f * grow, height + 2.0f * grow,
          std::max(0.0f, r + corner_grow)};
}

[[nodiscard]] inline std::optional<std::vector<BoxShadow>> decode_box_shadows(std::span<const uint8_t> bytes) {
  if ((bytes.size() & 3u) != 0u) return std::nullopt;
  detail::ResourceCursor r(bytes);
  const auto n = r.count(4096u);
  if (!n) return std::nullopt;
  std::vector<BoxShadow> out;
  out.reserve(std::min<uint32_t>(*n, 16u));
  for (uint32_t i = 0u; i < *n; ++i) {
    const auto x = r.f32(), y = r.f32(), blur = r.f32(), spread = r.f32();
    const auto color = r.u32();
    const auto inset = r.u32();
    if (!x || !y || !blur || !spread || !color || !inset || *inset > 1u) return std::nullopt;
    // Sealed like `read_node` floats: NaN / Inf never reach a painter (an infinite D2D geometry
    // fails the whole frame); blur is a bounded non-negative extent, offset / spread bounded.
    const auto reach = [](float v) {
      return std::isfinite(v) ? std::clamp(v, -kMaxBoxShadowReach, kMaxBoxShadowReach) : 0.0f;
    };
    const float b = std::isfinite(*blur) ? std::clamp(*blur, 0.0f, kMaxBoxShadowBlur) : 0.0f;
    out.push_back(BoxShadow{reach(*x), reach(*y), b, reach(*spread), *color, *inset == 1u});
  }
  if (!r.done()) return std::nullopt;
  return out;
}

[[nodiscard]] inline std::vector<uint8_t> encode_box_shadows(std::span<const BoxShadow> shadows) {
  std::vector<uint8_t> out;
  detail::put_u32(out, static_cast<uint32_t>(shadows.size()));
  for (const BoxShadow& s : shadows) {
    for (const float f : {s.offset_x, s.offset_y, s.blur_radius, s.spread_radius}) {
      detail::put_u32(out, std::bit_cast<uint32_t>(f));
    }
    detail::put_u32(out, s.color);
    detail::put_u32(out, s.inset ? 1u : 0u);
  }
  return out;
}

/// Decoded `AriaRelations` (`nv.res.aria_relations`): views into the resource payload bytes.
/// Each field is a space-separated list of target `debug_id.id` tokens (or a single id for
/// `active_descendant`), matching ARIA IDREF(S) semantics and `nativeview_tables::AriaRelations`.
struct AriaRelations {
  std::string_view controls;
  std::string_view labelled_by;
  std::string_view described_by;
  std::string_view active_descendant;

  [[nodiscard]] constexpr bool empty() const noexcept {
    return controls.empty() && labelled_by.empty() && described_by.empty() && active_descendant.empty();
  }
  friend bool operator==(const AriaRelations&, const AriaRelations&) noexcept = default;
};

[[nodiscard]] inline std::optional<AriaRelations> decode_aria_relations(std::span<const uint8_t> bytes) noexcept {
  constexpr uint32_t kMaxString = 256u * 1024u;
  if ((bytes.size() & 3u) != 0u) return std::nullopt;
  detail::ResourceCursor r(bytes);
  const auto n_controls = r.count(kMaxString);
  const auto n_labelled = r.count(kMaxString);
  const auto n_described = r.count(kMaxString);
  const auto n_active = r.count(kMaxString);
  if (!n_controls || !n_labelled || !n_described || !n_active) return std::nullopt;
  const size_t total = static_cast<size_t>(*n_controls) + static_cast<size_t>(*n_labelled) +
                       static_cast<size_t>(*n_described) + static_cast<size_t>(*n_active);
  const size_t padded = (total + 3u) & ~size_t{3u};
  const auto raw = r.take(padded);
  if (!raw || !r.done()) return std::nullopt;
  for (const uint8_t pad : raw->subspan(total)) {
    if (pad != 0u) return std::nullopt;
  }
  size_t off = 0u;
  const auto slice = [&](uint32_t len, std::string_view& out) noexcept -> bool {
    const std::span<const uint8_t> s = raw->subspan(off, len);
    off += len;
    if (!s.empty() && nv_utf8_valid(s.data(), s.size()) == 0) return false;
    out = std::string_view(reinterpret_cast<const char*>(s.data()), s.size());
    return true;
  };
  AriaRelations rel;
  if (!slice(*n_controls, rel.controls) || !slice(*n_labelled, rel.labelled_by) ||
      !slice(*n_described, rel.described_by) || !slice(*n_active, rel.active_descendant)) {
    return std::nullopt;
  }
  return rel;
}

[[nodiscard]] inline std::vector<uint8_t> encode_aria_relations(const AriaRelations& rel) {
  std::vector<uint8_t> out;
  detail::put_u32(out, static_cast<uint32_t>(rel.controls.size()));
  detail::put_u32(out, static_cast<uint32_t>(rel.labelled_by.size()));
  detail::put_u32(out, static_cast<uint32_t>(rel.described_by.size()));
  detail::put_u32(out, static_cast<uint32_t>(rel.active_descendant.size()));
  for (const std::string_view s : {rel.controls, rel.labelled_by, rel.described_by, rel.active_descendant}) {
    out.insert(out.end(), s.begin(), s.end());
  }
  detail::pad4(out);
  return out;
}

/// Decoded `nv.res.clip_path` matching `nativeview_tables::ClipShape` wire encoding.
struct ClipShape {
  enum class Kind : uint8_t { None = 0u, Inset = 1u, Circle = 2u, Ellipse = 3u, Polygon = 4u };
  Kind kind = Kind::None;
  float a = 0.0f, b = 0.0f, c = 0.0f, d = 0.0f, radius = 0.0f;  // Inset(t,r,b,l,rad) | Circle(cx,cy,r) | Ellipse(cx,cy,rx,ry)
  std::vector<std::pair<float, float>> points;
  [[nodiscard]] bool active() const noexcept { return kind != Kind::None; }
  friend bool operator==(const ClipShape&, const ClipShape&) noexcept = default;
};

[[nodiscard]] inline std::optional<ClipShape> decode_clip_path(std::span<const uint8_t> bytes) {
  if ((bytes.size() & 3u) != 0u) return std::nullopt;
  detail::ResourceCursor r(bytes);
  const auto tag = r.u32();
  if (!tag) return std::nullopt;
  ClipShape out;
  switch (*tag) {
    case 0u:
      return r.done() ? std::optional<ClipShape>(std::move(out)) : std::nullopt;
    case 1u: {
      const auto t = r.f32(), ri = r.f32(), b = r.f32(), l = r.f32(), rad = r.f32();
      if (!t || !ri || !b || !l || !rad || !r.done()) return std::nullopt;
      if (!std::isfinite(*t) || !std::isfinite(*ri) || !std::isfinite(*b) || !std::isfinite(*l) ||
          !std::isfinite(*rad) || *rad < 0.0f) return std::nullopt;
      out.kind = ClipShape::Kind::Inset;
      out.a = *t; out.b = *ri; out.c = *b; out.d = *l; out.radius = *rad;
      return out;
    }
    case 2u: {
      const auto cx = r.f32(), cy = r.f32(), rad = r.f32();
      if (!cx || !cy || !rad || !r.done()) return std::nullopt;
      if (!std::isfinite(*cx) || !std::isfinite(*cy) || !std::isfinite(*rad) || *rad < 0.0f) return std::nullopt;
      out.kind = ClipShape::Kind::Circle;
      out.a = *cx; out.b = *cy; out.c = *rad;
      return out;
    }
    case 3u: {
      const auto cx = r.f32(), cy = r.f32(), rx = r.f32(), ry = r.f32();
      if (!cx || !cy || !rx || !ry || !r.done()) return std::nullopt;
      if (!std::isfinite(*cx) || !std::isfinite(*cy) || !std::isfinite(*rx) || !std::isfinite(*ry) ||
          *rx < 0.0f || *ry < 0.0f) return std::nullopt;
      out.kind = ClipShape::Kind::Ellipse;
      out.a = *cx; out.b = *cy; out.c = *rx; out.d = *ry;
      return out;
    }
    case 4u: {
      const auto n = r.count(4096u);
      if (!n) return std::nullopt;
      out.kind = ClipShape::Kind::Polygon;
      out.points.reserve(std::min<uint32_t>(*n, 32u));
      for (uint32_t i = 0u; i < *n; ++i) {
        const auto x = r.f32(), y = r.f32();
        if (!x || !y || !std::isfinite(*x) || !std::isfinite(*y)) return std::nullopt;
        out.points.emplace_back(*x, *y);
      }
      return r.done() ? std::optional<ClipShape>(std::move(out)) : std::nullopt;
    }
    default: return std::nullopt;
  }
}

[[nodiscard]] inline std::vector<uint8_t> encode_clip_path(const ClipShape& s) {
  std::vector<uint8_t> out;
  auto put_f = [&](float f) { detail::put_u32(out, std::bit_cast<uint32_t>(f)); };
  detail::put_u32(out, static_cast<uint32_t>(s.kind));
  switch (s.kind) {
    case ClipShape::Kind::None: break;
    case ClipShape::Kind::Inset: put_f(s.a); put_f(s.b); put_f(s.c); put_f(s.d); put_f(s.radius); break;
    case ClipShape::Kind::Circle: put_f(s.a); put_f(s.b); put_f(s.c); break;
    case ClipShape::Kind::Ellipse: put_f(s.a); put_f(s.b); put_f(s.c); put_f(s.d); break;
    case ClipShape::Kind::Polygon:
      detail::put_u32(out, static_cast<uint32_t>(s.points.size()));
      for (const auto& [x, y] : s.points) { put_f(x); put_f(y); }
      break;
  }
  return out;
}

/// Resolves CSS Shapes normalized circle radius against `hypot(w, h) / sqrt(2)`.
[[nodiscard]] inline float resolve_circle_radius_px(float radius_norm, float w, float h) noexcept {
  if (!std::isfinite(radius_norm) || !std::isfinite(w) || !std::isfinite(h) || radius_norm <= 0.0f) return 0.0f;
  return radius_norm * std::hypot(std::max(0.0f, w), std::max(0.0f, h)) * 0.7071067811865475244f;
}

/// Resolved non-empty inset rectangle in local logical pixels for `ClipShape::Kind::Inset`.
struct ResolvedInsetRect {
  float x = 0.0f, y = 0.0f, w = 0.0f, h = 0.0f, radius = 0.0f;
};

/// Resolves a `ClipShape::Kind::Inset` inside box `(w, h)`, returning `std::nullopt` when empty.
[[nodiscard]] inline std::optional<ResolvedInsetRect> resolve_inset_rect(const ClipShape& s, float w, float h) noexcept {
  if (s.kind != ClipShape::Kind::Inset || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return std::nullopt;
  }
  const float iw = w - s.d - s.b;
  const float ih = h - s.a - s.c;
  if (!std::isfinite(iw) || !std::isfinite(ih) || iw <= 0.0f || ih <= 0.0f) return std::nullopt;
  const float rad = (std::isfinite(s.radius) && s.radius > 0.0f) ? std::min(s.radius, std::min(iw * 0.5f, ih * 0.5f)) : 0.0f;
  return ResolvedInsetRect{s.d, s.a, iw, ih, rad};
}

/// Point-in-rounded-rect test matching `nativeview_tables::rrect_contains_point`.
[[nodiscard]] inline bool rrect_contains_point(float px, float py, float x0, float y0, float x1, float y1,
                                               float radius) noexcept {
  if (!std::isfinite(px) || !std::isfinite(py) || x1 <= x0 || y1 <= y0) return false;
  if (px < x0 || px > x1 || py < y0 || py > y1) return false;
  if (!std::isfinite(radius) || radius <= 0.0f) return true;
  const float r = std::min(radius, std::min((x1 - x0) * 0.5f, (y1 - y0) * 0.5f));
  const float dx = px < x0 + r ? (x0 + r) - px : (px > x1 - r ? px - (x1 - r) : 0.0f);
  const float dy = py < y0 + r ? (y0 + r) - py : (py > y1 - r ? py - (y1 - r) : 0.0f);
  return dx * dx + dy * dy <= r * r;
}

/// Point-in-`ClipShape` test matching `nativeview_tables::ClipShape::contains_point` (EvenOdd polygon).
[[nodiscard]] inline bool clip_shape_contains_point(const ClipShape& s, float x, float y, float w, float h) noexcept {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) {
    return false;
  }
  switch (s.kind) {
    case ClipShape::Kind::None: return true;
    case ClipShape::Kind::Inset: {
      const auto ir = resolve_inset_rect(s, w, h);
      return ir.has_value() && rrect_contains_point(x, y, ir->x, ir->y, ir->x + ir->w, ir->y + ir->h, ir->radius);
    }
    case ClipShape::Kind::Circle: {
      const float r = resolve_circle_radius_px(s.c, w, h);
      if (r <= 0.0f) return false;
      const float dx = x - s.a * w, dy = y - s.b * h;
      return dx * dx + dy * dy <= r * r;
    }
    case ClipShape::Kind::Ellipse: {
      const float rx = s.c * w, ry = s.d * h;
      if (rx <= 0.0f || ry <= 0.0f) return false;
      const float nx = (x - s.a * w) / rx, ny = (y - s.b * h) / ry;
      return nx * nx + ny * ny <= 1.0f;
    }
    case ClipShape::Kind::Polygon: {
      const size_t n = s.points.size();
      if (n < 3u) return false;
      bool inside = false;
      for (size_t i = 0u, j = n - 1u; i < n; j = i++) {
        const float xi = s.points[i].first * w, yi = s.points[i].second * h;
        const float xj = s.points[j].first * w, yj = s.points[j].second * h;
        if (((yi > y) != (yj > y)) && (x < xi + (y - yi) * (xj - xi) / (yj - yi))) inside = !inside;
      }
      return inside;
    }
  }
  return false;
}

/// Single-axis scroll fading-edge extents `(start_px, end_px)` matching `nativeview_tables::compute_fading_edge_extents`.
[[nodiscard]] inline std::pair<float, float> compute_fading_edge_extents(
    float scroll_offset, float content_extent, float viewport_extent, float fading_edge_length) noexcept {
  if (!std::isfinite(scroll_offset) || !std::isfinite(content_extent) || !std::isfinite(viewport_extent) ||
      !std::isfinite(fading_edge_length) || viewport_extent <= 0.0f || fading_edge_length <= 0.0f) {
    return {0.0f, 0.0f};
  }
  const float max_scroll = content_extent - viewport_extent;
  if (max_scroll <= 0.5f) return {0.0f, 0.0f};
  const float clamped = std::clamp(scroll_offset, 0.0f, max_scroll);
  const float cap = std::min(fading_edge_length, viewport_extent * 0.5f);
  return {std::min(clamped, cap), std::min(max_scroll - clamped, cap)};
}

struct FadingEdgeStops {
  std::array<float, 4> positions{};
  std::array<float, 4> alphas{};
};

/// Normalized 4-stop alpha mask matching `nativeview_tables::fading_edge_mask_stops`.
[[nodiscard]] inline std::optional<FadingEdgeStops> fading_edge_mask_stops(
    float start_px, float end_px, float viewport_extent) noexcept {
  if (!std::isfinite(viewport_extent) || viewport_extent <= 0.0f) return std::nullopt;
  const float s = (std::isfinite(start_px) && start_px > 0.0f) ? std::clamp(start_px / viewport_extent, 0.0f, 0.5f) : 0.0f;
  const float e = (std::isfinite(end_px) && end_px > 0.0f) ? std::clamp(end_px / viewport_extent, 0.0f, 0.5f) : 0.0f;
  if (s <= 0.0f && e <= 0.0f) return std::nullopt;
  return FadingEdgeStops{{0.0f, s, 1.0f - e, 1.0f}, {s > 0.0f ? 0.0f : 1.0f, 1.0f, 1.0f, e > 0.0f ? 0.0f : 1.0f}};
}

/// Combined two-axis scroll fading-edge stop masks.
struct ScrollFadingStops {
  std::optional<FadingEdgeStops> x;
  std::optional<FadingEdgeStops> y;
  [[nodiscard]] bool active() const noexcept { return x.has_value() || y.has_value(); }
};

/// Resolves horizontal and vertical scroll fading-edge masks in one call across all C++ backends.
[[nodiscard]] inline ScrollFadingStops resolve_scroll_fading_stops(
    float scroll_x, float scroll_y, float content_w, float content_h, float viewport_w, float viewport_h,
    float fading_edge_length, bool allow_x, bool allow_y) noexcept {
  ScrollFadingStops out;
  if (!std::isfinite(fading_edge_length) || fading_edge_length <= 0.0f) return out;
  if (allow_x && viewport_w > 0.0f) {
    const auto [ls, rs] = compute_fading_edge_extents(scroll_x, content_w, viewport_w, fading_edge_length);
    out.x = fading_edge_mask_stops(ls, rs, viewport_w);
  }
  if (allow_y && viewport_h > 0.0f) {
    const auto [ts, bs] = compute_fading_edge_extents(scroll_y, content_h, viewport_h, fading_edge_length);
    out.y = fading_edge_mask_stops(ts, bs, viewport_h);
  }
  return out;
}

/// G2 continuous corner geometry matching `nativeview_tables::ContinuousCornerParams` (`kCACornerCurveContinuous`).
struct ContinuousCornerParams {
  static constexpr float kExtension = 1.528665f;
  static constexpr float kMaxClothoidRad = 27.0f * 3.14159265358979323846f / 180.0f;
  float p = 0.0f, c1a_x = 0.0f, c1b_x = 0.0f;
  float p1x = 0.0f, p1y = 0.0f, c2ax = 0.0f, c2ay = 0.0f, c2bx = 0.0f, c2by = 0.0f, p2x = 0.0f, p2y = 0.0f;
  bool is_circular = false;

  [[nodiscard]] static std::optional<ContinuousCornerParams> compute(float w, float h, float radius) noexcept {
    if (!std::isfinite(w) || !std::isfinite(h) || !std::isfinite(radius) || w <= 0.0f || h <= 0.0f) return std::nullopt;
    const float max_p = std::min(w * 0.5f, h * 0.5f);
    const float r = std::clamp(radius, 0.0f, max_p);
    if (r <= 0.0f) return std::nullopt;
    const float s = std::clamp((max_p / r - 1.0f) / (kExtension - 1.0f), 0.0f, 1.0f);
    if (s <= 1e-4f) {
      const float k = r * 0.5522848f;
      return ContinuousCornerParams{r, r, r, r, 0.0f, r - k, 0.0f, 0.0f, r - k, 0.0f, r, true};
    }
    const float alpha = s * kMaxClothoidRad;
    const float sin_a = std::sin(alpha), cos_a = std::cos(alpha);
    const float u1x = 1.0f - sin_a, u1y = 1.0f - cos_a;
    const float d = std::tan(alpha * 0.5f);
    const float xb = u1x + d * cos_a;
    const float xa = xb + 1.5f * d * d / sin_a;
    const float p_unit = 1.0f + (kExtension - 1.0f) * s;
    const float delta = 1.5707963267948966f - 2.0f * alpha;
    const float arc_k = (4.0f / 3.0f) * std::tan(delta * 0.25f);
    const float c2ax = (u1x - arc_k * cos_a) * r, c2ay = (u1y + arc_k * sin_a) * r;
    return ContinuousCornerParams{p_unit * r, xa * r, xb * r, u1x * r, u1y * r, c2ax, c2ay, c2ay, c2ax, u1y * r, u1x * r, false};
  }
};

/// Emits a closed clockwise G2 continuous rounded-rectangle contour (zero allocations).
template <class MoveFn, class LineFn, class CubicFn, class CloseFn>
inline void emit_continuous_rrect(float x, float y, float w, float h, float radius,
                                  MoveFn&& move_to, LineFn&& line_to, CubicFn&& cubic_to, CloseFn&& close_path) {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) return;
  const auto opt = ContinuousCornerParams::compute(w, h, radius);
  if (!opt) {
    move_to(x, y); line_to(x + w, y); line_to(x + w, y + h); line_to(x, y + h); close_path();
    return;
  }
  const ContinuousCornerParams& c = *opt;
  const float l = x, t = y, r = x + w, b = y + h;
  auto corner = [&](auto&& map) {
    if (c.is_circular) {
      const auto [c1x, c1y] = map(c.c2ax, c.c2ay);
      const auto [c2x, c2y] = map(c.c2bx, c.c2by);
      const auto [ex, ey] = map(c.p2x, c.p2y);
      cubic_to(c1x, c1y, c2x, c2y, ex, ey);
    } else {
      const auto [a1x, a1y] = map(c.c1a_x, 0.0f); const auto [a2x, a2y] = map(c.c1b_x, 0.0f); const auto [p1x, p1y] = map(c.p1x, c.p1y);
      cubic_to(a1x, a1y, a2x, a2y, p1x, p1y);
      const auto [b1x, b1y] = map(c.c2ax, c.c2ay); const auto [b2x, b2y] = map(c.c2bx, c.c2by); const auto [p2x, p2y] = map(c.p2x, c.p2y);
      cubic_to(b1x, b1y, b2x, b2y, p2x, p2y);
      const auto [d1x, d1y] = map(0.0f, c.c1b_x); const auto [d2x, d2y] = map(0.0f, c.c1a_x); const auto [p3x, p3y] = map(0.0f, c.p);
      cubic_to(d1x, d1y, d2x, d2y, p3x, p3y);
    }
  };
  move_to(l + c.p, t);
  line_to(r - c.p, t); corner([&](float u, float v) { return std::pair{r - u, t + v}; });
  line_to(r, b - c.p); corner([&](float u, float v) { return std::pair{r - v, b - u}; });
  line_to(l + c.p, b); corner([&](float u, float v) { return std::pair{l + u, b - v}; });
  line_to(l, t + c.p); corner([&](float u, float v) { return std::pair{l + v, t + u}; });
  close_path();
}

}  // namespace nv::host
