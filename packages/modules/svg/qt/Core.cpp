// `nv.svg` on Qt 6 (Widgets + Quick share it): flat `nv.res.svg_picture` replayed onto
// `QPainterPath`s and painted with `QPainter::fillPath` / `strokePath` as a `QtPaintComponent`.
#include <nv/svg/paint_state.hpp>
#include <nv/svg/qt/paint_component.hpp>

#include <QPainterPath>
#include <QPen>

#include <algorithm>
#include <cmath>

namespace nv::svg_qt {

namespace {

QColor color(svg::SvgColor c) { return QColor(c.r, c.g, c.b, c.a); }

/// `nv::svg::draw_picture` backend: one `QPainterPath` per shape in `viewBox` space.
struct PainterPathBackend {
  QPainter& p;
  QPainterPath path;

  void transform(const svg::Transform& t) {
    p.translate(t.tx, t.ty);
    p.scale(t.mirror ? -t.scale : t.scale, t.scale);
  }
  void move_to(float x, float y) { path.moveTo(x, y); }
  void line_to(float x, float y) { path.lineTo(x, y); }
  void quad_to(float cx, float cy, float x, float y) { path.quadTo(cx, cy, x, y); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) { path.cubicTo(c1x, c1y, c2x, c2y, x, y); }
  void close() { path.closeSubpath(); }
  void paint(const svg::ShapePaint& s) {
    if (s.fill) {
      path.setFillRule(s.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
      p.fillPath(path, color(*s.fill));
    }
    if (s.stroke) {
      const Qt::PenCapStyle cap = s.stroke_cap == svg::StrokeCap::Butt
                                      ? Qt::FlatCap
                                      : (s.stroke_cap == svg::StrokeCap::Square ? Qt::SquareCap : Qt::RoundCap);
      const Qt::PenJoinStyle join = s.stroke_join == svg::StrokeJoin::Miter
                                        ? Qt::MiterJoin
                                        : (s.stroke_join == svg::StrokeJoin::Bevel ? Qt::BevelJoin : Qt::RoundJoin);
      p.strokePath(path, QPen(color(*s.stroke), s.stroke_width, Qt::SolidLine, cap, join));
    }
    reset();
  }
  void reset() { path.clear(); }
};

class QtSvgPaintComponent final : public nv::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SVG_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const svg::SvgPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->bytes.empty()) return false;
    return paint_svg(*ctx.painter, QRectF(0.0, 0.0, content_rect.width, content_rect.height), e->bytes, e->tint,
                     e->mirror);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  svg::SvgPaintState state_;
};

}  // namespace

bool paint_svg(QPainter& p, const QRectF& bounds, std::span<const uint8_t> bytes, std::optional<uint32_t> tint,
               bool mirror_horizontal) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y())) return false;
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());
  PainterPathBackend backend{p, {}};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                                       tint, backend, mirror_horizontal);
  p.restore();
  return drawn;
}

std::unique_ptr<nv::qt::QtPaintComponent> make_svg_paint_component() {
  return std::make_unique<QtSvgPaintComponent>();
}

}  // namespace nv::svg_qt
