// `nv.slider` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem` using `nv::slider::compute_slider_geometry`).
#include <nv/slider/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <QColor>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::slider_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::slider::SliderResolvedState;

class NvQtQuickSliderItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickSliderItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const SliderResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvSliderValue", static_cast<double>(state_.quantized_value()));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const nv::slider::SliderEntry entry = state_.to_paint_entry();
    const auto geom =
        nv::slider::compute_slider_geometry(entry, static_cast<float>(box.width()), static_cast<float>(box.height()));
    if (!geom) return;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`.
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setClipRect(box, Qt::IntersectClip);
    p->translate(box.topLeft());

    p->setPen(Qt::NoPen);
    if (geom->draw_inactive) {
      p->setBrush(qt::qcolor(geom->track_color));
      p->drawRoundedRect(QRectF(geom->inactive_x, geom->inactive_y, geom->inactive_w, geom->inactive_h),
                         geom->rail_radius, geom->rail_radius);
    }
    if (geom->draw_fill) {
      p->save();
      if (entry.is_fluid()) {
        QPainterPath clip_path;
        clip_path.addRoundedRect(QRectF(geom->track_x, geom->track_y, geom->track_w, geom->track_h), geom->rail_radius,
                                 geom->rail_radius);
        p->setClipPath(clip_path, Qt::IntersectClip);
      }
      p->setBrush(qt::qcolor(geom->fill_color));
      const float fill_r = entry.is_fluid() ? 0.0f : geom->rail_radius;
      p->drawRoundedRect(QRectF(geom->fill_x, geom->fill_y, geom->fill_w, geom->fill_h), fill_r, fill_r);
      p->restore();
    }
    if (entry.tick_count >= 2u && geom->tick_radius > 0.0f) {
      p->setBrush(qt::qcolor(geom->tick_color));
      const uint16_t count = std::min(entry.tick_count, nv::slider::policy_max_rendered_ticks());
      for (uint16_t i = 0u; i < count; ++i) {
        const auto [tx, ty] = nv::slider::slider_tick_center(entry, *geom, i, count);
        p->drawEllipse(QPointF(tx, ty), geom->tick_radius, geom->tick_radius);
      }
    }
    if (geom->draw_thumb) {
      p->setBrush(qt::qcolor(geom->thumb_color));
      p->drawEllipse(QPointF(geom->thumb_cx, geom->thumb_cy), geom->thumb_r, geom->thumb_r);
      if (geom->draw_thumb_border) {
        const float sr = std::max(0.5f, geom->thumb_r - 0.5f);
        p->setBrush(Qt::NoBrush);
        p->setPen(QPen(qt::qcolor(geom->thumb_border_color), 1.0));
        p->drawEllipse(QPointF(geom->thumb_cx, geom->thumb_cy), sr, sr);
      }
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  SliderResolvedState state_;
};

class QtQuickSliderComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickSliderComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::slider::measure_slider_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::slider::slider_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickSliderItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    SliderResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::slider::resolve_slider_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto [lo, hi] = next.normalized_bounds();
        const float qv = next.quantized_value();
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Slider;
          if (!a11y.has_label) s.label = label;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = qv;
          s.orientation =
              static_cast<uint8_t>(next.vertical ? NV_ARIA_ORIENTATION_VERTICAL : NV_ARIA_ORIENTATION_HORIZONTAL);
          const bool enabled = !next.effective_disabled() && !next.has_degenerate_range();
          s.focusable = enabled;
          s.disabled = !enabled;
        });
      }
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) items_.erase(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtQuickSliderItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_slider_component() {
  return std::make_unique<QtQuickSliderComponent>();
}

}  // namespace nv::slider_qt
