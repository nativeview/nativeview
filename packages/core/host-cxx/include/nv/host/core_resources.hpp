// NV host runtime: decoders (and encoders, for C++ apps / fixtures) of the core `FlatResource`
// kinds a native view host renders, word-identical to `nativeview_tables::tables::resources`:
//
//   nv.res.aria_relations  4 u32 byte lengths (controls, labelled_by, described_by, active_descendant)
//                           followed by concatenated UTF-8 bytes, zero-padded to 4 B
//
// (`nv.res.box_shadows` is read by the generated `nv_box_shadows.generated.hpp`.)
//
// Decoders return views into the given bytes and reject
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

#include "../generated/nv_box_shadows.generated.hpp"
#include "api.h"
#include "box_shape.hpp"
#include "le_bytes.hpp"
#include "detail/background_fill.hpp"
#include "font_settings.hpp"
#include "text_res.hpp"
#include "utf8.h"
#include "xxh64.hpp"

namespace nv::host {

inline constexpr Key64 kAriaRelationsKind = Key64::of("nv.res.aria_relations");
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

inline void pad4(std::vector<uint8_t>& out) {
  while ((out.size() & 3u) != 0u) out.push_back(0u);
}
}  // namespace detail

/// CSS Backgrounds 3 `box-shadow`: the blur radius is twice the standard deviation of the
/// Gaussian that blurs the shadow's edge (`sigma = blur * kBoxShadowSigmaPerBlur`).
inline constexpr float kBoxShadowSigmaPerBlur = 0.5f;
/// How far a blur spreads a shadow's edge outwards: 3 sigma (the coverage left beyond is
/// below 0.14 %), the bound every host paints and damages.
inline constexpr float kBoxShadowExtentPerBlur = 3.0f * kBoxShadowSigmaPerBlur;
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

/// Makes `shadows` the list in `bytes` (empty when there is none or it is malformed) and returns
/// whether it changed. For hosts that keep a node's shadows across frames.
inline bool assign_box_shadows(std::vector<BoxShadow>& shadows, std::span<const uint8_t> bytes) {
  const BoxShadowsView next = decode_box_shadows(bytes).value_or(BoxShadowsView{});
  bool changed = shadows.size() != next.shadow_count;
  shadows.resize(next.shadow_count);
  for (uint32_t i = 0u; i < next.shadow_count; ++i) {
    const BoxShadow shadow = next.shadow(i);
    changed |= !(shadows[i] == shadow);
    shadows[i] = shadow;
  }
  return changed;
}

/// Decoded `AriaRelations` (`nv.res.aria_relations`): views into the resource payload bytes.
/// Each field is a space-separated list of target `debug_id.id` tokens (or a single id for
/// `active_descendant`), matching ARIA IDREF(S) semantics and `nativeview_tables::AriaRelations`.
struct AriaRelations {
  std::string_view controls;
  std::string_view labelled_by;
  std::string_view described_by;
  std::string_view active_descendant;
  std::string_view owns = {};

  [[nodiscard]] constexpr bool empty() const noexcept {
    return controls.empty() && labelled_by.empty() && described_by.empty() && active_descendant.empty() &&
           owns.empty();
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
  const auto n_owns = r.count(kMaxString);
  if (!n_controls || !n_labelled || !n_described || !n_active || !n_owns) return std::nullopt;
  const size_t total = static_cast<size_t>(*n_controls) + static_cast<size_t>(*n_labelled) +
                       static_cast<size_t>(*n_described) + static_cast<size_t>(*n_active) +
                       static_cast<size_t>(*n_owns);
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
      !slice(*n_described, rel.described_by) || !slice(*n_active, rel.active_descendant) ||
      !slice(*n_owns, rel.owns)) {
    return std::nullopt;
  }
  return rel;
}

[[nodiscard]] inline std::vector<uint8_t> encode_aria_relations(const AriaRelations& rel) {
  std::vector<uint8_t> out;
  append_u32_le(out, static_cast<uint32_t>(rel.controls.size()));
  append_u32_le(out, static_cast<uint32_t>(rel.labelled_by.size()));
  append_u32_le(out, static_cast<uint32_t>(rel.described_by.size()));
  append_u32_le(out, static_cast<uint32_t>(rel.active_descendant.size()));
  append_u32_le(out, static_cast<uint32_t>(rel.owns.size()));
  for (const std::string_view s :
       {rel.controls, rel.labelled_by, rel.described_by, rel.active_descendant, rel.owns}) {
    out.insert(out.end(), s.begin(), s.end());
  }
  detail::pad4(out);
  return out;
}

/// Direction-aware single-axis scroll fading-edge extents `(left_or_top_px, right_or_bottom_px)`
/// matching `nativeview_tables::compute_fading_edge_extents_rtl`.
/// Under `is_rtl == true` (horizontal RTL scrollports where `scroll_offset ∈ [-max_scroll, 0.0]`):
/// - `scroll_offset == 0.0` sits at the right (start) edge -> `right_fade = 0.0`, `left_fade > 0`.
/// - `scroll_offset == -max_scroll` sits at the left (end) edge -> `left_fade = 0.0`, `right_fade > 0`.
[[nodiscard]] inline std::pair<float, float> compute_fading_edge_extents_rtl(
    float scroll_offset, float content_extent, float viewport_extent, float fading_edge_length,
    bool is_rtl) noexcept {
  if (!std::isfinite(scroll_offset) || !std::isfinite(content_extent) || !std::isfinite(viewport_extent) ||
      !std::isfinite(fading_edge_length) || viewport_extent <= 0.0f || fading_edge_length <= 0.0f) {
    return {0.0f, 0.0f};
  }
  const float max_scroll = content_extent - viewport_extent;
  if (max_scroll <= 0.5f) return {0.0f, 0.0f};
  const float cap = std::min(fading_edge_length, viewport_extent * 0.5f);
  if (is_rtl) {
    const float clamped = std::clamp(scroll_offset, -max_scroll, 0.0f);
    return {std::min(max_scroll + clamped, cap), std::min(-clamped, cap)};
  }
  const float clamped = std::clamp(scroll_offset, 0.0f, max_scroll);
  return {std::min(clamped, cap), std::min(max_scroll - clamped, cap)};
}

/// Single-axis scroll fading-edge extents `(start_px, end_px)` matching `nativeview_tables::compute_fading_edge_extents`.
[[nodiscard]] inline std::pair<float, float> compute_fading_edge_extents(
    float scroll_offset, float content_extent, float viewport_extent, float fading_edge_length) noexcept {
  return compute_fading_edge_extents_rtl(scroll_offset, content_extent, viewport_extent, fading_edge_length, false);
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

/// Direction-aware `resolve_scroll_fading_stops`: under `is_rtl == true`, `scroll_x` uses core RTL
/// coordinates (`[-max_x, 0.0]`) while vertical `scroll_y` stays `[0.0, max_y]`.
[[nodiscard]] inline ScrollFadingStops resolve_scroll_fading_stops_rtl(
    float scroll_x, float scroll_y, float content_w, float content_h, float viewport_w, float viewport_h,
    float fading_edge_length, bool allow_x, bool allow_y, bool is_rtl) noexcept {
  ScrollFadingStops out;
  if (!std::isfinite(fading_edge_length) || fading_edge_length <= 0.0f) return out;
  if (allow_x && viewport_w > 0.0f) {
    const auto [ls, rs] = compute_fading_edge_extents_rtl(scroll_x, content_w, viewport_w, fading_edge_length, is_rtl);
    out.x = fading_edge_mask_stops(ls, rs, viewport_w);
  }
  if (allow_y && viewport_h > 0.0f) {
    const auto [ts, bs] = compute_fading_edge_extents(scroll_y, content_h, viewport_h, fading_edge_length);
    out.y = fading_edge_mask_stops(ts, bs, viewport_h);
  }
  return out;
}

/// Resolves horizontal and vertical scroll fading-edge masks in one call across all C++ backends.
[[nodiscard]] inline ScrollFadingStops resolve_scroll_fading_stops(
    float scroll_x, float scroll_y, float content_w, float content_h, float viewport_w, float viewport_h,
    float fading_edge_length, bool allow_x, bool allow_y) noexcept {
  return resolve_scroll_fading_stops_rtl(scroll_x, scroll_y, content_w, content_h, viewport_w, viewport_h,
                                         fading_edge_length, allow_x, allow_y, false);
}

/// Fixed byte length of a flat `nv.res.box_shape` `BoxShape::Rect` payload (`1` tag + `4 × 4` corner words).
inline constexpr size_t kContinuousRRectBoxShapeBytes = 68u;

/// Encodes a flat `nv.res.box_shape` `BoxShape::Rect` with four uniform `CornerKind::Squircle`
/// corners of logical radius `radius` into a stack-allocated 68-byte array (zero heap allocations).
[[nodiscard]] inline std::array<uint8_t, kContinuousRRectBoxShapeBytes> encode_continuous_rrect_box_shape(
    float radius) noexcept {
  std::array<uint8_t, kContinuousRRectBoxShapeBytes> out{};
  const auto put_u32 = [&](size_t off, uint32_t w) noexcept {
    out[off + 0u] = static_cast<uint8_t>(w & 0xFFu);
    out[off + 1u] = static_cast<uint8_t>((w >> 8u) & 0xFFu);
    out[off + 2u] = static_cast<uint8_t>((w >> 16u) & 0xFFu);
    out[off + 3u] = static_cast<uint8_t>((w >> 24u) & 0xFFu);
  };
  const float r = (std::isfinite(radius) && radius > 0.0f) ? radius : 0.0f;
  const uint32_t r_bits = std::bit_cast<uint32_t>(r);
  put_u32(0u, 1u);  // TAG_RECT = 1
  for (size_t i = 0u; i < 4u; ++i) {
    const size_t base = (1u + i * 4u) * 4u;
    // (pct = 0.0f, px = r, CornerKindTag::Squircle = 1, param = 0.0f)
    put_u32(base + 4u, r_bits);
    put_u32(base + 8u, 1u);
  }
  return out;
}

/// Clamps `radius` to `[0, 0.5 * min(w, h)]` (handling huge / non-finite radii before encoding).
[[nodiscard]] inline float clamp_continuous_rrect_radius(float w, float h, float radius) noexcept {
  const float max_r = 0.5f * std::min(w, h);
  if (std::isnan(radius) || radius <= 0.0f) return 0.0f;
  return std::min(radius, max_r);
}

/// Emits a closed clockwise G2 continuous rounded-rectangle contour via single-sourced
/// `nv_box_shape_resolve` (zero heap allocations).
template <class MoveFn, class LineFn, class CubicFn, class CloseFn>
inline void emit_continuous_rrect(float x, float y, float w, float h, float radius,
                                  MoveFn&& move_to, LineFn&& line_to, CubicFn&& cubic_to, CloseFn&& close_path) {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) || w <= 0.0f || h <= 0.0f) return;
  const float r = clamp_continuous_rrect_radius(w, h, radius);
  if (r <= 0.0f) {
    move_to(x, y); line_to(x + w, y); line_to(x + w, y + h); line_to(x, y + h); close_path();
    return;
  }
  alignas(4) const auto shape = encode_continuous_rrect_box_shape(r);
  (void)resolve_box_shape(shape, x, y, w, h, 0.0f, [&](uint8_t verb, const float* c) {
    switch (verb) {
      case NV_PATH_VERB_MOVE_TO: move_to(c[0], c[1]); break;
      case NV_PATH_VERB_LINE_TO: line_to(c[0], c[1]); break;
      case NV_PATH_VERB_CUBIC_TO: cubic_to(c[0], c[1], c[2], c[3], c[4], c[5]); break;
      case NV_PATH_VERB_CLOSE: close_path(); break;
      default: break;
    }
  });
}

/// Evaluates whether point `(px, py)` lies inside a continuous rounded rectangle at `(x, y, w, h)`
/// with uniform corner `radius` via single-sourced `nv_box_shape_contains_point`.
[[nodiscard]] inline bool continuous_rrect_contains_point(float x, float y, float w, float h, float radius,
                                                          float px, float py) noexcept {
  if (!std::isfinite(x) || !std::isfinite(y) || !std::isfinite(w) || !std::isfinite(h) ||
      !std::isfinite(px) || !std::isfinite(py) || w <= 0.0f || h <= 0.0f) {
    return false;
  }
  if (px < x || px > x + w || py < y || py > y + h) return false;
  const float r = clamp_continuous_rrect_radius(w, h, radius);
  if (r <= 0.0f) return true;
  alignas(4) const auto shape = encode_continuous_rrect_box_shape(r);
  return box_shape_contains_point(shape, px - x, py - y, w, h);
}

}  // namespace nv::host
