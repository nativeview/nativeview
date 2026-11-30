// Shared Qt painting for the Widgets and Quick hosts: colors, box visuals (background, border,
// radius, outer / inset box shadows), image fit and tint, and the flat draw-list canvas painter.
#pragma once

#include "NveQtShadow.hpp"
#include "NveQtText.hpp"

#include <nve/canvas/canvas.hpp>
#include <nve/svg/svg.hpp>
#include <nve/host/core_resources.hpp>
#include <nve/host/scene_nodes.hpp>

#include <QColor>
#include <QImage>
#include <QMarginsF>
#include <QPainter>
#include <QPainterPath>
#include <QRectF>
#include <QSizeF>

#include <cstdint>
#include <span>
#include <vector>

namespace nve::qt {

/// Packed RGBA8888 (`r` in the low byte) as a `QColor`.
[[nodiscard]] QColor qcolor(uint32_t rgba) noexcept;

/// Owned box visuals of one node (outer shadows paint below it, inset shadows inside it).
struct BoxVisual {
  QColor background{Qt::transparent};
  QColor border_color{Qt::transparent};
  qreal border_width = 0.0;
  qreal radius = 0.0;
  std::vector<host::BoxShadow> shadows;

  [[nodiscard]] bool has_border() const noexcept { return border_width > 0.0 && border_color.alpha() > 0; }
  [[nodiscard]] bool has_outer_shadow() const noexcept;
  [[nodiscard]] bool has_inset_shadow() const noexcept;
  friend bool operator==(const BoxVisual&, const BoxVisual&) noexcept = default;
};

/// `node`'s visuals; `shadows` is its decoded `nve.res.box_shadows` resource (empty when none).
[[nodiscard]] BoxVisual box_visual(const host::NodeData& node, std::vector<host::BoxShadow> shadows);

/// Paints the background (rounded) and the inset shadows clipped to `box`; the border is separate
/// so content can sit between them.
void paint_box_background(QPainter& p, const QRectF& box, const BoxVisual& v);
void paint_box_border(QPainter& p, const QRectF& box, const BoxVisual& v);

/// Rounded-rect path with the radius clamped to half the shorter side.
[[nodiscard]] QPainterPath rounded_path(const QRectF& r, qreal radius);

/// Destination and source rects of an image of `image` size drawn into `box` with
/// `NVE_IMAGE_FIT_*` `fit`; `false` when nothing is visible.
[[nodiscard]] bool image_fit_rects(uint8_t fit, const QRectF& box, const QSizeF& image, QRectF& out_dst,
                                   QRectF& out_src) noexcept;

/// `image` recolored with `tint` (alpha kept), as for `nve.image.tint`.
[[nodiscard]] QImage tinted_image(const QImage& image, const QColor& tint);

/// Paints `image` into `box` with `fit`, clipped to the rounded box.
void paint_image(QPainter& p, const QRectF& box, qreal radius, const QImage& image, uint8_t fit);

/// Paints all 8 flat `nve.res.draw_list` opcodes into `bounds` (validated first; balanced
/// save/restore even on unbalanced clip stacks). `Clear` replaces pixels on image devices and
/// blends elsewhere.
canvas::DrawListDecodeResult paint_draw_list(QPainter& p, const QRectF& bounds, std::span<const uint8_t> bytes);

/// Rasterizes a draw list into a HiDPI premultiplied image (null when empty, invalid, or zero-sized).
[[nodiscard]] QImage rasterize_draw_list(std::span<const uint8_t> bytes, QSizeF size, qreal dpr);

/// Paints a flat `nve.res.svg_picture` into `bounds` with `QPainterPath`s (`fillPath` with
/// `Qt::OddEvenFill` / `Qt::WindingFill`, round-capped `strokePath`), uniform `xMidYMid meet`,
/// `tint` is the CSS `color` of `currentColor` paints; malformed or undrawable pictures paint
/// nothing (`false`).
bool paint_svg(QPainter& p, const QRectF& bounds, std::span<const uint8_t> bytes, std::optional<uint32_t> tint);

/// Capability-module tables a node's content can come from, bound once per sync.
struct ModuleTables {
  canvas::CanvasTable canvas;
  svg::SvgTable svg;

  void bind(const host::SceneReader& scene) {
    canvas.bind(scene);
    svg.bind(scene);
  }
  /// Resource a module row paints (draw list / picture): a republish under it re-runs `update`.
  [[nodiscard]] uint32_t resource(uint32_t index) const noexcept {
    if (canvas.has(index)) return canvas.at(index).draw_list;
    return svg.has(index) ? svg.at(index).picture : 0u;
  }
};

/// What a node paints between its background and its border.
enum class NodeContent : uint8_t { None, Text, Image, Canvas, Svg };

/// Everything one node paints inside its own box (outer shadows paint separately, below it).
struct NodePaint {
  BoxVisual visual;
  QRectF content_box;  // relative to the node's box origin
  bool clip_rounded = false;  // `overflow` clipping with rounded corners
  NodeContent content = NodeContent::None;
  QString text;
  QtTextStyle style;
  QList<QTextLayout::FormatRange> text_formats;
  QImage image;
  uint8_t fit = NVE_IMAGE_FIT_COVER;
  std::vector<uint8_t> draw_list;  // owned: painted after the scene is released
  std::vector<uint8_t> svg_picture;  // owned `nve.res.svg_picture` bytes
  std::optional<uint32_t> svg_tint;
  // Repaint cache (a widget repaints its unchanged node often: hover, expose, scrolling).
  mutable TextLayoutCache text_layout;

  [[nodiscard]] bool paints_only_background() const noexcept {
    return content == NodeContent::None && !visual.has_border() && !visual.has_inset_shadow() && visual.radius <= 0.0;
  }
};

/// Paints `n` into `box` (the node's rect, origin = the node's top-left): background, inset
/// shadows, content (text / image / canvas, clipped to the rounded box), border.
void paint_node(QPainter& p, const QRectF& box, const NodePaint& n);

}  // namespace nve::qt
