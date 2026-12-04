// `nve.toggle` on Qt 6 (Widgets + Quick share it): rounded capsule track + circular thumb painted
// via `QPainter` as a `QtPaintComponent` plugin.
#include <nve/toggle/qt/toggle_paint_component.hpp>

#include <cmath>

namespace nve::toggle_qt {

namespace {

class QtTogglePaintComponent final : public nve::qt::QtPaintComponent {
 public:
  [[nodiscard]] uint64_t table_key() const noexcept override { return NVE_TABLE_TOGGLE_DESC.key; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables& tables, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t>, host::ResourceBinder&, host::ResourceLookup,
                     host::PaintInvalidator invalidator, bool full) override {
    state_.prepare_batch(scene, tables, table, dirty_owners, detached_owners, invalidator, full);
  }

  bool paint(nve::qt::QtPaintContext& ctx, uint32_t node_id, const NveLayoutRect& content_rect) override {
    if (ctx.painter == nullptr) return false;
    const toggle::ToggleEntry* e = state_.find(node_id);
    if (e == nullptr) return false;
    return paint_toggle(*ctx.painter, QRectF(content_rect.x, content_rect.y, content_rect.width, content_rect.height),
                        *e);
  }

  void clear() noexcept override { state_.clear(); }

 private:
  toggle::TogglePaintState state_;
};

}  // namespace

bool paint_toggle(QPainter& p, const QRectF& bounds, const toggle::ToggleEntry& entry) {
  if (!std::isfinite(bounds.x()) || !std::isfinite(bounds.y())) return false;
  const std::optional<toggle::ToggleGeometry> geom =
      toggle::compute_geometry(entry, static_cast<float>(bounds.width()), static_cast<float>(bounds.height()));
  if (!geom) return false;

  p.save();
  p.setRenderHint(QPainter::Antialiasing, true);
  p.setClipRect(bounds, Qt::IntersectClip);
  p.translate(bounds.topLeft());
  p.setPen(Qt::NoPen);

  p.setBrush(QColor(geom->track_color.r(), geom->track_color.g(), geom->track_color.b(), geom->track_color.a()));
  p.drawRoundedRect(QRectF(geom->track_x, geom->track_y, geom->track_w, geom->track_h), geom->radius, geom->radius);

  p.setBrush(QColor(geom->thumb_color.r(), geom->thumb_color.g(), geom->thumb_color.b(), geom->thumb_color.a()));
  p.drawEllipse(QPointF(geom->thumb_cx, geom->thumb_cy), geom->thumb_r, geom->thumb_r);

  p.restore();
  return true;
}

std::unique_ptr<nve::qt::QtPaintComponent> make_toggle_paint_component() {
  return std::make_unique<QtTogglePaintComponent>();
}

}  // namespace nve::toggle_qt
