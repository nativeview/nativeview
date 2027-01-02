// Shared Qt painting for the Widgets and Quick hosts: colors, box visuals (background, border,
// radius, outer / inset box shadows), and `QtPaintComponent` dispatch.
#pragma once

#include <nv/qt/component.hpp>
#include <nv/qt/shadow.hpp>
#include <nv/qt/text.hpp>

#include <nv/host/box_shape.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/filter_stages.hpp>
#include <nv/host/mask_cutout.hpp>
#include <nv/host/scene_nodes.hpp>

#include <QBrush>
#include <QColor>
#include <QMarginsF>
#include <QPainter>
#include <QPainterPath>
#include <QRectF>
#include <QSizeF>

#include <algorithm>
#include <cstdint>
#include <span>
#include <vector>

namespace nv::qt {

/// Packed RGBA8888 (`r` in the low byte) as a `QColor`.
[[nodiscard]] inline QColor qcolor(host::Rgba c) noexcept { return QColor(c.r(), c.g(), c.b(), c.a()); }
[[nodiscard]] inline QColor qcolor(uint32_t rgba) noexcept { return qcolor(host::Rgba{rgba}); }
/// Converts a decoded `WideColor` into an OKLab gamut-mapped sRGB `QColor`.
[[nodiscard]] QColor qcolor_from_wide(const host::WideColor& c) noexcept;
/// Decodes solid / wide-solid `nv.res.background_fill` bytes into an override `QColor`, or `nullopt`
/// for non-solid fills (gradients) / malformed payloads so callers keep live `Visual::background`.
[[nodiscard]] std::optional<QColor> resolve_background_fill_color(std::span<const uint8_t> fill_bytes) noexcept;
/// Resolves a node's effective background `QColor` from optional `nv.res.background_fill` bytes.
[[nodiscard]] QColor resolve_background_color(uint32_t fallback_rgba,
                                              std::span<const uint8_t> fill_bytes) noexcept;

/// Owned box visuals of one node (outer shadows paint below it, inset shadows inside it).
struct BoxVisual {
  QColor background{Qt::transparent};
  std::optional<host::BackgroundFill> background_fill;
  QColor border_color{Qt::transparent};
  qreal border_width = 0.0;
  uint8_t border_style = NV_BORDER_STYLE_SOLID;
  host::ResolvedBoxBorders resolved_borders{};
  qreal radius = 0.0;
  uint8_t corner_curve = NV_CORNER_CURVE_CIRCULAR;
  std::vector<uint8_t> clip_path_bytes;  // `Visual::clip_path` (`nv.res.box_shape`)
  std::vector<uint8_t> border_shape_bytes;
  uint8_t mix_blend_mode = NV_BLEND_MODE_NORMAL;
  std::vector<uint8_t> mask_image_bytes;  // `Visual::mask_image` (`nv.res.mask_image`)
  host::FilterStages filter;              // `Visual::filter` lowered stages
  host::FilterStages backdrop_filter;     // `Visual::backdrop_filter` lowered stages
  QColor outline_color{Qt::transparent};
  qreal outline_width = 0.0;
  qreal outline_offset = 0.0;
  uint8_t outline_style = NV_BORDER_STYLE_SOLID;
  std::vector<host::BoxShadow> shadows;

  [[nodiscard]] bool has_clip_path() const noexcept { return host::box_shape_active(clip_path_bytes); }
  [[nodiscard]] bool has_border_shape() const noexcept { return host::box_shape_active(border_shape_bytes); }
  [[nodiscard]] bool has_mask_image() const noexcept { return !mask_image_bytes.empty(); }
  [[nodiscard]] bool has_gradient_background() const noexcept {
    return background_fill.has_value() &&
           (background_fill->kind == host::BackgroundFill::Kind::Linear ||
            background_fill->kind == host::BackgroundFill::Kind::Radial ||
            background_fill->kind == host::BackgroundFill::Kind::Conic) &&
           background_fill->stops.size() >= 2u;
  }
  [[nodiscard]] bool has_border() const noexcept { return resolved_borders.has_visible_border(); }
  [[nodiscard]] bool has_stripe() const noexcept { return resolved_borders.has_visible_stripe(); }
  [[nodiscard]] bool has_outline() const noexcept {
    return outline_style != NV_BORDER_STYLE_NONE && outline_width > 0.0 && outline_color.alpha() > 0;
  }
  [[nodiscard]] bool has_ring() const noexcept { return resolved_borders.has_visible_ring(); }
  [[nodiscard]] bool has_inset_ring() const noexcept { return has_ring() && resolved_borders.ring.inset; }
  [[nodiscard]] qreal ring_outset() const noexcept {
    return static_cast<qreal>(resolved_borders.ring.outset_extent());
  }
  [[nodiscard]] qreal outline_outset() const noexcept {
    const qreal o = has_outline() ? std::max<qreal>(0.0, outline_offset + outline_width) : 0.0;
    return std::max(o, ring_outset());
  }
  [[nodiscard]] bool has_outer_shadow() const noexcept;
  [[nodiscard]] bool has_outer_decoration() const noexcept { return has_outer_shadow() || outline_outset() > 0.0; }
  [[nodiscard]] bool has_inset_shadow() const noexcept;
  friend bool operator==(const BoxVisual&, const BoxVisual&) noexcept = default;
};

/// `node`'s visuals; `shadows`, `clip_path_bytes`, `border_shape_bytes`, and `background_fill` are its decoded core resources.
[[nodiscard]] BoxVisual box_visual(const host::NodeData& node, std::vector<host::BoxShadow> shadows,
                                   std::vector<uint8_t> clip_path_bytes = {},
                                   std::optional<QColor> background_override = std::nullopt,
                                   std::vector<uint8_t> border_shape_bytes = {},
                                   std::optional<host::BackgroundFill> background_fill = std::nullopt);

/// Solid / wide-solid override color for an already-decoded `BackgroundFill` (`nullopt` for gradients).
[[nodiscard]] inline std::optional<QColor> background_fill_override_color(
    const std::optional<host::BackgroundFill>& fill) noexcept {
  if (!fill) return std::nullopt;
  if (fill->kind == host::BackgroundFill::Kind::WideSolid) return qcolor_from_wide(fill->wide_solid);
  if (fill->kind == host::BackgroundFill::Kind::Solid) return qcolor(fill->solid_rgba);
  return std::nullopt;
}

/// Updates `target`'s scalar visual properties from `node` and optional `background_override` in place;
/// returns `true` iff any scalar field changed.
inline bool update_box_visual_scalars(BoxVisual& target, const host::NodeData& node,
                                      const std::optional<QColor>& background_override,
                                      const host::BoxBorders* box_borders = nullptr,
                                      bool is_rtl = false) noexcept {
  const host::VisualStyle& vs = node.visual;
  bool changed = false;
  const auto set = [&changed](auto& field, const auto& value) noexcept {
    if (field != value) {
      field = value;
      changed = true;
    }
  };
  set(target.background, background_override.value_or(qcolor(vs.background)));
  set(target.border_color, qcolor(vs.border_color));
  set(target.border_width, static_cast<qreal>(vs.border_width));
  set(target.border_style, vs.border_style);
  set(target.resolved_borders,
      host::resolve_box_borders(vs.border_width, vs.border_color, vs.border_style, box_borders, is_rtl,
                                vs.border_corner_join == NV_BORDER_CORNER_JOIN_FOLLOW_CURVE));
  set(target.radius, static_cast<qreal>(vs.border_radius));
  set(target.corner_curve, vs.corner_curve);
  set(target.outline_color, qcolor(vs.outline_color));
  set(target.outline_width, static_cast<qreal>(vs.outline_width));
  set(target.outline_offset, static_cast<qreal>(vs.outline_offset));
  set(target.outline_style, vs.outline_style);
  set(target.mix_blend_mode, host::is_valid_blend_mode(vs.mix_blend_mode) ? vs.mix_blend_mode : static_cast<uint8_t>(NV_BLEND_MODE_NORMAL));
  return changed;
}

/// Copies `src` into `dst` without reallocating or copying equal heap-backed fields (`shadows`,
/// `clip_path_bytes`, `border_shape_bytes`, `background_fill`), reusing existing vector capacity.
inline void assign_box_visual(BoxVisual& dst, const BoxVisual& src) {
  auto copy_vec = [](auto& d, const auto& s) { if (d != s) d.assign(s.begin(), s.end()); };
  dst.background = src.background;
  if (dst.background_fill != src.background_fill) dst.background_fill = src.background_fill;
  dst.border_color = src.border_color; dst.border_width = src.border_width; dst.border_style = src.border_style;
  dst.resolved_borders = src.resolved_borders; dst.radius = src.radius; dst.corner_curve = src.corner_curve;
  copy_vec(dst.clip_path_bytes, src.clip_path_bytes);
  copy_vec(dst.border_shape_bytes, src.border_shape_bytes);
  dst.mix_blend_mode = src.mix_blend_mode;
  copy_vec(dst.mask_image_bytes, src.mask_image_bytes);
  dst.filter = src.filter;
  dst.backdrop_filter = src.backdrop_filter;
  dst.outline_color = src.outline_color; dst.outline_width = src.outline_width;
  dst.outline_offset = src.outline_offset; dst.outline_style = src.outline_style;
  copy_vec(dst.shadows, src.shadows);
}

/// Paints the background (rounded) and the inset shadows clipped to `box`; the border is separate
/// so content can sit between them.
void paint_box_background(QPainter& p, const QRectF& box, const BoxVisual& v);
/// Shared CSS gradient builders (`Paint.cpp`, reused by `BlendMask.cpp` and directly unit-tested).
[[nodiscard]] QLinearGradient make_linear_gradient(const QRectF& box, double angle_deg);
[[nodiscard]] std::optional<QBrush> make_radial_ellipse_brush(
    const QRectF& box, qreal cx_norm, qreal cy_norm, qreal rx_scale, qreal ry_scale,
    const QGradientStops& stops, const QColor& fallback_color);
[[nodiscard]] QConicalGradient make_conic_gradient(const QRectF& box, qreal cx_norm, qreal cy_norm,
                                                   double start_angle_rad);
void paint_box_border(QPainter& p, const QRectF& box, const BoxVisual& v);
void paint_box_outline(QPainter& p, const QRectF& box, const BoxVisual& v);
/// Paints the outward portion of `v`'s outline into `area` (excluding `box` when
/// `-outline_width < outline_offset < 0` so straddling outlines never double-paint with `paint_node`).
void paint_outer_box_outline(QPainter& p, const QRectF& area, const QRectF& box, const BoxVisual& v);
[[nodiscard]] QMarginsF outer_decoration_margins(const BoxVisual& v, qreal text_outset = 0.0) noexcept;

/// Rounded-rect or G2 continuous squircle path with radius clamped to half the shorter side (inline:
/// module leaves link only the backend headers).
[[nodiscard]] inline QPainterPath rounded_path(const QRectF& r, qreal radius,
                                               uint8_t curve = NV_CORNER_CURVE_CIRCULAR) {
  QPainterPath path;
  const qreal clamped = std::clamp(radius, 0.0, std::min(r.width(), r.height()) * 0.5);
  if (clamped > 0.0 && curve == NV_CORNER_CURVE_CONTINUOUS) {
    host::emit_continuous_rrect(
        static_cast<float>(r.x()), static_cast<float>(r.y()), static_cast<float>(r.width()),
        static_cast<float>(r.height()), static_cast<float>(clamped),
        [&](float x, float y) { path.moveTo(x, y); },
        [&](float x, float y) { path.lineTo(x, y); },
        [&](float c1x, float c1y, float c2x, float c2y, float x, float y) { path.cubicTo(c1x, c1y, c2x, c2y, x, y); },
        [&]() { path.closeSubpath(); });
  } else if (clamped > 0.0) {
    path.addRoundedRect(r, clamped, clamped);
  } else {
    path.addRect(r);
  }
  return path;
}
/// Path for a flat `nv.res.box_shape` resource (`clip_path` or `border_shape`, honoring its
/// NonZero vs EvenOdd fill rule) inside `box` with concentric `inset_px`.
[[nodiscard]] QPainterPath box_shape_path(const QRectF& box, std::span<const uint8_t> bytes, float inset_px = 0.0f);
/// Composites `CompositionMode_DestinationIn` fading-edge gradients onto `p` over `viewport`.
void paint_fading_edges(QPainter& p, const QRectF& viewport, uint8_t axes, float length, QPointF scroll,
                        QSizeF content, bool is_rtl = false);
/// Maps `NV_BLEND_MODE_*` onto `QPainter::CompositionMode` (`BlendMask.cpp`).
[[nodiscard]] QPainter::CompositionMode qt_composition_mode(uint8_t blend_mode) noexcept;
/// Returns `true` for the four non-separable W3C HSL blend modes (`Hue`/`Saturation`/`Color`/`Luminosity`).
[[nodiscard]] bool is_qt_hsl_blend_mode(uint8_t blend_mode) noexcept;
/// Composites premultiplied `src` onto premultiplied `dst` at device-pixel `dst_pos` using W3C HSL blending.
void blend_hsl_onto_qimage(QImage& dst, const QImage& src, QPoint dst_pos, uint8_t blend_mode, qreal opacity = 1.0);
/// Composites validated `nv.res.mask_image` onto `p` over `rect` via `CompositionMode_DestinationIn` (`BlendMask.cpp`).
void apply_qt_mask_image(QPainter& p, const QRectF& rect, std::span<const uint8_t> mask_bytes);
/// Applies validated `nv.res.mask_image` onto premultiplied `img` over `logical_rect` (clearing pixels outside `logical_rect`).
void apply_qt_mask_image_to_image(QImage& img, const QRectF& logical_rect, std::span<const uint8_t> mask_bytes);
using host::cutout_mask_contains_point;
using host::is_cutout_mask;
/// Applies zero-offscreen De Morgan `OddEven` cutout clips directly to `p` (`BlendMask.cpp`).
void apply_qt_cutout_clip(QPainter& p, const QRectF& box, std::span<const uint8_t> mask_bytes);
/// Applies lowered `stages` onto premultiplied ARGB `img` at `dpr` (`LayerEffect.cpp`, shared by
/// Qt Widgets and Qt Quick). Set `clamp_edges` for `backdrop-filter` so edges repeat cleanly.
void apply_filter_stages(QImage& img, const host::FilterStages& stages, float dpr, bool clamp_edges = false);

/// Core content a node paints between its background and its border (capability plugins paint via
/// `QtPaintComponent` when `active_paint` is non-empty).
enum class NodeContent : uint8_t { None, Text };

/// Everything one node paints inside its own box (outer shadows paint separately, below it).
struct NodePaint {
  uint32_t node_id = 0u;
  uint8_t primary_slot = NV_PRIMARY_SLOT_NONE;
  host::SlotMask128 active_paint{};
  BoxVisual visual;
  QRectF content_box;         // relative to the node's box origin
  bool clip_rounded = false;  // `overflow` clipping with rounded corners
  NodeContent content = NodeContent::None;
  QString text;
  std::string text_utf8;
  QtTextStyle style;
  QList<QTextLayout::FormatRange> text_formats;
  uint8_t user_select = NV_USER_SELECT_AUTO;
  uint32_t selection_area_id = 0u;
  bool dark_scheme = false;
  std::vector<host::TextHighlightSpan> highlights;
  std::optional<host::TextHighlightSpan> live_selection;
  // Repaint cache (a widget repaints its unchanged node often: hover, expose, scrolling).
  mutable TextLayoutCache text_layout;

  [[nodiscard]] qreal text_lines_reach() const noexcept;

  [[nodiscard]] bool paints_only_background() const noexcept {
    return content == NodeContent::None && active_paint.empty() && !visual.has_border() && !visual.has_stripe() &&
           !(visual.has_outline() && visual.outline_offset < 0.0) && !visual.has_inset_ring() &&
           !visual.has_inset_shadow() && visual.radius <= 0.0 && !visual.has_clip_path() &&
           !visual.has_border_shape() && !visual.has_gradient_background() &&
           !visual.has_mask_image() && visual.filter.empty() && visual.backdrop_filter.empty() &&
           visual.mix_blend_mode == NV_BLEND_MODE_NORMAL;
  }
};

/// Paints `n` into `box` (the node's rect, origin = the node's top-left): background, inset
/// shadows, `BeforeBorders` paint components or core text content, and border.
/// `PaintLayer::Foreground` components paint separately above children via `paint_node_foreground`.
void paint_node(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components = nullptr);
/// Paints the portion of `n`'s custom text decorations extending outside `box` (`area \ box`).
void paint_outer_text_lines(QPainter& p, const QRectF& area, const QRectF& box, const NodePaint& n);

/// Reuses `nodes[count]` string capacity when appending selectable text nodes (0 steady-state allocs).
inline void push_selectable_node(std::vector<host::SelectableTextNode>& nodes, size_t& count, uint32_t id,
                                 const std::string& utf8, uint8_t user_select) {
  if (count < nodes.size()) {
    nodes[count].node_id = id;
    if (nodes[count].text != utf8) nodes[count].text.assign(utf8);
    nodes[count].user_select = user_select;
  } else {
    nodes.push_back(host::SelectableTextNode{id, utf8, user_select});
  }
  ++count;
}

/// Maps Qt arrow/Home/End key codes to canonical selection extension key names.
[[nodiscard]] inline std::string_view qt_selection_move_key(int key) noexcept {
  switch (key) {
    case Qt::Key_Left: return "ArrowLeft";
    case Qt::Key_Right: return "ArrowRight";
    case Qt::Key_Up: return "ArrowUp";
    case Qt::Key_Down: return "ArrowDown";
    case Qt::Key_Home: return "Home";
    case Qt::Key_End: return "End";
    default: return {};
  }
}

/// Paints `PaintLayer::Foreground` components for `n` into `box` (above children).
void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n,
                           const QtPaintRegistry* components = nullptr);

}  // namespace nv::qt
