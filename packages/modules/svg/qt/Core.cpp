// `nv.svg` on Qt 6 (Widgets + Quick share it): flat `nv.res.svg_picture` replayed onto
// `QPainterPath`s and painted with `QPainter::fillPath` / `strokePath` (including linear/radial
// gradients, custom stroke dashes, nested clips, and isolated opacity/blur/drop-shadow layers)
// as a `QtPaintComponent`.
#include <nv/svg/filter.hpp>
#include <nv/svg/paint_state.hpp>
#include <nv/svg/qt/paint_component.hpp>

#include <QBrush>
#include <QImage>
#include <QLinearGradient>
#include <QPainterPath>
#include <QPen>
#include <QRadialGradient>
#include <QTransform>

#include <algorithm>
#include <cmath>
#include <memory>
#include <vector>

namespace nv::svg_qt {

namespace {

QColor color(svg::SvgColor c) { return QColor(c.r, c.g, c.b, c.a); }

QBrush make_gradient_brush(const svg::GradientPaint& g) {
  if (!g.valid() || svg::is_singular_affine(g.transform)) return QBrush();
  if (svg::is_degenerate_gradient(g)) {
    return QBrush(color(g.stops[g.stop_count - 1u].color));
  }
  const QGradient::Spread spread =
      g.spread == svg::SpreadMethod::Reflect
          ? QGradient::ReflectSpread
          : (g.spread == svg::SpreadMethod::Repeat ? QGradient::RepeatSpread : QGradient::PadSpread);
  auto apply_stops = [&](QGradient& grad) {
    grad.setSpread(spread);
    for (uint8_t i = 0u; i < g.stop_count; ++i) {
      grad.setColorAt(static_cast<qreal>(g.stops[i].offset), color(g.stops[i].color));
    }
  };
  QBrush brush;
  if (g.kind == svg::GradientKind::Linear) {
    QLinearGradient grad(g.x1, g.y1, g.x2, g.y2);
    apply_stops(grad);
    brush = QBrush(grad);
  } else {
    QRadialGradient grad(g.cx, g.cy, g.r, g.fx, g.fy, g.fr);
    apply_stops(grad);
    brush = QBrush(grad);
  }
  if (!g.transform.is_identity()) {
    brush.setTransform(QTransform(g.transform.a, g.transform.b, g.transform.c, g.transform.d, g.transform.e,
                                  g.transform.f));
  }
  return brush;
}

struct QtLayerFrame {
  svg::LayerSpec spec{};
  QPainter* parent_p = nullptr;
  std::unique_ptr<QImage> img;
  std::unique_ptr<QPainter> painter;
  int pad_px_x = 0;
  int pad_px_y = 0;
  int width_px = 0;
  int height_px = 0;
};

/// `nv::svg::draw_picture` backend: one `QPainterPath` per shape in `viewBox` space.
struct PainterPathBackend {
  QPainter* p;
  qreal target_w = 0.0;
  qreal target_h = 0.0;
  svg::Transform xform{};
  qreal dev_sx = 1.0;
  qreal dev_sy = 1.0;
  QPainterPath path;
  std::vector<QtLayerFrame> layers;

  void transform(const svg::Transform& t) {
    xform = t;
    const QTransform base = p->transform();
    const qreal sx = std::hypot(base.m11(), base.m12());
    const qreal sy = std::hypot(base.m21(), base.m22());
    dev_sx = (std::isfinite(sx) && sx > 0.01) ? std::clamp(sx, qreal(0.25), qreal(8.0)) : 1.0;
    dev_sy = (std::isfinite(sy) && sy > 0.01) ? std::clamp(sy, qreal(0.25), qreal(8.0)) : 1.0;
    p->translate(t.tx, t.ty);
    p->scale(t.mirror ? -t.scale : t.scale, t.scale);
  }
  void move_to(float x, float y) { path.moveTo(x, y); }
  void line_to(float x, float y) { path.lineTo(x, y); }
  void quad_to(float cx, float cy, float x, float y) { path.quadTo(cx, cy, x, y); }
  void cubic_to(float c1x, float c1y, float c2x, float c2y, float x, float y) { path.cubicTo(c1x, c1y, c2x, c2y, x, y); }
  void close() { path.closeSubpath(); }

  void paint(const svg::ShapePaint& s) {
    if (s.fill || s.fill_gradient) {
      path.setFillRule(s.even_odd ? Qt::OddEvenFill : Qt::WindingFill);
      if (s.fill) {
        p->fillPath(path, color(*s.fill));
      } else if (s.fill_gradient) {
        p->fillPath(path, make_gradient_brush(*s.fill_gradient));
      }
    }
    if (s.has_stroke()) {
      const Qt::PenCapStyle cap = s.stroke_cap == svg::StrokeCap::Butt
                                      ? Qt::FlatCap
                                      : (s.stroke_cap == svg::StrokeCap::Square ? Qt::SquareCap : Qt::RoundCap);
      const Qt::PenJoinStyle join = s.stroke_join == svg::StrokeJoin::Miter
                                        ? Qt::MiterJoin
                                        : (s.stroke_join == svg::StrokeJoin::Bevel ? Qt::BevelJoin : Qt::RoundJoin);
      const QBrush stroke_brush =
          s.stroke ? QBrush(color(*s.stroke)) : make_gradient_brush(*s.stroke_gradient);
      QPen pen(stroke_brush, s.stroke_width, Qt::SolidLine, cap, join);
      if (s.dash.active() && s.stroke_width > 0.0f) {
        // Qt dash lengths and offset are expressed in multiples of pen width.
        const qreal inv_w = 1.0 / static_cast<qreal>(s.stroke_width);
        QList<qreal> pattern;
        pattern.reserve(s.dash.count);
        for (uint8_t i = 0u; i < s.dash.count; ++i) {
          pattern.append(static_cast<qreal>(s.dash.intervals[i]) * inv_w);
        }
        pen.setDashPattern(pattern);
        pen.setDashOffset(static_cast<qreal>(s.dash.offset) * inv_w);
      }
      p->strokePath(path, pen);
    }
    reset();
  }
  void reset() { path.clear(); }

  void push_clip(bool even_odd) {
    p->save();
    path.setFillRule(even_odd ? Qt::OddEvenFill : Qt::WindingFill);
    p->setClipPath(path, Qt::IntersectClip);
    reset();
  }
  void pop_clip() {
    p->restore();
    reset();
  }

  void push_layer(const svg::LayerSpec& spec) {
    const svg::filter::LayerBounds lb = svg::filter::compute_layer_bounds(
        spec, static_cast<double>(target_w), static_cast<double>(target_h), static_cast<double>(dev_sx),
        static_cast<double>(dev_sy), xform.scale);
    const int pad_px_x = lb.pad_px_x;
    const int pad_px_y = lb.pad_px_y;
    const int w_px = lb.width_px;
    const int h_px = lb.height_px;

    auto img = std::make_unique<QImage>(w_px, h_px, QImage::Format_ARGB32_Premultiplied);
    img->fill(Qt::transparent);
    auto child_p = std::make_unique<QPainter>(img.get());
    child_p->setRenderHint(QPainter::Antialiasing, true);
    child_p->translate(static_cast<qreal>(pad_px_x), static_cast<qreal>(pad_px_y));
    child_p->scale(dev_sx, dev_sy);
    child_p->translate(xform.tx, xform.ty);
    child_p->scale(xform.mirror ? -xform.scale : xform.scale, xform.scale);

    QPainter* raw_child = child_p.get();
    layers.push_back(QtLayerFrame{spec, p, std::move(img), std::move(child_p), pad_px_x, pad_px_y, w_px, h_px});
    p = raw_child;
  }

  void pop_layer() {
    if (layers.empty()) return;
    QtLayerFrame frame = std::move(layers.back());
    layers.pop_back();
    frame.painter->end();
    p = frame.parent_p;

    const double scale_px = static_cast<double>(xform.scale) * static_cast<double>(std::max(dev_sx, dev_sy));
    if (frame.spec.has_morphology()) {
      svg::filter::morph_argb32(frame.img->bits(), frame.width_px, frame.height_px,
                                static_cast<int>(frame.img->bytesPerLine()), frame.spec.morph_op,
                                svg::filter::clamp_morph_px(frame.spec.morph_rx, static_cast<double>(xform.scale) * static_cast<double>(dev_sx)),
                                svg::filter::clamp_morph_px(frame.spec.morph_ry, static_cast<double>(xform.scale) * static_cast<double>(dev_sy)));
    }
    if (frame.spec.has_blur()) {
      svg::filter::blur_argb32(frame.img->bits(), frame.width_px, frame.height_px,
                               static_cast<int>(frame.img->bytesPerLine()),
                               svg::filter::clamp_sigma_px(frame.spec.blur_sigma, scale_px));
    }

    QImage* final_img = frame.img.get();
    QImage shadow_img;
    if (frame.spec.has_shadow()) {
      shadow_img = QImage(frame.width_px, frame.height_px, QImage::Format_ARGB32_Premultiplied);
      shadow_img.fill(Qt::transparent);
      const double max_shift = static_cast<double>(svg::filter::kMaxLayerDim) * 2.0;
      const double raw_dx = static_cast<double>(frame.spec.shadow_dx) *
                            static_cast<double>(xform.mirror ? -xform.scale : xform.scale) *
                            static_cast<double>(dev_sx);
      const double raw_dy = static_cast<double>(frame.spec.shadow_dy) * static_cast<double>(xform.scale) *
                            static_cast<double>(dev_sy);
      const float dx_px = std::isfinite(raw_dx) ? static_cast<float>(std::clamp(raw_dx, -max_shift, max_shift)) : 0.0f;
      const float dy_px = std::isfinite(raw_dy) ? static_cast<float>(std::clamp(raw_dy, -max_shift, max_shift)) : 0.0f;
      const float spread_px =
          std::copysign(svg::filter::clamp_morph_px(std::fabs(frame.spec.shadow_spread), scale_px), frame.spec.shadow_spread);
      svg::filter::drop_shadow_argb32(frame.img->constBits(), static_cast<int>(frame.img->bytesPerLine()),
                                      shadow_img.bits(), static_cast<int>(shadow_img.bytesPerLine()), frame.width_px,
                                      frame.height_px, dx_px, dy_px,
                                      svg::filter::clamp_sigma_px(frame.spec.shadow_sigma, scale_px),
                                      frame.spec.shadow_color, spread_px);
      QPainter comp(&shadow_img);
      comp.drawImage(0, 0, *frame.img);
      comp.end();
      final_img = &shadow_img;
    }

    p->save();
    p->scale(xform.mirror ? (-1.0 / xform.scale) : (1.0 / xform.scale), 1.0 / xform.scale);
    p->translate(-xform.tx, -xform.ty);
    p->scale(1.0 / dev_sx, 1.0 / dev_sy);
    p->setOpacity(std::clamp(static_cast<qreal>(frame.spec.opacity), qreal(0.0), qreal(1.0)));
    p->drawImage(QPointF(static_cast<qreal>(-frame.pad_px_x), static_cast<qreal>(-frame.pad_px_y)), *final_img);
    p->restore();
  }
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
  PainterPathBackend backend{&p, std::max(qreal(0.0), bounds.width()), std::max(qreal(0.0), bounds.height()),
                             {}, 1.0, 1.0, {}, {}};
  const bool drawn = svg::draw_picture(bytes, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                                       tint, backend, mirror_horizontal);
  p.restore();
  return drawn;
}

std::unique_ptr<nv::qt::QtPaintComponent> make_svg_paint_component() {
  return std::make_unique<QtSvgPaintComponent>();
}

}  // namespace nv::svg_qt
