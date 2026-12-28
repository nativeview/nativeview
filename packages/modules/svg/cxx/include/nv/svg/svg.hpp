// `nv.svg` for C++ view hosts: the generated table binding, the `nv.res.svg_picture` kind, and
// one driver that replays a picture onto a host's native vector path API (CoreGraphics, cairo,
// Qt, Direct2D). It mirrors `nativeview_svg::view_box_transform` and `nativeview_svg::Paint::resolve` exactly,
// so every host paints the same picture the same way.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>
#include <optional>
#include <span>

#include <nv/host/bound_table.hpp>
#include <nv/host/xxh64.hpp>
#include <nv/svg/nv_svg_picture.generated.hpp>

#include "nv_svg_tables.generated.h"

namespace nv::svg {

namespace picture = generated::svg_picture;
using SvgColor = picture::ColorRgba;

/// `<SvgPicture as FlatResource>::KIND`.
inline constexpr host::Key64 kSvgPictureKind = host::Key64::of("nv.res.svg_picture");
static_assert(kSvgPictureKind.value == picture::kKind);

/// Fixed upper bounds matching `packages/modules/svg/src/desc.rs` (zero heap allocation).
inline constexpr uint8_t kMaxGradientStops = 64u;
inline constexpr uint8_t kMaxDashIntervals = 32u;
inline constexpr uint8_t kMaxScopeDepth = 32u;
inline constexpr uint32_t kGradientSlotFill = 0u;
inline constexpr uint32_t kGradientSlotStroke = 1u;

/// `PaintPath.flags` bits single-sourced from `SVG_PICTURE_CODEC_DESC` (`nv_svg_picture.generated.hpp`).
inline constexpr uint32_t kPaintFill = picture::kPaintFill;
inline constexpr uint32_t kPaintStroke = picture::kPaintStroke;
inline constexpr uint32_t kPaintEvenOdd = picture::kPaintEvenOdd;
inline constexpr uint32_t kPaintFillCurrentColor = picture::kPaintFillCurrentColor;
inline constexpr uint32_t kPaintStrokeCurrentColor = picture::kPaintStrokeCurrentColor;
inline constexpr uint32_t kPaintStrokeCapButt = picture::kPaintStrokeCapButt;
inline constexpr uint32_t kPaintStrokeCapSquare = picture::kPaintStrokeCapSquare;
inline constexpr uint32_t kPaintStrokeJoinMiter = picture::kPaintStrokeJoinMiter;
inline constexpr uint32_t kPaintStrokeJoinBevel = picture::kPaintStrokeJoinBevel;
inline constexpr uint32_t kPaintFillGradient = picture::kPaintFillGradient;
inline constexpr uint32_t kPaintStrokeGradient = picture::kPaintStrokeGradient;
inline constexpr uint32_t kAllPaintFlags = picture::kAllPaintFlags;
inline constexpr uint32_t kPaintCurrentColorMask = kPaintFillCurrentColor | kPaintStrokeCurrentColor;

enum class StrokeCap : uint8_t { Round = 0, Butt = 1, Square = 2 };
enum class StrokeJoin : uint8_t { Round = 0, Miter = 1, Bevel = 2 };
enum class SpreadMethod : uint8_t { Pad = 0, Reflect = 1, Repeat = 2 };
enum class GradientKind : uint8_t { Linear = 0, Radial = 1 };

[[nodiscard]] constexpr StrokeCap decode_stroke_cap(uint32_t flags) noexcept {
  if ((flags & kPaintStrokeCapButt) != 0u) return StrokeCap::Butt;
  if ((flags & kPaintStrokeCapSquare) != 0u) return StrokeCap::Square;
  return StrokeCap::Round;
}

[[nodiscard]] constexpr StrokeJoin decode_stroke_join(uint32_t flags) noexcept {
  if ((flags & kPaintStrokeJoinMiter) != 0u) return StrokeJoin::Miter;
  if ((flags & kPaintStrokeJoinBevel) != 0u) return StrokeJoin::Bevel;
  return StrokeJoin::Round;
}

[[nodiscard]] constexpr SpreadMethod decode_spread_method(uint32_t v) noexcept {
  if (v == 1u) return SpreadMethod::Reflect;
  if (v == 2u) return SpreadMethod::Repeat;
  return SpreadMethod::Pad;
}

/// 2D affine matrix in SVG `matrix(a b c d e f)` convention: `x' = a*x + c*y + e`, `y' = b*x + d*y + f`.
struct Affine2D {
  float a = 1.0f;
  float b = 0.0f;
  float c = 0.0f;
  float d = 1.0f;
  float e = 0.0f;
  float f = 0.0f;

  [[nodiscard]] constexpr bool is_identity() const noexcept {
    return a == 1.0f && b == 0.0f && c == 0.0f && d == 1.0f && e == 0.0f && f == 0.0f;
  }
  friend bool operator==(const Affine2D&, const Affine2D&) = default;
};

struct GradientStop {
  float offset = 0.0f;
  SvgColor color{};
};

/// Linear or radial gradient paint server with bounded inline stops (zero heap allocation).
struct GradientPaint {
  GradientKind kind = GradientKind::Linear;
  SpreadMethod spread = SpreadMethod::Pad;
  float x1 = 0.0f;
  float y1 = 0.0f;
  float x2 = 0.0f;
  float y2 = 0.0f;
  float cx = 0.0f;
  float cy = 0.0f;
  float r = 0.0f;
  float fx = 0.0f;
  float fy = 0.0f;
  float fr = 0.0f;
  Affine2D transform{};
  std::array<GradientStop, kMaxGradientStops> stops{};
  uint8_t stop_count = 0u;

  [[nodiscard]] constexpr bool valid() const noexcept { return stop_count >= 2u; }
};

[[nodiscard]] inline bool is_singular_affine(const Affine2D& m) noexcept {
  if (m.is_identity()) return false;
  const float det = m.a * m.d - m.b * m.c;
  return !std::isfinite(det) || std::fabs(det) <= 1e-12f;
}

/// True when `g` is degenerate per SVG 2 (zero-length linear or coincident radial circles) and
/// must render as a solid fill of its last stop color.
[[nodiscard]] inline bool is_degenerate_gradient(const GradientPaint& g) noexcept {
  if (g.kind == GradientKind::Linear) {
    return std::hypot(g.x2 - g.x1, g.y2 - g.y1) <= 1e-6f;
  }
  const bool concentric = std::fabs(g.fx - g.cx) <= 1e-6f && std::fabs(g.fy - g.cy) <= 1e-6f;
  return (g.r <= 1e-6f && g.fr <= 1e-6f) || (concentric && std::fabs(g.r - g.fr) <= 1e-6f);
}

/// Stroke dash pattern with bounded inline intervals (zero heap allocation).
struct StrokeDash {
  std::array<float, kMaxDashIntervals> intervals{};
  uint8_t count = 0u;
  float offset = 0.0f;

  [[nodiscard]] constexpr bool active() const noexcept { return count > 0u; }
};

/// Compositing and filter parameters for an isolated layer scope (`PushLayer` / `PopLayer`).
struct LayerSpec {
  float opacity = 1.0f;
  float blur_sigma = 0.0f;
  float shadow_dx = 0.0f;
  float shadow_dy = 0.0f;
  float shadow_sigma = 0.0f;
  SvgColor shadow_color{};
  uint32_t morph_op = 0u;  // 0 = erode, 1 = dilate
  float morph_rx = 0.0f;
  float morph_ry = 0.0f;
  float shadow_spread = 0.0f;

  [[nodiscard]] constexpr bool has_opacity() const noexcept { return opacity < 1.0f; }
  [[nodiscard]] constexpr bool has_blur() const noexcept { return blur_sigma > 0.0f; }
  [[nodiscard]] constexpr bool has_morphology() const noexcept { return morph_rx > 0.0f || morph_ry > 0.0f; }
  [[nodiscard]] constexpr bool has_shadow() const noexcept { return shadow_color.a > 0u; }
  [[nodiscard]] constexpr bool active() const noexcept {
    return has_opacity() || has_blur() || has_shadow() || has_morphology();
  }
};

struct SvgData {
  uint32_t picture = 0u;                // `ResourceId`, 0 = nothing drawn
  std::optional<uint32_t> tint;         // packed RGBA: the CSS `color` of `currentColor` paints
  bool mirror_directional = false;      // flip horizontally in RTL layouts
  friend bool operator==(const SvgData&, const SvgData&) = default;
};

/// `nv.svg` bound to one acquired scene (absent until an app publishes an svg node).
class SvgTable {
 public:
  void bind(const host::SceneReader& scene) noexcept { table_.bind(scene, NV_TABLE_SVG_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }
  [[nodiscard]] SvgData at(uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    const std::optional<host::Rgba> tint = r.opt_color(NV_TABLE_SVG_TINT);
    return SvgData{
        r.bits(NV_TABLE_SVG_PICTURE),
        tint ? std::optional<uint32_t>(tint->packed) : std::nullopt,
        r.boolean(NV_TABLE_SVG_MIRROR_DIRECTIONAL),
    };
  }
  [[nodiscard]] const host::BoundTable& table() const noexcept { return table_; }

 private:
  host::BoundTable table_;
};

/// Uniform map from `viewBox` space to the target: `x' = (mirror ? -scale : scale) * x + tx`,
/// `y' = scale * y + ty`. When `mirror` is true, `tx = dst_w - ox`, reflecting horizontally about
/// `[0, dst_w]` after `xMidYMid meet` placement.
struct Transform {
  float scale = 1.0f;
  float tx = 0.0f;
  float ty = 0.0f;
  bool mirror = false;
};

/// `nativeview_svg::view_box_transform` (uniform `xMidYMid meet`) into `(0, 0, dst_w, dst_h)`; `nullopt`
/// when nothing can be drawn. `h` is a validated header: a finite `viewBox` with a positive extent.
[[nodiscard]] inline std::optional<Transform> view_box_transform(const picture::Header& h, float dst_w,
                                                                 float dst_h, bool mirror = false) noexcept {
  const float vx = h.view_box_x, vy = h.view_box_y, vw = h.view_box_width, vh = h.view_box_height;
  if (!std::isfinite(dst_w) || !std::isfinite(dst_h) || dst_w <= 0.0f || dst_h <= 0.0f) return std::nullopt;
  if (vw <= 1e-6f || vh <= 1e-6f) return std::nullopt;
  const float scale = std::fmin(dst_w / vw, dst_h / vh);
  if (!std::isfinite(scale) || scale <= 0.0f) return std::nullopt;
  const float ox = (dst_w - vw * scale) * 0.5f - vx * scale;
  const float oy = (dst_h - vh * scale) * 0.5f - vy * scale;
  return Transform{scale, mirror ? (dst_w - ox) : ox, oy, mirror};
}

/// `nativeview_svg::Paint::resolve` delegated to the generated flat-op helper.
[[nodiscard]] constexpr SvgColor resolve_paint(SvgColor untinted, bool current_color,
                                               std::optional<uint32_t> tint) noexcept {
  return picture::resolve_tinted_color(untinted, current_color, tint);
}

/// One shape's resolved fill + stroke + gradients + dash + width/cap/join under a tint: a tint
/// reaches only `currentColor` paints and never adds a paint.
struct ShapePaint {
  std::optional<SvgColor> fill = std::nullopt;
  std::optional<SvgColor> stroke = std::nullopt;
  float stroke_width = 0.0f;
  bool even_odd = false;
  bool fill_current_color = false;
  bool stroke_current_color = false;
  StrokeCap stroke_cap = StrokeCap::Round;
  StrokeJoin stroke_join = StrokeJoin::Round;
  std::optional<GradientPaint> fill_gradient = std::nullopt;
  std::optional<GradientPaint> stroke_gradient = std::nullopt;
  StrokeDash dash{};

  [[nodiscard]] constexpr bool has_fill() const noexcept {
    return fill.has_value() || (fill_gradient.has_value() && fill_gradient->valid());
  }
  [[nodiscard]] constexpr bool has_stroke() const noexcept {
    return stroke_width > 0.0f &&
           (stroke.has_value() || (stroke_gradient.has_value() && stroke_gradient->valid()));
  }
};

/// `p` (recorded without a tint) under `tint`: equal to `effective_paint(op, tint)` for the op `p`
/// came from, so hosts that keep recorded shapes across paints apply a tint change without
/// re-recording.
[[nodiscard]] constexpr ShapePaint tinted(ShapePaint p, std::optional<uint32_t> tint) noexcept {
  if (p.fill) p.fill = resolve_paint(*p.fill, p.fill_current_color, tint);
  if (p.stroke) p.stroke = resolve_paint(*p.stroke, p.stroke_current_color, tint);
  return p;
}

[[nodiscard]] constexpr ShapePaint effective_paint(const picture::PaintPathOp& op,
                                                   std::optional<uint32_t> tint) noexcept {
  const bool fill_grad = (op.flags & kPaintFillGradient) != 0u;
  const bool stroke_grad = (op.flags & kPaintStrokeGradient) != 0u;
  const bool strokes = op.stroke_width > 0.0f;
  std::optional<SvgColor> fill;
  if (!fill_grad && (op.flags & kPaintFill) != 0u) {
    fill.emplace(op.fill);
  }
  std::optional<SvgColor> stroke;
  if (strokes && !stroke_grad && (op.flags & kPaintStroke) != 0u) {
    stroke.emplace(op.stroke);
  }
  return tinted(ShapePaint{fill, stroke, op.stroke_width, (op.flags & kPaintEvenOdd) != 0u,
                           (op.flags & kPaintFillCurrentColor) != 0u, (op.flags & kPaintStrokeCurrentColor) != 0u,
                           decode_stroke_cap(op.flags), decode_stroke_join(op.flags), std::nullopt, std::nullopt, {}},
                tint);
}

/// Replays a validated picture onto `backend`, which implements
/// `move_to(x, y)`, `line_to(x, y)`, `quad_to(cx, cy, x, y)`, `cubic_to(c1x, c1y, c2x, c2y, x, y)`,
/// `close()` (all in `viewBox` space, accumulating one path), `paint(const ShapePaint&)`, `reset()`,
/// and optionally `push_clip(bool even_odd)`, `pop_clip()`, `push_layer(const LayerSpec&)`, and
/// `pop_layer()`. `paint` is only called for non-empty paths with at least one visible paint;
/// `reset()` drops a path that paints nothing.
///
/// Every segment reaches the backend inside an open figure: a segment without a current figure
/// (path start, or after `close()`) first gets `move_to` at the current point, as SVG and Skia
/// define it, so figure-based APIs (Direct2D `BeginFigure`, cairo's current point) need no
/// bookkeeping of their own.
template <class Backend>
struct PictureVisitor {
  Backend& backend;
  std::optional<uint32_t> tint;
  bool has_path = false;
  bool open = false;
  float start_x = 0.0f, start_y = 0.0f, cur_x = 0.0f, cur_y = 0.0f;
  std::optional<GradientPaint> pending_fill_gradient = std::nullopt;
  std::optional<GradientPaint> pending_stroke_gradient = std::nullopt;
  uint8_t active_gradient_slot = 2u;  // 0 = fill, 1 = stroke, 2 = none
  StrokeDash pending_dash{};
  uint32_t pending_morph_op = 0u;
  float pending_morph_rx = 0.0f;
  float pending_morph_ry = 0.0f;
  float pending_shadow_spread = 0.0f;
  std::array<uint8_t, kMaxScopeDepth> scope_stack{};  // 1 = clip, 2 = layer
  uint8_t scope_depth = 0u;
  uint32_t scope_overflow = 0u;

  void reset_pending_paint() noexcept {
    pending_fill_gradient.reset();
    pending_stroke_gradient.reset();
    active_gradient_slot = 2u;
    pending_dash = StrokeDash{};
    pending_morph_op = 0u;
    pending_morph_rx = pending_morph_ry = pending_shadow_spread = 0.0f;
  }

  void ensure_open() {
    has_path = true;
    if (open) return;
    open = true;
    start_x = cur_x;
    start_y = cur_y;
    backend.move_to(cur_x, cur_y);
  }
  void moved(float x, float y) noexcept {
    cur_x = x;
    cur_y = y;
  }

  void on_header(const picture::Header&) noexcept {}
  void on_move_to(const picture::MoveToOp& op) {
    active_gradient_slot = 2u;
    has_path = open = true;
    start_x = cur_x = op.x;
    start_y = cur_y = op.y;
    backend.move_to(op.x, op.y);
  }
  void on_line_to(const picture::LineToOp& op) {
    active_gradient_slot = 2u;
    ensure_open();
    backend.line_to(op.x, op.y);
    moved(op.x, op.y);
  }
  void on_quad_to(const picture::QuadToOp& op) {
    active_gradient_slot = 2u;
    ensure_open();
    backend.quad_to(op.cx, op.cy, op.x, op.y);
    moved(op.x, op.y);
  }
  void on_cubic_to(const picture::CubicToOp& op) {
    active_gradient_slot = 2u;
    ensure_open();
    backend.cubic_to(op.c1x, op.c1y, op.c2x, op.c2y, op.x, op.y);
    moved(op.x, op.y);
  }
  void on_close(const picture::CloseOp&) {
    active_gradient_slot = 2u;
    if (!open) return;
    backend.close();
    open = false;
    moved(start_x, start_y);
  }
  void on_begin_linear_gradient(const picture::BeginLinearGradientOp& op) noexcept {
    GradientPaint g{};
    g.kind = GradientKind::Linear;
    g.spread = decode_spread_method(op.spread);
    g.x1 = op.x1;
    g.y1 = op.y1;
    g.x2 = op.x2;
    g.y2 = op.y2;
    g.transform = Affine2D{op.a, op.b, op.c, op.d, op.e, op.f};
    if (op.slot == kGradientSlotFill) {
      pending_fill_gradient = g;
      active_gradient_slot = 0u;
    } else if (op.slot == kGradientSlotStroke) {
      pending_stroke_gradient = g;
      active_gradient_slot = 1u;
    } else {
      active_gradient_slot = 2u;
    }
  }
  void on_begin_radial_gradient(const picture::BeginRadialGradientOp& op) noexcept {
    GradientPaint g{};
    g.kind = GradientKind::Radial;
    g.spread = decode_spread_method(op.spread);
    g.cx = op.cx;
    g.cy = op.cy;
    g.r = op.r;
    g.fx = op.fx;
    g.fy = op.fy;
    g.fr = op.fr;
    g.transform = Affine2D{op.a, op.b, op.c, op.d, op.e, op.f};
    if (op.slot == kGradientSlotFill) {
      pending_fill_gradient = g;
      active_gradient_slot = 0u;
    } else if (op.slot == kGradientSlotStroke) {
      pending_stroke_gradient = g;
      active_gradient_slot = 1u;
    } else {
      active_gradient_slot = 2u;
    }
  }
  void on_gradient_stop(const picture::GradientStopOp& op) noexcept {
    std::optional<GradientPaint>* target = nullptr;
    if (active_gradient_slot == 0u) target = &pending_fill_gradient;
    else if (active_gradient_slot == 1u) target = &pending_stroke_gradient;
    if (target == nullptr || !target->has_value()) return;
    GradientPaint& g = **target;
    if (g.stop_count < kMaxGradientStops) {
      float offset = std::isfinite(op.offset) ? std::clamp(op.offset, 0.0f, 1.0f) : 0.0f;
      if (g.stop_count > 0u) {
        offset = std::max(offset, g.stops[g.stop_count - 1u].offset);
      }
      g.stops[g.stop_count++] = GradientStop{offset, op.color};
    }
  }
  void on_stroke_dash_pair(const picture::StrokeDashPairOp& op) noexcept {
    active_gradient_slot = 2u;
    if (pending_dash.count + 2u <= kMaxDashIntervals) {
      pending_dash.intervals[pending_dash.count++] = op.on;
      pending_dash.intervals[pending_dash.count++] = op.off;
    }
  }
  void on_stroke_dash_offset(const picture::StrokeDashOffsetOp& op) noexcept {
    active_gradient_slot = 2u;
    pending_dash.offset = op.offset;
  }
  void on_paint_path(const picture::PaintPathOp& op) {
    if (!has_path) {
      reset_pending_paint();
      return;
    }
    has_path = open = false;
    moved(0.0f, 0.0f);
    ShapePaint p = effective_paint(op, tint);
    if ((op.flags & kPaintFillGradient) != 0u && pending_fill_gradient && pending_fill_gradient->valid()) {
      p.fill_gradient = pending_fill_gradient;
    }
    if ((op.flags & kPaintStrokeGradient) != 0u && op.stroke_width > 0.0f && pending_stroke_gradient &&
        pending_stroke_gradient->valid()) {
      p.stroke_gradient = pending_stroke_gradient;
    }
    if (p.has_stroke() && pending_dash.active()) {
      p.dash = pending_dash;
    }
    reset_pending_paint();
    if (p.has_fill() || p.has_stroke()) {
      backend.paint(p);
    } else {
      backend.reset();
    }
  }
  void on_push_clip(const picture::PushClipOp& op) {
    reset_pending_paint();
    if (!has_path) return;
    has_path = open = false;
    moved(0.0f, 0.0f);
    if constexpr (requires(Backend& b, bool eo) { b.push_clip(eo); }) {
      if (scope_overflow == 0u && scope_depth < kMaxScopeDepth) {
        scope_stack[scope_depth++] = 1u;
        backend.push_clip(op.even_odd != 0u);
        return;
      }
      ++scope_overflow;
    }
    backend.reset();
  }
  void on_pop_clip(const picture::PopClipOp&) {
    reset_pending_paint();
    if constexpr (requires(Backend& b) { b.pop_clip(); }) {
      if (scope_overflow > 0u) {
        --scope_overflow;
        return;
      }
      if (scope_depth > 0u && scope_stack[scope_depth - 1u] == 1u) {
        --scope_depth;
        backend.pop_clip();
      }
    }
  }
  void on_set_layer_morphology(const picture::SetLayerMorphologyOp& op) noexcept {
    active_gradient_slot = 2u;
    pending_morph_op = op.morph_op;
    pending_morph_rx = op.rx;
    pending_morph_ry = op.ry;
    pending_shadow_spread = op.shadow_spread;
  }
  void on_push_layer(const picture::PushLayerOp& op) {
    const uint32_t mop = pending_morph_op;
    const float mrx = pending_morph_rx;
    const float mry = pending_morph_ry;
    const float mspread = pending_shadow_spread;
    reset_pending_paint();
    if constexpr (requires(Backend& b, const LayerSpec& ls) { b.push_layer(ls); }) {
      if (scope_overflow == 0u && scope_depth < kMaxScopeDepth) {
        scope_stack[scope_depth++] = 2u;
        backend.push_layer(LayerSpec{op.opacity, op.blur_sigma, op.shadow_dx, op.shadow_dy, op.shadow_sigma,
                                     op.shadow_color, mop, mrx, mry, mspread});
        return;
      }
      ++scope_overflow;
    }
  }
  void on_pop_layer(const picture::PopLayerOp&) {
    reset_pending_paint();
    if constexpr (requires(Backend& b) { b.pop_layer(); }) {
      if (scope_overflow > 0u) {
        --scope_overflow;
        return;
      }
      if (scope_depth > 0u && scope_stack[scope_depth - 1u] == 2u) {
        --scope_depth;
        backend.pop_layer();
      }
    }
  }
  void finish() {
    while (scope_depth > 0u) {
      const uint8_t kind = scope_stack[--scope_depth];
      if (kind == 1u) {
        if constexpr (requires(Backend& b) { b.pop_clip(); }) backend.pop_clip();
      } else if (kind == 2u) {
        if constexpr (requires(Backend& b) { b.pop_layer(); }) backend.pop_layer();
      }
    }
  }
};

/// The header of a fully validated picture; `nullopt` for empty or malformed bytes.
[[nodiscard]] inline std::optional<picture::Header> validated_header(std::span<const uint8_t> bytes) noexcept {
  if (!picture::validate(bytes).ok()) return std::nullopt;
  picture::Header header{};
  (void)picture::decode_header(bytes, header);
  return header;
}

/// Validates `bytes`, resolves the target transform and replays every shape onto `backend`
/// (after `backend.transform(const Transform&)`). Returns `false` (no backend calls) for empty,
/// malformed, or undrawable pictures.
template <class Backend>
bool draw_picture(std::span<const uint8_t> bytes, float dst_w, float dst_h, std::optional<uint32_t> tint,
                  Backend& backend, bool mirror = false) {
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return false;
  const std::optional<Transform> t = view_box_transform(*header, dst_w, dst_h, mirror);
  if (!t) return false;
  backend.transform(*t);
  PictureVisitor<Backend> visitor{backend, tint};
  picture::stream_validated(bytes, visitor);
  visitor.finish();
  return true;
}

/// Validates `bytes` and replays every shape onto `backend` in `viewBox` space, with no target
/// transform: for hosts that keep per-shape geometry across paints and apply
/// `view_box_transform(header, w, h)` when painting. Returns the header; `nullopt` (no backend
/// calls) for empty or malformed pictures.
template <class Backend>
std::optional<picture::Header> record_picture(std::span<const uint8_t> bytes, std::optional<uint32_t> tint,
                                              Backend& backend) {
  const std::optional<picture::Header> header = validated_header(bytes);
  if (!header) return std::nullopt;
  PictureVisitor<Backend> visitor{backend, tint};
  picture::stream_validated(bytes, visitor);
  visitor.finish();
  return header;
}

}  // namespace nv::svg
