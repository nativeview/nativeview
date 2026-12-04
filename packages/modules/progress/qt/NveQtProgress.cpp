// `nve.progress` on Qt 6 (Widgets + Quick share it): rounded track + determinate / timer /
// indeterminate capsule painted via `QPainter` as a `QtPaintComponent` plugin.
#include <nve/progress/qt/progress_paint_component.hpp>

#include <QPainterPath>

#include <cmath>

namespace nve::progress_qt {

namespace {

class QtProgressPaintComponent final : public nve::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_PROGRESS_DESC.key; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool has_live_paint() const noexcept override { return state_.has_live_nodes(); }
  void invalidate_live_nodes(host::PaintInvalidator invalidator) noexcept override {
    state_.invalidate_live_nodes(invalidator);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::qt::QtPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const progress::ProgressEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return paint_progress(*ctx.painter, QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height),
                          *e, host::current_epoch_seconds());
  }

  void clear() noexcept override { state_.clear(); }

 private:
  progress::ProgressPaintState state_;
};

}  // namespace

bool paint_progress(QPainter& p, const QRectF& bounds, const progress::ProgressEntry& entry, int64_t now_epoch_s) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y())) return false;
  const float w = static_cast<float>(bounds.width());
  const float h = static_cast<float>(bounds.height());
  const std::optional<progress::ProgressBarGeometry> geom = progress::compute_geometry(entry, w, h, now_epoch_s);
  if (!geom) return false;

  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());

  QPainterPath track;
  track.addRoundedRect(QRectF(0.0, geom->bar_y, w, geom->bar_h), geom->radius, geom->radius);
  p.fillPath(track, QColor(geom->track.r(), geom->track.g(), geom->track.b(), geom->track.a()));

  if (geom->has_segment && geom->seg_w > 0.0f) {
    p.setClipPath(track, Qt::IntersectClip);
    QPainterPath seg;
    seg.addRoundedRect(QRectF(geom->seg_x, geom->bar_y, geom->seg_w, geom->bar_h), geom->radius, geom->radius);
    p.fillPath(seg, QColor(geom->fg.r(), geom->fg.g(), geom->fg.b(), geom->fg.a()));
  }

  p.restore();
  return true;
}

std::unique_ptr<nve::qt::QtPaintComponent> make_progress_paint_component() {
  return std::make_unique<QtProgressPaintComponent>();
}

}  // namespace nve::progress_qt
