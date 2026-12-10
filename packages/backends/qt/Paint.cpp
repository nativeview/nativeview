#include <nv/qt/paint.hpp>

#include <QBrush>
#include <QLinearGradient>
#include <QPaintDevice>
#include <QPen>
#include <QRadialGradient>

#include <algorithm>
#include <cmath>

namespace nv::qt {

QColor qcolor_from_wide(const host::WideColor& c) noexcept {
  if (!c.is_visible()) return QColor(Qt::transparent);
  const auto srgb = host::wide_color_to_srgb_gamut_mapped(c);
  return QColor::fromRgbF(srgb[0], srgb[1], srgb[2], srgb[3]);
}

std::optional<QColor> resolve_background_fill_color(std::span<const uint8_t> fill_bytes) noexcept {
  if (fill_bytes.empty()) return std::nullopt;
  if (const auto fill = host::decode_background_fill(fill_bytes)) {
    if (fill->kind == host::BackgroundFill::Kind::WideSolid) return qcolor_from_wide(fill->wide_solid);
    if (fill->kind == host::BackgroundFill::Kind::Solid) return qcolor(fill->solid_rgba);
  }
  return std::nullopt;
}

QColor resolve_background_color(uint32_t fallback_rgba, std::span<const uint8_t> fill_bytes) noexcept {
  return resolve_background_fill_color(fill_bytes).value_or(qcolor(fallback_rgba));
}

bool BoxVisual::has_outer_shadow() const noexcept {
  return std::ranges::any_of(shadows, [](const host::BoxShadow& s) { return paints_box_shadow(s, false); });
}

bool BoxVisual::has_inset_shadow() const noexcept {
  return std::ranges::any_of(shadows, [](const host::BoxShadow& s) { return paints_box_shadow(s, true); });
}

BoxVisual box_visual(const host::NodeData& node, std::vector<host::BoxShadow> shadows,
                     std::optional<host::ClipShape> clip_path, std::optional<QColor> background_override,
                     std::vector<uint8_t> border_shape_bytes, std::optional<host::BackgroundFill> background_fill) {
  const host::VisualStyle& v = node.visual;
  BoxVisual out;
  out.background = background_override.value_or(qcolor(v.background));
  out.background_fill = std::move(background_fill);
  out.border_color = qcolor(v.border_color);
  out.border_width = v.border_width;  // sealed by `read_node`
  out.radius = v.border_radius;
  out.corner_curve = v.corner_curve;
  out.clip_path = std::move(clip_path);
  out.border_shape_bytes = std::move(border_shape_bytes);
  out.outline_color = qcolor(v.outline_color);
  out.outline_width = v.outline_width;
  out.outline_offset = v.outline_offset;
  out.shadows = std::move(shadows);
  return out;
}

QPainterPath rounded_path(const QRectF& r, qreal radius, uint8_t curve) {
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

QPainterPath clip_shape_path(const QRectF& r, const host::ClipShape& s) {
  QPainterPath path;
  const qreal w = r.width(), h = r.height();
  if (!(w > 0.0) || !(h > 0.0)) return path;
  switch (s.kind) {
    case host::ClipShape::Kind::Inset:
      if (const auto ir = host::resolve_inset_rect(s, static_cast<float>(w), static_cast<float>(h))) {
        const QRectF box(r.x() + ir->x, r.y() + ir->y, ir->w, ir->h);
        if (ir->radius > 0.0f) path.addRoundedRect(box, ir->radius, ir->radius); else path.addRect(box);
      }
      break;
    case host::ClipShape::Kind::Circle: {
      const qreal rad = host::resolve_circle_radius_px(s.c, static_cast<float>(w), static_cast<float>(h));
      if (rad > 0.0) path.addEllipse(QPointF(r.x() + s.a * w, r.y() + s.b * h), rad, rad);
      break;
    }
    case host::ClipShape::Kind::Ellipse: {
      const qreal rx = std::max<qreal>(0.0, s.c * w), ry = std::max<qreal>(0.0, s.d * h);
      if (rx > 0.0 && ry > 0.0) path.addEllipse(QPointF(r.x() + s.a * w, r.y() + s.b * h), rx, ry);
      break;
    }
    case host::ClipShape::Kind::Polygon:
      path.setFillRule(Qt::OddEvenFill);
      if (s.points.size() >= 3u) {
        path.moveTo(r.x() + s.points[0].first * w, r.y() + s.points[0].second * h);
        for (size_t i = 1u; i < s.points.size(); ++i) path.lineTo(r.x() + s.points[i].first * w, r.y() + s.points[i].second * h);
        path.closeSubpath();
      }
      break;
    default: path.addRect(r); break;
  }
  return path;
}

QPainterPath box_shape_path(const QRectF& box, std::span<const uint8_t> bytes, float inset_px) {
  QPainterPath path;
  path.setFillRule(Qt::OddEvenFill);
  if (bytes.empty() || !(box.width() > 0.0) || !(box.height() > 0.0)) return path;
  (void)host::resolve_box_shape(
      bytes, static_cast<float>(box.x()), static_cast<float>(box.y()), static_cast<float>(box.width()),
      static_cast<float>(box.height()), inset_px, [&](uint8_t verb, const float* c) {
        switch (verb) {
          case NV_PATH_VERB_MOVE_TO: path.moveTo(c[0], c[1]); break;
          case NV_PATH_VERB_LINE_TO: path.lineTo(c[0], c[1]); break;
          case NV_PATH_VERB_CUBIC_TO: path.cubicTo(c[0], c[1], c[2], c[3], c[4], c[5]); break;
          case NV_PATH_VERB_CLOSE: path.closeSubpath(); break;
          default: break;
        }
      });
  return path;
}

namespace {

std::optional<QBrush> background_brush(const QRectF& box, const BoxVisual& v) {
  if (v.has_gradient_background()) {
    const host::BackgroundFill& f = *v.background_fill;
    if (f.kind == host::BackgroundFill::Kind::Linear) {
      constexpr double kDegToRad = 3.14159265358979323846 / 180.0;
      const double rad = static_cast<double>(f.angle_deg) * kDegToRad;
      const double dx = std::sin(rad), dy = -std::cos(rad);
      const double half = 0.5 * (std::abs(box.width() * dx) + std::abs(box.height() * dy));
      const QPointF center = box.center();
      QLinearGradient grad(QPointF(center.x() - dx * half, center.y() - dy * half),
                           QPointF(center.x() + dx * half, center.y() + dy * half));
      for (const auto& s : f.stops) grad.setColorAt(std::clamp<qreal>(s.offset, 0.0, 1.0), qcolor(s.color));
      return QBrush(grad);
    }
    if (f.kind == host::BackgroundFill::Kind::Radial) {
      const QPointF center(box.x() + static_cast<qreal>(f.center_x) * box.width(),
                           box.y() + static_cast<qreal>(f.center_y) * box.height());
      const qreal radius = std::max<qreal>(1e-3, static_cast<qreal>(f.radius) * std::max(box.width(), box.height()) * 0.5);
      QRadialGradient grad(center, radius);
      for (const auto& s : f.stops) grad.setColorAt(std::clamp<qreal>(s.offset, 0.0, 1.0), qcolor(s.color));
      return QBrush(grad);
    }
  }
  if (v.background.alpha() > 0) return QBrush(v.background);
  return std::nullopt;
}

QPainterPath box_outline_or_clip_path(const QRectF& box, const BoxVisual& v) {
  return v.has_border_shape() ? box_shape_path(box, v.border_shape_bytes, 0.0f)
                              : rounded_path(box, v.radius, v.corner_curve);
}

}  // namespace

void paint_fading_edges(QPainter& p, const QRectF& vp, uint8_t axes, float len, QPointF scroll, QSizeF content) {
  if (!(len > 0.0f) || !(vp.width() > 0.0) || !(vp.height() > 0.0)) return;
  const bool ax = axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH;
  const bool ay = axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH;
  const host::ScrollFadingStops stops = host::resolve_scroll_fading_stops(
      static_cast<float>(scroll.x()), static_cast<float>(scroll.y()),
      static_cast<float>(content.width()), static_cast<float>(content.height()),
      static_cast<float>(vp.width()), static_cast<float>(vp.height()), len, ax, ay);
  auto apply_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
    QLinearGradient grad(vp.topLeft(), horiz ? vp.topRight() : vp.bottomLeft());
    for (int k = 0; k < 4; ++k) grad.setColorAt(st.positions[k], QColor(0, 0, 0, static_cast<int>(st.alphas[k] * 255.0f)));
    p.save();
    p.setCompositionMode(QPainter::CompositionMode_DestinationIn);
    p.fillRect(vp, grad);
    p.restore();
  };
  if (stops.y) apply_axis(*stops.y, false);
  if (stops.x) apply_axis(*stops.x, true);
}

void paint_box_background(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (box.width() <= 0.0 || box.height() <= 0.0) return;
  if (const auto brush = background_brush(box, v)) {
    const QPainterPath shape = box_outline_or_clip_path(box, v);
    if (!shape.isEmpty()) {
      p.save();
      p.setRenderHint(QPainter::Antialiasing, true);
      p.fillPath(shape, *brush);
      p.restore();
    }
  }
  if (!v.has_inset_shadow()) return;
  // CSS: inset shadows are cast inside the padding box (the border box minus the border).
  const qreal bw = v.has_border() ? std::min(v.border_width, std::min(box.width(), box.height()) * 0.5) : 0.0;
  if (v.has_border_shape()) {
    const QPainterPath inner = box_shape_path(box, v.border_shape_bytes, static_cast<float>(bw));
    if (inner.isEmpty()) return;
    p.save();
    p.setClipPath(inner, Qt::IntersectClip);
    paint_inset_shadows(p, box.adjusted(bw, bw, -bw, -bw), 0.0, v.shadows);
    p.restore();
    return;
  }
  paint_inset_shadows(p, box.adjusted(bw, bw, -bw, -bw), std::max(0.0, v.radius - bw), v.shadows);
}

void paint_box_border(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (!v.has_border()) return;
  const qreal bw = std::min(v.border_width, std::min(box.width(), box.height()) * 0.5);
  if (bw <= 0.0) return;
  if (v.has_border_shape()) {
    const QPainterPath outer = box_shape_path(box, v.border_shape_bytes, 0.0f);
    if (outer.isEmpty()) return;
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(outer, Qt::IntersectClip);
    QPen pen(v.border_color, 2.0 * bw);
    pen.setJoinStyle(Qt::RoundJoin);
    p.setPen(pen);
    p.setBrush(Qt::NoBrush);
    p.drawPath(outer);
    p.restore();
    return;
  }
  // Fill the ring between the outer and the inner rounded rect (CSS border geometry).
  const QRectF inner = box.adjusted(bw, bw, -bw, -bw);
  QPainterPath ring = rounded_path(box, v.radius, v.corner_curve);
  if (inner.width() > 0.0 && inner.height() > 0.0) {
    ring = ring.subtracted(rounded_path(inner, std::max(0.0, v.radius - bw), v.corner_curve));
  }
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
  if (v.has_border_shape()) {
    const float ow = static_cast<float>(v.outline_width);
    const float off = std::isfinite(v.outline_offset) ? static_cast<float>(v.outline_offset) : 0.0f;
    const QPainterPath outer = box_shape_path(box, v.border_shape_bytes, -(off + ow));
    if (outer.isEmpty()) return;
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setClipPath(outer, Qt::IntersectClip);
    QPen pen(v.outline_color, 2.0 * v.outline_width);
    pen.setJoinStyle(Qt::RoundJoin);
    p.setPen(pen);
    p.setBrush(Qt::NoBrush);
    p.drawPath(outer);
    p.restore();
    return;
  }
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
  if (os.radius > 0.0f && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS) {
    p.drawPath(rounded_path(r, os.radius, v.corner_curve));
  } else if (os.radius > 0.0f) {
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
  p.setClipPath(box_outline_or_clip_path(box, n.visual), Qt::IntersectClip);
  p.translate(content.topLeft());
  QtPaintContext ctx{&p};
  const NvLayoutRect local{0.0f, 0.0f, static_cast<float>(content.width()), static_cast<float>(content.height())};
  (void)components->paint_node(ctx, n.node_id, n.primary_slot, n.active_paint, layer, local);
  p.restore();
}

}  // namespace

void paint_node(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  const bool has_clip = n.visual.clip_path && n.visual.clip_path->active();
  if (has_clip) { p.save(); p.setClipPath(clip_shape_path(box, *n.visual.clip_path), Qt::IntersectClip); }
  paint_box_background(p, box, n.visual);
  const QRectF content = n.content_box.translated(box.topLeft());
  const bool has_realizing = components != nullptr && components->has_realizing_paint(n.primary_slot);
  if (!has_realizing) {
    switch (n.content) {
      case NodeContent::Text:
        p.save();
        p.setClipPath(box_outline_or_clip_path(box, n.visual), Qt::IntersectClip);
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
  if (has_clip) p.restore();
}

void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  paint_node_layer(p, box, n, components, host::PaintLayer::Foreground);
}

}  // namespace nv::qt
