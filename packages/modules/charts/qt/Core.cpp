// `nv.chart` on Qt 6 (Widgets + Quick share it): Bar/StackedBar/Line/Area/Sparkline/Treemap/
// Heatmap charts rendered via `QPainter` through `nv::charts::draw_chart` as a `QtPaintComponent`.
#include <nv/charts/layout.hpp>
#include <nv/charts/qt/chart.hpp>
#include <nv/charts/qt/paint_component.hpp>

#include <QFont>
#include <QPainterPath>
#include <QPen>

#include <algorithm>
#include <cmath>
#include <limits>
#include <vector>

namespace nv::charts_qt {

namespace {

class QFontCache {
 public:
  [[nodiscard]] const QFont& get(int pixel_size) {
    const int px = std::max(1, pixel_size);
    for (const auto& e : entries_) {
      if (e.px == px) return e.font;
    }
    if (entries_.size() >= 32u) entries_.clear();
    QFont f;
    f.setPixelSize(px);
    entries_.push_back({px, f});
    return entries_.back().font;
  }
  void clear() noexcept { entries_.clear(); }

 private:
  struct Entry { int px = 0; QFont font; };
  std::vector<Entry> entries_;
};

struct QPainterChartBackend {
  QPainter& p;
  QFontCache* font_cache;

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
    const int px = std::max(1, static_cast<int>(std::lround(font_size)));
    if (font_cache != nullptr) {
      p.setFont(font_cache->get(px));
    } else {
      QFont font;
      font.setPixelSize(px);
      p.setFont(font);
    }
    p.setPen(color_of(rgba));
    p.drawText(QRectF(x, y, 240.0, font_size * 1.6), Qt::AlignLeft | Qt::AlignTop | Qt::TextSingleLine,
               QString::fromUtf8(text.data(), static_cast<qsizetype>(text.size())));
  }
};

struct QPainterSaveGuard {
  QPainter& p;
  explicit QPainterSaveGuard(QPainter& painter) : p(painter) { p.save(); }
  ~QPainterSaveGuard() { p.restore(); }
  QPainterSaveGuard(const QPainterSaveGuard&) = delete;
  QPainterSaveGuard& operator=(const QPainterSaveGuard&) = delete;
};

bool paint_chart_impl(QPainter& p, const QRectF& bounds, const charts::ChartSpecModelView& spec,
                      const charts::ChartPalette& palette, charts::ChartLayoutCache* cache, uint64_t spec_generation,
                      QFontCache* font_cache, std::optional<charts::ChartSelection> selected) {
  constexpr double kMaxFloat = static_cast<double>(std::numeric_limits<float>::max());
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y()) || !std::isfinite(bounds.width()) ||
      !std::isfinite(bounds.height()) || bounds.width() <= 0.0 || bounds.height() <= 0.0 ||
      std::abs(bounds.x()) > kMaxFloat || std::abs(bounds.y()) > kMaxFloat ||
      bounds.width() > kMaxFloat || bounds.height() > kMaxFloat ||
      !std::isfinite(bounds.right()) || !std::isfinite(bounds.bottom())) {
    return false;
  }
  QPainterSaveGuard save(p);
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setRenderHint(QPainter::TextAntialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());
  QPainterChartBackend backend{p, font_cache};
  return charts::draw_chart(spec, palette, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                            backend, cache, spec_generation, selected);
}

class QtChartsPaintComponent final : public nv::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHART_DESC.key; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                         invalidator, full);
  }

  bool paint(nv::qt::QtPaintContext& ctx, uint32_t node_id, const NvLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const charts::ChartPaintState::Entry* e = state_.find(node_id);
    if (e == nullptr || !e->decoded_spec) return false;
    return paint_chart_impl(*ctx.painter,
                            QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height),
                            *e->decoded_spec, e->palette, &e->layout_cache, e->spec_generation, &fonts_, e->selected);
  }

  void clear() noexcept override { state_.clear(); }
  void prune_resources() noexcept override { fonts_.clear(); }

 private:
  charts::ChartPaintState state_;
  QFontCache fonts_;
};

}  // namespace

bool paint_chart(QPainter& p, const QRectF& bounds, const charts::ChartSpecModelView& spec,
                 const charts::ChartPalette& palette, charts::ChartLayoutCache* cache, uint64_t spec_generation,
                 std::optional<charts::ChartSelection> selected) {
  return paint_chart_impl(p, bounds, spec, palette, cache, spec_generation, nullptr, selected);
}

bool paint_chart(QPainter& p, const QRectF& bounds, std::span<const uint8_t> spec_bytes,
                 const charts::ChartPalette& palette, std::optional<charts::ChartSelection> selected) {
  const std::optional<charts::ChartSpecModelView> spec = charts::decode_spec_view(spec_bytes);
  if (!spec) return false;
  return paint_chart(p, bounds, *spec, palette, nullptr, 0u, selected);
}

std::unique_ptr<nv::qt::QtPaintComponent> make_charts_paint_component() {
  return std::make_unique<QtChartsPaintComponent>();
}

struct NvChartRenderer::Impl {
  charts::ChartViewState state;
  QFontCache fonts;
};

NvChartRenderer::NvChartRenderer() : impl_(std::make_unique<Impl>()) {}
NvChartRenderer::~NvChartRenderer() = default;

bool NvChartRenderer::set_spec_bytes(std::span<const uint8_t> spec_bytes) {
  return impl_->state.set_spec_bytes(spec_bytes);
}

void NvChartRenderer::set_palette(const charts::ChartPalette& palette) noexcept {
  impl_->state.set_palette(palette);
}

bool NvChartRenderer::set_palette_bytes(std::span<const uint8_t> palette_bytes) {
  return impl_->state.set_palette_bytes(palette_bytes);
}

void NvChartRenderer::set_selected(std::optional<charts::ChartSelection> selected) noexcept {
  impl_->state.set_selected(selected);
}

void NvChartRenderer::clear() noexcept { impl_->state.clear(); }

void NvChartRenderer::prune_resources() noexcept { impl_->fonts.clear(); }

bool NvChartRenderer::has_spec() const noexcept { return impl_->state.has_spec(); }

const charts::ChartPalette& NvChartRenderer::palette() const noexcept { return impl_->state.palette(); }

std::optional<charts::ChartSelection> NvChartRenderer::selected() const noexcept { return impl_->state.selected(); }

bool NvChartRenderer::paint(QPainter& p, const QRectF& bounds) {
  const charts::ChartSpecModelView* spec = impl_->state.spec();
  if (spec == nullptr) return false;
  return paint_chart_impl(p, bounds, *spec, impl_->state.palette(), &impl_->state.layout_cache(),
                          impl_->state.spec_generation(), &impl_->fonts, impl_->state.selected());
}

std::optional<charts::ChartSelection> NvChartRenderer::hit_test(const QRectF& bounds, const QPointF& pos) const {
  if (!std::isfinite(bounds.width()) || !std::isfinite(bounds.height()) || bounds.width() <= 0.0 ||
      bounds.height() <= 0.0) {
    return std::nullopt;
  }
  const double lx = pos.x() - bounds.x();
  const double ly = pos.y() - bounds.y();
  if (!std::isfinite(lx) || !std::isfinite(ly)) return std::nullopt;
  return impl_->state.hit_test(static_cast<float>(bounds.width()), static_cast<float>(bounds.height()),
                               static_cast<float>(lx), static_cast<float>(ly));
}

}  // namespace nv::charts_qt
