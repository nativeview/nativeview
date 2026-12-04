#include "NveQtPaint.hpp"

#include <QPaintDevice>

#include <algorithm>

namespace nve::qt {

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

bool image_fit_rects(uint8_t fit, const QRectF& box, const QSizeF& image, QRectF& out_dst, QRectF& out_src) noexcept {
  const qreal dw = box.width(), dh = box.height(), iw = image.width(), ih = image.height();
  if (dw <= 0.0 || dh <= 0.0 || iw <= 0.0 || ih <= 0.0) return false;
  const auto centered = [&](qreal w, qreal h) {
    return QRectF(box.x() + (dw - w) * 0.5, box.y() + (dh - h) * 0.5, w, h);
  };
  const auto natural = [&] {  // unscaled, centered, cropped to the box
    const qreal w = std::min(dw, iw), h = std::min(dh, ih);
    out_dst = centered(w, h);
    out_src = QRectF((iw - w) * 0.5, (ih - h) * 0.5, w, h);
  };
  const auto contain = [&] {
    const qreal s = std::min(dw / iw, dh / ih);
    out_dst = centered(iw * s, ih * s);
    out_src = QRectF(0.0, 0.0, iw, ih);
  };
  switch (fit) {
    case NVE_IMAGE_FIT_FILL:
      out_dst = box;
      out_src = QRectF(0.0, 0.0, iw, ih);
      return true;
    case NVE_IMAGE_FIT_CONTAIN: contain(); return true;
    case NVE_IMAGE_FIT_NONE: natural(); return true;
    case NVE_IMAGE_FIT_SCALE_DOWN:
      if (iw > dw || ih > dh) {
        contain();
      } else {
        natural();
      }
      return true;
    default: {  // cover
      const qreal s = std::max(dw / iw, dh / ih);
      const qreal cw = std::min(iw, dw / s), ch = std::min(ih, dh / s);
      out_dst = box;
      out_src = QRectF((iw - cw) * 0.5, (ih - ch) * 0.5, cw, ch);
      return true;
    }
  }
}

QImage tinted_image(const QImage& image, const QColor& tint) {
  QImage out = image.convertToFormat(QImage::Format_ARGB32_Premultiplied);
  QPainter p(&out);
  p.setCompositionMode(QPainter::CompositionMode_SourceIn);
  p.fillRect(out.rect(), tint);
  return out;
}

void paint_image(QPainter& p, const QRectF& box, qreal radius, const QImage& image, uint8_t fit) {
  QRectF dst, src;
  if (image.isNull() || !image_fit_rects(fit, box, QSizeF(image.size()) / image.devicePixelRatio(), dst, src)) return;
  src = QRectF(src.topLeft() * image.devicePixelRatio(), src.size() * image.devicePixelRatio());
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setRenderHint(QPainter::SmoothPixmapTransform, true);
  p.setClipPath(rounded_path(box, radius), Qt::IntersectClip);
  p.drawImage(dst, image, src);
  p.restore();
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
  const NveLayoutRect local{0.0f, 0.0f, static_cast<float>(content.width()), static_cast<float>(content.height())};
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
      case NodeContent::Image: paint_image(p, content, n.visual.radius, n.image, n.fit); break;
      case NodeContent::None: break;
    }
  }
  paint_node_layer(p, box, n, components, host::PaintLayer::BeforeBorders);
  paint_box_border(p, box, n.visual);
}

void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  paint_node_layer(p, box, n, components, host::PaintLayer::Foreground);
}

}  // namespace nve::qt
