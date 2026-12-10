// `nv.svg` for C++ view hosts: the generated table binding, the `nv.res.svg_picture` kind, and
// one driver that replays a picture onto a host's native vector path API (CoreGraphics, cairo,
// Qt, Direct2D). It mirrors `nativeview_svg::view_box_transform` and `nativeview_svg::Paint::resolve` exactly,
// so every host paints the same picture the same way.
#pragma once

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

/// One shape's resolved fill + stroke + width/cap/join under a tint: a tint reaches only
/// `currentColor` paints and never adds a paint.
struct ShapePaint {
  std::optional<SvgColor> fill;
  std::optional<SvgColor> stroke;
  float stroke_width = 0.0f;
  bool even_odd = false;
  bool fill_current_color = false;
  bool stroke_current_color = false;
  StrokeCap stroke_cap = StrokeCap::Round;
  StrokeJoin stroke_join = StrokeJoin::Round;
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
  const auto own = [&](uint32_t flag, SvgColor c) { return (op.flags & flag) != 0u ? std::optional(c) : std::nullopt; };
  const bool strokes = op.stroke_width > 0.0f;
  return tinted(ShapePaint{own(kPaintFill, op.fill), strokes ? own(kPaintStroke, op.stroke) : std::nullopt,
                           op.stroke_width, (op.flags & kPaintEvenOdd) != 0u, (op.flags & kPaintFillCurrentColor) != 0u,
                           (op.flags & kPaintStrokeCurrentColor) != 0u, decode_stroke_cap(op.flags),
                           decode_stroke_join(op.flags)},
                tint);
}

/// Replays a validated picture onto `backend`, which implements
/// `move_to(x, y)`, `line_to(x, y)`, `quad_to(cx, cy, x, y)`, `cubic_to(c1x, c1y, c2x, c2y, x, y)`,
/// `close()` (all in `viewBox` space, accumulating one path) and `paint(const ShapePaint&)`, which
/// fills (fill rule `even_odd`) then strokes the accumulated path and starts a new one. `paint` is
/// only called for non-empty paths with at least one visible paint; `reset()` drops a path that
/// paints nothing.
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

  void ensure_open() {
    has_path = true;
    if (open) return;
    open = true;
    start_x = cur_x;
    start_y = cur_y;
    backend.move_to(cur_x, cur_y);
  }
  void moved(float x, float y) {
    cur_x = x;
    cur_y = y;
  }

  void on_header(const picture::Header&) noexcept {}
  void on_move_to(const picture::MoveToOp& op) {
    has_path = open = true;
    start_x = cur_x = op.x;
    start_y = cur_y = op.y;
    backend.move_to(op.x, op.y);
  }
  void on_line_to(const picture::LineToOp& op) {
    ensure_open();
    backend.line_to(op.x, op.y);
    moved(op.x, op.y);
  }
  void on_quad_to(const picture::QuadToOp& op) {
    ensure_open();
    backend.quad_to(op.cx, op.cy, op.x, op.y);
    moved(op.x, op.y);
  }
  void on_cubic_to(const picture::CubicToOp& op) {
    ensure_open();
    backend.cubic_to(op.c1x, op.c1y, op.c2x, op.c2y, op.x, op.y);
    moved(op.x, op.y);
  }
  void on_close(const picture::CloseOp&) {
    if (!open) return;
    backend.close();
    open = false;
    moved(start_x, start_y);
  }
  void on_paint_path(const picture::PaintPathOp& op) {
    if (!has_path) return;
    has_path = open = false;
    moved(0.0f, 0.0f);
    const ShapePaint p = effective_paint(op, tint);
    if (p.fill || p.stroke) {
      backend.paint(p);
    } else {
      backend.reset();
    }
  }
  void on_begin_linear_gradient(const picture::BeginLinearGradientOp&) noexcept {}
  void on_begin_radial_gradient(const picture::BeginRadialGradientOp&) noexcept {}
  void on_gradient_stop(const picture::GradientStopOp&) noexcept {}
  void on_stroke_dash_pair(const picture::StrokeDashPairOp&) noexcept {}
  void on_stroke_dash_offset(const picture::StrokeDashOffsetOp&) noexcept {}
  void on_push_clip(const picture::PushClipOp&) {
    if (!has_path) return;
    has_path = open = false;
    moved(0.0f, 0.0f);
    backend.reset();
  }
  void on_pop_clip(const picture::PopClipOp&) noexcept {}
  void on_push_layer(const picture::PushLayerOp&) noexcept {}
  void on_pop_layer(const picture::PopLayerOp&) noexcept {}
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
  return header;
}

}  // namespace nv::svg
