// `nve.svg` on Qt (Widgets + Quick share it): flat `nve.res.svg_picture` replayed onto
// `QPainterPath`s and painted with `QPainter::fillPath` / `strokePath`.
#include "NveQtPaint.hpp"

#include <QPainterPath>
#include <QPen>

#include <cmath>

namespace nve::qt {

namespace {

QColor color(svg::SvgColor c) { return QColor(c.r, c.g, c.b, c.a); }

/// `nve::svg::draw_picture` backend: one `QPainterPath` per shape in `viewBox` space.
struct PainterPathBackend {
  QPainter& p;
  QPainterPath path;

  void transform(const svg::Transform& t) {
    p.translate(t.tx, t.ty);
    p.scale(t.scale, t.scale);
  }
  void move_to(float x, float y) { path.moveTo(x, y); }
  void line_to(float x, float y) { path.lineTo(x, y); }
  void quad_to(float cx, float cy, float x, float y) { path.quadTo(cx, cy, x, y); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) { path.cubicTo(c1x, c1y, c2x, c2y, x, y); }
  void close() { path.closeSubpath(); }
  void paint(const svg::Paint& s) {
    if (s.fill) {
      path.setFillRule(s.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
      p.fillPath(path, color(*s.fill));
    }
    if (s.stroke) p.strokePath(path, QPen(color(*s.stroke), s.stroke_width, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
    reset();
  }
  void reset() { path.clear(); }
};

}  // namespace

bool paint_svg(QPainter& p, const QRectF& bounds, std::span<const uint8_t> bytes, std::optional<uint32_t> tint) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y())) return false;
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());
  PainterPathBackend backend{p, {}};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                                       tint, backend);
  p.restore();
  return drawn;
}

}  // namespace nve::qt
