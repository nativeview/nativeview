// Shared Qt painting for the Widgets and Quick hosts: colors, box visuals (background, border,
// radius, outer / inset box shadows), image fit and tint, and `QtPaintComponent` dispatch.
#pragma once

#include "NveQtComponent.hpp"
#include "NveQtShadow.hpp"
#include "NveQtText.hpp"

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

/// Core content a node paints between its background and its border (capability plugins paint via
/// `QtPaintComponent` when `active_paint` is non-empty).
enum class NodeContent : uint8_t { None, Text, Image };

/// Everything one node paints inside its own box (outer shadows paint separately, below it).
struct NodePaint {
  uint32_t node_id = 0u;
  uint8_t primary_slot = NVE_PRIMARY_SLOT_NONE;
  host::SlotMask128 active_paint{};
  BoxVisual visual;
  QRectF content_box;         // relative to the node's box origin
  bool clip_rounded = false;  // `overflow` clipping with rounded corners
  NodeContent content = NodeContent::None;
  QString text;
  QtTextStyle style;
  QList<QTextLayout::FormatRange> text_formats;
  QImage image;
  uint8_t fit = NVE_IMAGE_FIT_COVER;
  // Repaint cache (a widget repaints its unchanged node often: hover, expose, scrolling).
  mutable TextLayoutCache text_layout;

  [[nodiscard]] bool paints_only_background() const noexcept {
    return content == NodeContent::None && active_paint.empty() && !visual.has_border() &&
           !visual.has_inset_shadow() && visual.radius <= 0.0;
  }
};

/// Paints `n` into `box` (the node's rect, origin = the node's top-left): background, inset
/// shadows, `BeforeBorders` paint components or core content (text / image), and border.
/// `PaintLayer::Foreground` components paint separately above children via `paint_node_foreground`.
void paint_node(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components = nullptr);

/// Paints `PaintLayer::Foreground` components for `n` into `box` (above children).
void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n,
                           const QtPaintRegistry* components = nullptr);

}  // namespace nve::qt
