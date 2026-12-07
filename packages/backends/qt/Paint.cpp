#include <nv/qt/paint.hpp>

#include <QPaintDevice>
#include <QPen>

#include <algorithm>

namespace nv::qt {

QColor qcolor(uint32_t rgba) noexcept {
  return QColor(static_cast<int>(rgba & 0xFFu), static_cast<int>((rgba >> 8u) & 0xFFu),
                static_cast<int>((rgba >> 16u) & 0xFFu), static_cast<int>((rgba >> 24u) & 0xFFu));
}

bool BoxVisual::has_outer_shadow() const noexcept {
  return std::ranges::any_of(shadows, [](const host::BoxShadow& s) { return paints_box_shadow(s, false); });
}

bool BoxVisual::has_inset_shadow() const noexcept {
  return std::ranges::any_of(shadows, [](const host::BoxShadow& s) { return paints_box_shadow(s, true); });
}

BoxVisual box_visual(const host::NodeData& node, std::vector<host::BoxShadow> shadows) {
  const host::VisualStyle& v = node.visual;
  BoxVisual out;
  out.background = qcolor(v.background);
  out.border_color = qcolor(v.border_color);
  out.border_width = v.border_width;  // sealed by `read_node`
  out.radius = v.border_radius;
  out.outline_color = qcolor(v.outline_color);
  out.outline_width = v.outline_width;
  out.outline_offset = v.outline_offset;
  out.shadows = std::move(shadows);
  return out;
}

QPainterPath rounded_path(const QRectF& r, qreal radius) {
  QPainterPath path;
  const qreal clamped = std::clamp(radius, 0.0, std::min(r.width(), r.height()) * 0.5);
  if (clamped > 0.0) {
    path.addRoundedRect(r, clamped, clamped);
  } else {
    path.addRect(r);
  }
  return path;
}

void paint_box_background(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (box.width() <= 0.0 || box.height() <= 0.0) return;
  if (v.background.alpha() > 0) {
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.fillPath(rounded_path(box, v.radius), v.background);
    p.restore();
  }
  if (!v.has_inset_shadow()) return;
  // CSS: inset shadows are cast inside the padding box (the border box minus the border).
  const qreal bw = v.has_border() ? std::min(v.border_width, std::min(box.width(), box.height()) * 0.5) : 0.0;
  paint_inset_shadows(p, box.adjusted(bw, bw, -bw, -bw), std::max(0.0, v.radius - bw), v.shadows);
}

void paint_box_border(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (!v.has_border()) return;
  const qreal bw = std::min(v.border_width, std::min(box.width(), box.height()) * 0.5);
  if (bw <= 0.0) return;
  // Fill the ring between the outer and the inner rounded rect (CSS border geometry).
  const QRectF inner = box.adjusted(bw, bw, -bw, -bw);
  QPainterPath ring = rounded_path(box, v.radius);
  if (inner.width() > 0.0 && inner.height() > 0.0) ring = ring.subtracted(rounded_path(inner, std::max(0.0, v.radius - bw)));
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.fillPath(ring, v.border_color);
  p.restore();
}

QMarginsF outer_decoration_margins(const BoxVisual& v) noexcept {
  QMarginsF m = outer_shadow_margins(v.shadows);
  const qreal o = v.outline_outset();
  if (o > 0.0) {
    m = QMarginsF(std::max(m.left(), o), std::max(m.top(), o), std::max(m.right(), o), std::max(m.bottom(), o));
  }
  return m;
}

void paint_box_outline(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (!v.has_outline()) return;
  const auto os = host::outline_stroke_shape(
      static_cast<float>(box.x()), static_cast<float>(box.y()), static_cast<float>(box.width()),
      static_cast<float>(box.height()), static_cast<float>(v.radius),
      static_cast<float>(v.outline_width), static_cast<float>(v.outline_offset));
  if (os.empty()) return;
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  QPen pen(v.outline_color, os.stroke_width);
  pen.setJoinStyle(Qt::MiterJoin);
  p.setPen(pen);
  p.setBrush(Qt::NoBrush);
  const QRectF r(os.x, os.y, os.width, os.height);
  if (os.radius > 0.0f) {
    p.drawRoundedRect(r, os.radius, os.radius);
  } else {
    p.drawRect(r);
  }
  p.restore();
}

void paint_outer_box_outline(QPainter& p, const QRectF& area, const QRectF& box, const BoxVisual& v) {
  if (v.outline_outset() <= 0.0) return;
  if (v.outline_offset < 0.0) {
    // Straddling outline (`-outline_width < outline_offset < 0`): `paint_node` draws the portion
    // inside `box` above the background, so clip `box` out here to avoid double-painting.
    QPainterPath exterior;
    exterior.setFillRule(Qt::OddEvenFill);
    exterior.addRect(area);
    exterior.addRect(box);
    p.save();
    p.setClipPath(exterior, Qt::IntersectClip);
    paint_box_outline(p, box, v);
    p.restore();
    return;
  }
  paint_box_outline(p, box, v);
}

namespace {

void paint_node_layer(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components,
                      host::PaintLayer layer) {
  if (components == nullptr || n.active_paint.empty()) return;
  const host::SlotMask128 mask =
      layer == host::PaintLayer::Foreground ? components->paint_foreground_mask() : components->paint_before_mask();
  if ((n.active_paint & mask).empty()) return;
  const QRectF content = n.content_box.translated(box.topLeft());
  if (!(content.width() > 0.0 && content.height() > 0.0)) return;
  p.save();
  p.setClipPath(rounded_path(box, n.visual.radius), Qt::IntersectClip);
  p.translate(content.topLeft());
  QtPaintContext ctx{&p};
  const NvLayoutRect local{0.0f, 0.0f, static_cast<float>(content.width()), static_cast<float>(content.height())};
  (void)components->paint_node(ctx, n.node_id, n.primary_slot, n.active_paint, layer, local);
  p.restore();
}

}  // namespace

void paint_node(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  paint_box_background(p, box, n.visual);
  const QRectF content = n.content_box.translated(box.topLeft());
  const bool has_realizing = components != nullptr && components->has_realizing_paint(n.primary_slot);
  if (!has_realizing) {
    switch (n.content) {
      case NodeContent::Text:
        p.save();
        p.setClipPath(rounded_path(box, n.visual.radius), Qt::IntersectClip);
        (void)n.text_layout.paint(n.text, n.style, content.width(), &p, content.topLeft(), n.text_formats);
        p.restore();
        break;
      case NodeContent::None: break;
    }
  }
  paint_node_layer(p, box, n, components, host::PaintLayer::BeforeBorders);
  paint_box_border(p, box, n.visual);
  if (n.visual.has_outline() && n.visual.outline_offset < 0.0) {
    p.save();
    p.setClipRect(box, Qt::IntersectClip);
    paint_box_outline(p, box, n.visual);
    p.restore();
  }
}

void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  paint_node_layer(p, box, n, components, host::PaintLayer::Foreground);
}

}  // namespace nv::qt
