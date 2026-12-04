// `nve.chart` on Qt 6 (Widgets + Quick share it): Bar/StackedBar/Line/Area/Sparkline/Treemap/
// Heatmap charts rendered via `QPainter` through `nve::charts::draw_chart` as a `QtPaintComponent`.
#include <nve/charts/chart_layout.hpp>
#include <nve/charts/qt/charts_paint_component.hpp>

#include <QFont>
#include <QPainterPath>
#include <QPen>

#include <algorithm>
#include <cmath>

namespace nve::charts_qt {

namespace {

struct QPainterChartBackend {
  QPainter& p;

  [[nodiscard]] static QColor color_of(uint32_t packed) noexcept {
    const host::Rgba c{packed};
    return QColor(c.r(), c.g(), c.b(), c.a());
  }

  void fill_rrect(float x, float y, float w, float h, float r, uint32_t rgba) {
    p.setPen(Qt::NoPen);
    p.setBrush(color_of(rgba));
    const qreal rr = std::clamp<qreal>(r, 0.0, 0.5 * std::min(w, h));
    p.drawRoundedRect(QRectF(x, y, w, h), rr, rr);
  }

  void stroke_rrect(float x, float y, float w, float h, float r, uint32_t rgba, float lw) {
    p.setBrush(Qt::NoBrush);
    p.setPen(QPen(color_of(rgba), lw));
    const qreal rr = std::clamp<qreal>(r, 0.0, 0.5 * std::min(w, h));
    p.drawRoundedRect(QRectF(x, y, w, h), rr, rr);
  }

  void draw_line(float x0, float y0, float x1, float y1, uint32_t rgba, float lw, bool dashed) {
    QPen pen(color_of(rgba), lw, dashed ? Qt::DashLine : Qt::SolidLine, Qt::RoundCap);
    p.setPen(pen);
    p.drawLine(QPointF(x0, y0), QPointF(x1, y1));
  }

  void fill_circle(float cx, float cy, float r, uint32_t rgba) {
    p.setPen(Qt::NoPen);
    p.setBrush(color_of(rgba));
    p.drawEllipse(QPointF(cx, cy), r, r);
  }

  void draw_polyline(std::span<const charts::Point2f> pts, uint32_t rgba, float lw, bool dashed) {
    if (pts.size() < 2u) return;
    QPainterPath path;
    path.moveTo(pts[0].x, pts[0].y);
    for (size_t i = 1u; i < pts.size(); ++i) path.lineTo(pts[i].x, pts[i].y);
    QPen pen(color_of(rgba), lw, dashed ? Qt::DashLine : Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin);
    p.strokePath(path, pen);
  }

  void fill_polygon(std::span<const charts::Point2f> pts, uint32_t rgba) {
    if (pts.size() < 3u) return;
    QPainterPath path;
    path.moveTo(pts[0].x, pts[0].y);
    for (size_t i = 1u; i < pts.size(); ++i) path.lineTo(pts[i].x, pts[i].y);
    path.closeSubpath();
    p.fillPath(path, color_of(rgba));
  }

  void draw_text(std::string_view text, float x, float y, float font_size, uint32_t rgba) {
    if (text.empty()) return;
    QFont font;
    font.setPixelSize(std::max(1, static_cast<int>(std::lround(font_size))));
    p.setFont(font);
    p.setPen(color_of(rgba));
    p.drawText(QRectF(x, y, 240.0, font_size * 1.6), Qt::AlignLeft | Qt::AlignTop | Qt::TextSingleLine,
               QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())));
  }
};

class QtChartsPaintComponent final : public nve::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nve::qt::QtPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || e->spec_bytes.empty()) return false;
    return paint_chart(*ctx.painter, QRectF(0.0, 0.0, content_rect.width, content_rect.height), e->spec_bytes,
                       e->palette);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  charts::ChartPaintState state_;
};

}  // namespace

bool paint_chart(QPainter& p, const QRectF& bounds, std::span<const uint8_t> spec_bytes,
                 const charts::ChartPalette& palette) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y()) || bounds.width() <= 0.0 || bounds.height() <= 0.0) {
    return false;
  }
  const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
  if (!spec) return false;
  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setRenderHint(QPainter::TextAntialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());
  QPainterChartBackend backend{p};
  const bool drawn =
      charts::draw_chart(*spec, palette, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                         backend);
  p.restore();
  return drawn;
}

std::unique_ptr<nve::qt::QtPaintComponent> make_charts_paint_component() {
  return std::make_unique<QtChartsPaintComponent>();
}

}  // namespace nve::charts_qt
