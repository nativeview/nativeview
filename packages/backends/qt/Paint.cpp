#include <nv/qt/paint.hpp>

#include <QBrush>
#include <QConicalGradient>
#include <QLinearGradient>
#include <QPaintDevice>
#include <QPen>
#include <QRadialGradient>
#include <QTransform>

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
                     std::vector<uint8_t> clip_path_bytes, std::optional<QColor> background_override,
                     std::vector<uint8_t> border_shape_bytes, std::optional<host::BackgroundFill> background_fill) {
  const host::VisualStyle& v = node.visual;
  BoxVisual out;
  out.background = background_override.value_or(qcolor(v.background));
  out.background_fill = std::move(background_fill);
  out.border_color = qcolor(v.border_color); out.border_width = v.border_width; out.border_style = v.border_style;
  out.resolved_borders = host::resolve_box_borders(v.border_width, v.border_color, v.border_style, nullptr, false);
  out.radius = v.border_radius; out.corner_curve = v.corner_curve;
  out.clip_path_bytes = std::move(clip_path_bytes); out.border_shape_bytes = std::move(border_shape_bytes);
  out.outline_color = qcolor(v.outline_color); out.outline_width = v.outline_width;
  out.outline_offset = v.outline_offset; out.outline_style = v.outline_style;
  out.shadows = std::move(shadows);
  return out;
}

QPainterPath box_shape_path(const QRectF& box, std::span<const uint8_t> bytes, float inset_px) {
  QPainterPath path;
  path.setFillRule(host::box_shape_is_nonzero(bytes) ? Qt::WindingFill : Qt::OddEvenFill);
  if (bytes.empty() || !(box.width() > 0.0) || !(box.height() > 0.0)) return path;
  (void)host::resolve_box_shape(bytes, static_cast<float>(box.x()), static_cast<float>(box.y()),
                                static_cast<float>(box.width()), static_cast<float>(box.height()), inset_px,
                                [&](uint8_t verb, const float* c) {
    if (verb == NV_PATH_VERB_MOVE_TO) path.moveTo(c[0], c[1]);
    else if (verb == NV_PATH_VERB_LINE_TO) path.lineTo(c[0], c[1]);
    else if (verb == NV_PATH_VERB_CUBIC_TO) path.cubicTo(c[0], c[1], c[2], c[3], c[4], c[5]);
    else if (verb == NV_PATH_VERB_CLOSE) path.closeSubpath();
  });
  return path;
}

namespace {

QGradientStops build_qt_stops(const host::BackgroundFill& f, bool reverse) {
  QGradientStops stops;
  stops.reserve(static_cast<qsizetype>(f.stops.size()));
  qreal prev = -1.0;
  auto push = [&](qreal pos, uint32_t rgba) {
    pos = std::clamp<qreal>(pos, 0.0, 1.0);
    if (prev >= 0.0 && pos <= prev) pos = std::min<qreal>(1.0, prev + 1e-5);
    if (prev >= 1.0 - 1e-6 && !stops.isEmpty()) stops.back().first = std::max<qreal>(0.0, 1.0 - 1e-5);
    stops.append(QGradientStop(pos, qcolor(rgba)));
    prev = pos;
  };
  if (reverse) for (auto it = f.stops.rbegin(); it != f.stops.rend(); ++it) push(1.0 - static_cast<qreal>(it->offset), it->color);
  else for (const auto& s : f.stops) push(static_cast<qreal>(s.offset), s.color);
  return stops;
}

std::optional<QBrush> background_brush(const QRectF& box, const BoxVisual& v) {
  if (!(box.width() > 0.0) || !(box.height() > 0.0)) return std::nullopt;
  if (v.has_gradient_background()) {
    const host::BackgroundFill& f = *v.background_fill;
    if (f.kind == host::BackgroundFill::Kind::Linear) {
      QLinearGradient g = make_linear_gradient(box, static_cast<double>(f.angle_deg));
      g.setStops(build_qt_stops(f, false)); return QBrush(g);
    }
    if (f.kind == host::BackgroundFill::Kind::Radial) {
      const qreal rs = std::isfinite(f.radius) ? std::max<qreal>(0.0, static_cast<qreal>(f.radius)) : 1.0;
      const auto br = make_radial_ellipse_brush(box, f.center_x, f.center_y, rs, rs, build_qt_stops(f, false), qcolor(f.stops.back().color));
      if (br && br->style() == Qt::SolidPattern && br->color().alpha() == 0) return std::nullopt;
      return br;
    }
    if (f.kind == host::BackgroundFill::Kind::Conic) {
      QConicalGradient g = make_conic_gradient(box, f.center_x, f.center_y, static_cast<double>(f.start_angle_rad));
      g.setStops(build_qt_stops(f, true)); return QBrush(g);
    }
  }
  return v.background.alpha() > 0 ? std::optional<QBrush>(QBrush(v.background)) : std::nullopt;
}

QPainterPath box_outline_or_clip_path(const QRectF& box, const BoxVisual& v) {
  return v.has_border_shape() ? box_shape_path(box, v.border_shape_bytes, 0.0f) : rounded_path(box, v.radius, v.corner_curve);
}

QPen make_styled_pen(const QColor& color, qreal width, uint8_t style, Qt::PenJoinStyle join = Qt::MiterJoin,
                     qreal dash_width = -1.0, float perimeter = 0.0f, bool has_dash = false,
                     const host::DashPattern& dash = {}) {
  QPen pen(color, width);
  pen.setJoinStyle(join);
  const qreal dw = dash_width > 0.0 ? dash_width : width;
  if (const auto r = host::resolve_dash_with_dot_eps(style, static_cast<float>(dw), perimeter, has_dash, dash)) {
    const qreal denom = std::max<qreal>(width, 1e-3);
    pen.setCapStyle(r->cap == NV_STROKE_CAP_ROUND ? Qt::RoundCap : r->cap == NV_STROKE_CAP_SQUARE ? Qt::SquareCap : Qt::FlatCap);
    pen.setDashPattern({static_cast<qreal>(r->on) / denom, static_cast<qreal>(r->off) / denom});
  }
  return pen;
}

void stroke_box_shape_band(QPainter& p, const QRectF& box, std::span<const uint8_t> bytes, float inset_px,
                           qreal width, const QColor& color, uint8_t style, bool has_dash = false,
                           const host::DashPattern& dash = {}) {
  if (!(width > 0.0) || color.alpha() == 0 || style == NV_BORDER_STYLE_NONE) return;
  if (style == NV_BORDER_STYLE_DOUBLE && width >= static_cast<qreal>(host::kBorderDoubleMinWidth)) {
    const qreal b = width / 3.0;
    stroke_box_shape_band(p, box, bytes, inset_px, b, color, NV_BORDER_STYLE_SOLID);
    stroke_box_shape_band(p, box, bytes, inset_px + static_cast<float>(width - b), b, color, NV_BORDER_STYLE_SOLID);
    return;
  }
  const bool dashed = style == NV_BORDER_STYLE_DASHED || style == NV_BORDER_STYLE_DOTTED;
  if (dashed) {
    const float mid_in = inset_px + static_cast<float>(0.5 * width);
    if (const QPainterPath mid = box_shape_path(box, bytes, mid_in); !mid.isEmpty()) {
      const float perim = host::box_shape_perimeter(bytes, static_cast<float>(box.x()), static_cast<float>(box.y()),
                                                    static_cast<float>(box.width()), static_cast<float>(box.height()), mid_in);
      p.save(); p.setRenderHint(QPainter::Antialiasing, true); p.setBrush(Qt::NoBrush);
      p.setPen(make_styled_pen(color, width, style, Qt::RoundJoin, width, perim, has_dash, dash));
      p.drawPath(mid); p.restore(); return;
    }
  }
  const QPainterPath outer = box_shape_path(box, bytes, inset_px);
  if (outer.isEmpty()) return;
  const float perim = dashed ? host::box_shape_perimeter(bytes, static_cast<float>(box.x()), static_cast<float>(box.y()),
                                                         static_cast<float>(box.width()), static_cast<float>(box.height()), inset_px) : 0.0f;
  p.save(); p.setRenderHint(QPainter::Antialiasing, true); p.setClipPath(outer, Qt::IntersectClip); p.setBrush(Qt::NoBrush);
  p.setPen(make_styled_pen(color, 2.0 * width, style, Qt::RoundJoin, width, perim, has_dash, dash));
  p.drawPath(outer); p.restore();
}

void stroke_ring_band(QPainter& p, const QRectF& box, const BoxVisual& v, qreal expand, qreal width, const QColor& color) {
  if (!(width > 0.0) || color.alpha() == 0) return;
  if (v.has_border_shape()) { stroke_box_shape_band(p, box, v.border_shape_bytes, static_cast<float>(-(expand + width * 0.5)), width, color, NV_BORDER_STYLE_SOLID); return; }
  const QRectF r = box.adjusted(-expand, -expand, expand, expand);
  if (!(r.width() > 0.0 && r.height() > 0.0)) return;
  p.save(); p.setRenderHint(QPainter::Antialiasing, true); p.setBrush(Qt::NoBrush);
  QPen pen(color, width); pen.setJoinStyle(Qt::MiterJoin); p.setPen(pen);
  const qreal rr = v.radius > 0.0 ? std::max<qreal>(0.0, v.radius + expand) : 0.0;
  if (rr > 0.0 && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS) p.drawPath(rounded_path(r, rr, v.corner_curve));
  else if (rr > 0.0) p.drawRoundedRect(r, rr, rr);
  else p.drawRect(r);
  p.restore();
}

void paint_focus_ring(QPainter& p, const QRectF& box, const BoxVisual& v, bool inset_only) {
  if (!v.has_ring() || v.resolved_borders.ring.inset != inset_only) return;
  const host::ResolvedRing& rg = v.resolved_borders.ring;
  const qreal rw = rg.width, off = rg.offset_width > 0.0f ? static_cast<qreal>(rg.offset_width) : 0.0, s = inset_only ? -1.0 : 1.0;
  if (off > 0.0 && (rg.offset_color >> 24u) != 0u) stroke_ring_band(p, box, v, s * (off * 0.5), off, qcolor(rg.offset_color));
  stroke_ring_band(p, box, v, s * (off + rw * 0.5), rw, qcolor(rg.color));
}

void paint_node_layer(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components, host::PaintLayer layer) {
  if (components == nullptr || n.active_paint.empty()) return;
  const host::SlotMask128 mask = layer == host::PaintLayer::Foreground ? components->paint_foreground_mask() : components->paint_before_mask();
  if ((n.active_paint & mask).empty()) return;
  const QRectF content = n.content_box.translated(box.topLeft());
  if (!(content.width() > 0.0 && content.height() > 0.0)) return;
  p.save(); p.setClipPath(box_outline_or_clip_path(box, n.visual), Qt::IntersectClip); p.translate(content.topLeft());
  QtPaintContext ctx{&p};
  (void)components->paint_node(ctx, n.node_id, n.primary_slot, n.active_paint, layer,
                               NvLayoutRect{0.0f, 0.0f, static_cast<float>(content.width()), static_cast<float>(content.height())});
  p.restore();
}

}  // namespace

QLinearGradient make_linear_gradient(const QRectF& box, double angle_deg) {
  const auto gl = host::gradient_line_endpoints(static_cast<float>(box.x()), static_cast<float>(box.y()),
                                                static_cast<float>(box.width()), static_cast<float>(box.height()),
                                                static_cast<float>(angle_deg));
  return QLinearGradient(QPointF(gl[0], gl[1]), QPointF(gl[2], gl[3]));
}

std::optional<QBrush> make_radial_ellipse_brush(const QRectF& box, qreal cx_n, qreal cy_n, qreal rx_s, qreal ry_s,
                                                const QGradientStops& stops, const QColor& fallback_color) {
  if (!(box.width() > 0.0) || !(box.height() > 0.0)) return std::nullopt;
  const QPointF c(box.x() + (std::isfinite(cx_n) ? cx_n : 0.5) * box.width(),
                  box.y() + (std::isfinite(cy_n) ? cy_n : 0.5) * box.height());
  const qreal rx = (std::isfinite(rx_s) ? std::max<qreal>(0.0, rx_s) : 1.0) * box.width() * 0.5;
  const qreal ry = (std::isfinite(ry_s) ? std::max<qreal>(0.0, ry_s) : 1.0) * box.height() * 0.5;
  if (rx <= 1e-6 || ry <= 1e-6) return QBrush(fallback_color);
  const qreal r = std::max(rx, ry);
  QRadialGradient grad(c, r); grad.setStops(stops);
  QBrush brush(grad);
  if (std::abs(rx - ry) > 1e-4 && r > 0.0) {
    QTransform xf; xf.translate(c.x(), c.y()); xf.scale(std::max<qreal>(rx / r, 1e-6), std::max<qreal>(ry / r, 1e-6)); xf.translate(-c.x(), -c.y());
    brush.setTransform(xf);
  }
  return brush;
}

QConicalGradient make_conic_gradient(const QRectF& box, qreal cx_n, qreal cy_n, double start_angle_rad) {
  constexpr double kRadToDeg = 180.0 / 3.14159265358979323846;
  const QPointF c(box.x() + (std::isfinite(cx_n) ? cx_n : 0.5) * box.width(),
                  box.y() + (std::isfinite(cy_n) ? cy_n : 0.5) * box.height());
  qreal qt_angle = std::fmod(90.0 - (std::isfinite(start_angle_rad) ? start_angle_rad : 0.0) * kRadToDeg, 360.0);
  if (qt_angle < 0.0) qt_angle += 360.0;
  return QConicalGradient(c, qt_angle);
}

void paint_fading_edges(QPainter& p, const QRectF& vp, uint8_t axes, float len, QPointF scroll, QSizeF content,
                        bool is_rtl) {
  if (!(len > 0.0f) || !(vp.width() > 0.0) || !(vp.height() > 0.0)) return;
  const auto stops = host::resolve_scroll_fading_stops_rtl(
      static_cast<float>(scroll.x()), static_cast<float>(scroll.y()), static_cast<float>(content.width()),
      static_cast<float>(content.height()), static_cast<float>(vp.width()), static_cast<float>(vp.height()), len,
      axes == NV_SCROLL_AXES_HORIZONTAL || axes == NV_SCROLL_AXES_BOTH,
      axes == NV_SCROLL_AXES_VERTICAL || axes == NV_SCROLL_AXES_BOTH, is_rtl);
  auto apply_axis = [&](const host::FadingEdgeStops& st, bool horiz) {
    QLinearGradient g(vp.topLeft(), horiz ? vp.topRight() : vp.bottomLeft());
    for (int k = 0; k < 4; ++k) g.setColorAt(st.positions[k], QColor(0, 0, 0, static_cast<int>(st.alphas[k] * 255.0f)));
    p.save(); p.setCompositionMode(QPainter::CompositionMode_DestinationIn); p.fillRect(vp, g); p.restore();
  };
  if (stops.y) apply_axis(*stops.y, false);
  if (stops.x) apply_axis(*stops.x, true);
}

void paint_box_background(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (box.width() <= 0.0 || box.height() <= 0.0) return;
  if (const auto brush = background_brush(box, v)) {
    if (const QPainterPath shape = box_outline_or_clip_path(box, v); !shape.isEmpty()) {
      p.save(); p.setRenderHint(QPainter::Antialiasing, true); p.fillPath(shape, *brush); p.restore();
    }
  }
  if (v.has_inset_shadow()) paint_box_inset_shadows(p, box, v);
}

void paint_box_border(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (!v.has_border()) return;
  const qreal hm = std::min(box.width(), box.height()) * 0.5;
  if (v.resolved_borders.is_uniform_border()) {
    const auto& s0 = v.resolved_borders.sides[0];
    const qreal bw = s0.visible() ? std::min<qreal>(s0.width, hm) : 0.0;
    if (!(bw > 0.0)) return;
    if (v.has_border_shape()) {
      stroke_box_shape_band(p, box, v.border_shape_bytes, 0.0f, bw, qcolor(s0.color), s0.style, v.resolved_borders.has_dash, v.resolved_borders.dash);
      return;
    }
    const QColor col = qcolor(s0.color);
    p.save(); p.setRenderHint(QPainter::Antialiasing, true);
    if (s0.style == NV_BORDER_STYLE_SOLID) {
      const QRectF in = box.adjusted(bw, bw, -bw, -bw);
      QPainterPath ring = rounded_path(box, v.radius, v.corner_curve);
      if (in.width() > 0.0 && in.height() > 0.0) ring = ring.subtracted(rounded_path(in, std::max(0.0, v.radius - bw), v.corner_curve));
      p.fillPath(ring, col);
    } else if (s0.style == NV_BORDER_STYLE_DOUBLE && bw >= static_cast<qreal>(host::kBorderDoubleMinWidth)) {
      const qreal b = bw / 3.0;
      p.setBrush(Qt::NoBrush); p.setPen(make_styled_pen(col, b, NV_BORDER_STYLE_SOLID));
      for (const qreal ins : {b * 0.5, bw - b * 0.5}) {
        if (const QRectF r = box.adjusted(ins, ins, -ins, -ins); r.width() > 0.0 && r.height() > 0.0) {
          p.drawPath(rounded_path(r, std::max<qreal>(0.0, v.radius - ins), v.corner_curve));
        }
      }
    } else if (const QRectF r = box.adjusted(bw * 0.5, bw * 0.5, -bw * 0.5, -bw * 0.5); r.width() > 0.0 && r.height() > 0.0) {
      const qreal rr = std::max<qreal>(0.0, v.radius - bw * 0.5);
      const float perim = host::rrect_perimeter(static_cast<float>(r.width()), static_cast<float>(r.height()), static_cast<float>(rr), v.corner_curve);
      p.setBrush(Qt::NoBrush);
      p.setPen(make_styled_pen(col, bw, s0.style, Qt::MiterJoin, bw, perim, v.resolved_borders.has_dash, v.resolved_borders.dash));
      p.drawPath(rounded_path(r, rr, v.corner_curve));
    }
    p.restore(); return;
  }
  qreal ws[4];
  for (int i = 0; i < 4; ++i) ws[i] = v.resolved_borders.sides[static_cast<size_t>(i)].visible() ? std::min<qreal>(v.resolved_borders.sides[static_cast<size_t>(i)].width, hm) : 0.0;
  const qreal x0 = box.left(), y0 = box.top(), x1 = box.right(), y1 = box.bottom();
  const qreal ix0 = x0 + ws[3], iy0 = y0 + ws[0], ix1 = x1 - ws[1], iy1 = y1 - ws[2];
  const QPolygonF traps[4] = {
      QPolygonF({{x0,y0},{x1,y0},{ix1,iy0},{ix0,iy0}}), QPolygonF({{x1,y0},{x1,y1},{ix1,iy1},{ix1,iy0}}),
      QPolygonF({{x0,y1},{x1,y1},{ix1,iy1},{ix0,iy1}}), QPolygonF({{x0,y0},{ix0,iy0},{ix0,iy1},{x0,y1}}),
  };
  p.save(); p.setRenderHint(QPainter::Antialiasing, true);
  if (v.has_border_shape()) {
    const QPainterPath clip = box_shape_path(box, v.border_shape_bytes, 0.0f);
    if (clip.isEmpty()) { p.restore(); return; }
    p.setClipPath(clip, Qt::IntersectClip);
  } else if (v.radius > 0.0) p.setClipPath(rounded_path(box, v.radius, v.corner_curve), Qt::IntersectClip);
  for (int i = 0; i < 4; ++i) {
    const auto& s = v.resolved_borders.sides[static_cast<size_t>(i)];
    const qreal w = ws[i];
    if (!s.visible() || !(w > 0.0)) continue;
    const QColor col = qcolor(s.color);
    auto line = [&](qreal o) {
      if (i == 0) p.drawLine(QPointF(x0, y0 + o), QPointF(x1, y0 + o));
      else if (i == 1) p.drawLine(QPointF(x1 - o, y0), QPointF(x1 - o, y1));
      else if (i == 2) p.drawLine(QPointF(x0, y1 - o), QPointF(x1, y1 - o));
      else p.drawLine(QPointF(x0 + o, y0), QPointF(x0 + o, y1));
    };
    if (s.style == NV_BORDER_STYLE_SOLID || (s.style == NV_BORDER_STYLE_DOUBLE && w < static_cast<qreal>(host::kBorderDoubleMinWidth))) {
      p.setPen(Qt::NoPen); p.setBrush(col); p.drawPolygon(traps[i]);
    } else if (s.style == NV_BORDER_STYLE_DOUBLE) {
      const qreal b = w / 3.0;
      p.setBrush(Qt::NoBrush); p.setPen(make_styled_pen(col, b, NV_BORDER_STYLE_SOLID));
      line(b * 0.5); line(w - b * 0.5);
    } else {
      const float edge = static_cast<float>((i == 0 || i == 2) ? box.width() : box.height());
      p.setBrush(Qt::NoBrush);
      p.setPen(make_styled_pen(col, w, s.style, Qt::MiterJoin, w, edge, v.resolved_borders.has_dash, v.resolved_borders.dash));
      line(w * 0.5);
    }
  }
  p.restore();
}

QMarginsF outer_decoration_margins(const BoxVisual& v) noexcept {
  QMarginsF m = outer_shadow_margins(v.shadows);
  if (const qreal o = v.outline_outset(); o > 0.0) m = {std::max(m.left(), o), std::max(m.top(), o), std::max(m.right(), o), std::max(m.bottom(), o)};
  return m;
}

void paint_box_outline(QPainter& p, const QRectF& box, const BoxVisual& v) {
  if (!v.has_outline()) return;
  if (v.has_border_shape()) {
    const float ow = static_cast<float>(v.outline_width), off = std::isfinite(v.outline_offset) ? static_cast<float>(v.outline_offset) : 0.0f;
    stroke_box_shape_band(p, box, v.border_shape_bytes, -(off + ow), v.outline_width, v.outline_color, v.outline_style);
    return;
  }
  auto stroke_one = [&](qreal ow, qreal off, uint8_t st) {
    const auto os = host::outline_stroke_shape(static_cast<float>(box.x()), static_cast<float>(box.y()), static_cast<float>(box.width()),
                                               static_cast<float>(box.height()), static_cast<float>(v.radius), static_cast<float>(ow), static_cast<float>(off));
    if (os.empty()) return;
    p.save(); p.setRenderHint(QPainter::Antialiasing, true); p.setBrush(Qt::NoBrush);
    const float perim = host::rrect_perimeter(os.width, os.height, os.radius, v.corner_curve);
    p.setPen(make_styled_pen(v.outline_color, os.stroke_width, st, Qt::MiterJoin, os.stroke_width, perim));
    const QRectF r(os.x, os.y, os.width, os.height);
    if (os.radius > 0.0f && v.corner_curve == NV_CORNER_CURVE_CONTINUOUS) p.drawPath(rounded_path(r, os.radius, v.corner_curve));
    else if (os.radius > 0.0f) p.drawRoundedRect(r, os.radius, os.radius);
    else p.drawRect(r);
    p.restore();
  };
  if (v.outline_style == NV_BORDER_STYLE_DOUBLE && v.outline_width >= static_cast<qreal>(host::kBorderDoubleMinWidth)) {
    const qreal b = v.outline_width / 3.0;
    stroke_one(b, v.outline_offset, NV_BORDER_STYLE_SOLID);
    stroke_one(b, v.outline_offset + v.outline_width - b, NV_BORDER_STYLE_SOLID);
  } else stroke_one(v.outline_width, v.outline_offset, v.outline_style);
}

void paint_outer_box_outline(QPainter& p, const QRectF& area, const QRectF& box, const BoxVisual& v) {
  if (v.outline_outset() <= 0.0) return;
  paint_focus_ring(p, box, v, false);
  if (!v.has_outline()) return;
  if (v.outline_offset < 0.0) {
    QPainterPath ext; ext.setFillRule(Qt::OddEvenFill); ext.addRect(area); ext.addRect(box);
    p.save(); p.setClipPath(ext, Qt::IntersectClip); paint_box_outline(p, box, v); p.restore();
    return;
  }
  paint_box_outline(p, box, v);
}

void paint_node(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  const bool has_clip = n.visual.has_clip_path(), has_cutout = is_cutout_mask(n.visual.mask_image_bytes);
  if (has_clip || has_cutout) {
    p.save();
    if (has_clip) p.setClipPath(box_shape_path(box, n.visual.clip_path_bytes), Qt::IntersectClip);
    if (has_cutout) apply_qt_cutout_clip(p, box, n.visual.mask_image_bytes);
  }
  paint_box_background(p, box, n.visual);
  const QRectF content = n.content_box.translated(box.topLeft());
  if (!(components != nullptr && components->has_realizing_paint(n.primary_slot)) && n.content == NodeContent::Text) {
    p.save(); p.setClipPath(box_outline_or_clip_path(box, n.visual), Qt::IntersectClip);
    if (n.live_selection.has_value()) {
      thread_local std::vector<host::TextHighlightSpan> combined;
      combined.assign(n.highlights.begin(), n.highlights.end());
      combined.push_back(*n.live_selection);
      (void)n.text_layout.paint(n.text, n.style, content.width(), &p, content.topLeft(), n.text_formats, combined, n.dark_scheme, n.text_utf8);
    } else {
      (void)n.text_layout.paint(n.text, n.style, content.width(), &p, content.topLeft(), n.text_formats, n.highlights, n.dark_scheme, n.text_utf8);
    }
    p.restore();
  }
  paint_node_layer(p, box, n, components, host::PaintLayer::BeforeBorders);
  paint_box_border(p, box, n.visual);
  if (n.visual.has_inset_ring()) paint_focus_ring(p, box, n.visual, true);
  if (n.visual.has_outline() && n.visual.outline_offset < 0.0) {
    p.save(); p.setClipRect(box, Qt::IntersectClip); paint_box_outline(p, box, n.visual); p.restore();
  }
  if (has_clip || has_cutout) p.restore();
}

void paint_node_foreground(QPainter& p, const QRectF& box, const NodePaint& n, const QtPaintRegistry* components) {
  p.setRenderHint(QPainter::Antialiasing, true);
  const bool has_cutout = is_cutout_mask(n.visual.mask_image_bytes);
  if (has_cutout) { p.save(); apply_qt_cutout_clip(p, box, n.visual.mask_image_bytes); }
  paint_node_layer(p, box, n, components, host::PaintLayer::Foreground);
  if (has_cutout) p.restore();
}

}  // namespace nv::qt
