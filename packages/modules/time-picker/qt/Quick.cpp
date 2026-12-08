// `nv.time_picker` Qt Quick `NativeViewComponent` plugin (`TimePickerQuickItem` `QQuickPaintedItem`
// using `nv::time_picker::compute_time_picker_geometry` + `nv::qt_util::paint_trigger_box_base_qt`).
#include <nv/time_picker/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/time_picker/nv_time_picker_tables.generated.h>
#include <nv/time_picker/state.hpp>

#include <QColor>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::time_picker_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::time_picker::TimePickerResolvedState;

class TimePickerQuickItem final : public QQuickPaintedItem {
 public:
  explicit TimePickerQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const TimePickerResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvTimeValue", state_.clamped_value());
    setProperty("nvTimeDisplay",
                nv::qt::scene_string(nv::time_picker::format_display_time_string(
                    state_.clamped_value(), state_.use_24h, state_.include_seconds())));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::time_picker::compute_time_picker_geometry(entry, static_cast<float>(box.width()),
                                                                    static_cast<float>(box.height()));
    if (!geom) return;

    char disp_buf[11]{};
    const auto [disp, is_placeholder] = state_.display_text(disp_buf);
    (void)is_placeholder;

    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->box.disabled_layer_alpha, [&](QPainter& lp) {
      nv::qt_util::paint_trigger_box_base_qt(lp, geom->box, disp, entry.style.font_family, entry.style.font_size,
                                             entry.style.font_weight, entry.rtl);

      if (geom->draw_icon && geom->box.icon_color.a() > 0u) {
        const host::Rgba c = geom->box.icon_color;
        const QColor qc(c.r(), c.g(), c.b(), c.a());
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(qc, geom->clock_stroke_w, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        lp.drawEllipse(QPointF(geom->clock_cx, geom->clock_cy), geom->clock_ring_radius, geom->clock_ring_radius);
        lp.drawLine(QPointF(geom->clock_cx, geom->clock_cy), QPointF(geom->min_hand_x, geom->min_hand_y));
        lp.drawLine(QPointF(geom->clock_cx, geom->clock_cy), QPointF(geom->hour_hand_x, geom->hour_hand_y));
      }
    });
  }

 private:
  bool synced_ = false;
  TimePickerResolvedState state_;
};

class QtQuickTimePickerComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickTimePickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TIME_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::time_picker::measure_time_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::time_picker::time_picker_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new TimePickerQuickItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    TimePickerResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::time_picker::resolve_time_picker_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        const QString val_text = nv::qt::scene_string(
            nv::time_picker::format_display_time_string(next.clamped_value(), next.use_24h, next.include_seconds()));
        const QString ph = nv::qt::scene_string(next.placeholder);
        const bool enabled = !next.effective_disabled();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::EditableText;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
          s.placeholder = ph;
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
  std::unordered_map<uint32_t, QPointer<TimePickerQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_time_picker_component() {
  return std::make_unique<QtQuickTimePickerComponent>();
}

}  // namespace nv::time_picker_qt
