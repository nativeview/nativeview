// `nv.stepper` Qt Quick `NativeViewComponent` plugin (`StepperQuickItem` `QQuickPaintedItem`
// using `nv::stepper::compute_stepper_geometry`).
#include <nv/stepper/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>

#include <QColor>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::stepper_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::stepper::StepperResolvedState;

inline QColor to_qcolor(host::Rgba c) noexcept { return QColor(c.r(), c.g(), c.b(), c.a()); }

class StepperQuickItem final : public QQuickPaintedItem {
 public:
  explicit StepperQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const StepperResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvStepperValue", state_.clamped_value());
    setProperty("nvStepperMin", state_.min);
    setProperty("nvStepperMax", state_.max);
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::stepper::compute_stepper_geometry(entry, static_cast<float>(box.width()),
                                                            static_cast<float>(box.height()));
    if (!geom) return;

    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->disabled_layer_alpha, [&](QPainter& lp) {
      if (geom->draw_surface && geom->surface_color.a() > 0u) {
        lp.setPen(Qt::NoPen);
        lp.setBrush(to_qcolor(geom->surface_color));
        lp.drawRoundedRect(QRectF(0.0, 0.0, geom->width, geom->height), geom->radius, geom->radius);
      }
      if (geom->draw_border && geom->border_width > 0.0f && geom->border_color.a() > 0u) {
        const float half = geom->border_width * 0.5f;
        const float ir = std::max(0.0f, geom->radius - half);
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->border_color), geom->border_width));
        lp.drawRoundedRect(QRectF(half, half, std::max(0.0f, geom->width - geom->border_width),
                                  std::max(0.0f, geom->height - geom->border_width)),
                           ir, ir);
      }
      if (geom->draw_divider && geom->divider_color.a() > 0u) {
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->divider_color), geom->border_width, Qt::SolidLine, Qt::FlatCap));
        lp.drawLine(QPointF(geom->mid_x, geom->div_y0), QPointF(geom->mid_x, geom->div_y1));
      }
      if (geom->dec_color.a() > 0u) {
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->dec_color), geom->glyph_stroke_w, Qt::SolidLine, Qt::RoundCap));
        lp.drawLine(QPointF(geom->dec_cx - geom->arm, geom->cy), QPointF(geom->dec_cx + geom->arm, geom->cy));
      }
      if (geom->inc_color.a() > 0u) {
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->inc_color), geom->glyph_stroke_w, Qt::SolidLine, Qt::RoundCap));
        lp.drawLine(QPointF(geom->inc_cx - geom->arm, geom->cy), QPointF(geom->inc_cx + geom->arm, geom->cy));
        lp.drawLine(QPointF(geom->inc_cx, geom->cy - geom->arm), QPointF(geom->inc_cx, geom->cy + geom->arm));
      }
    });
  }

 private:
  bool synced_ = false;
  StepperResolvedState state_;
};

class QtQuickStepperComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickStepperComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_STEPPER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::stepper::measure_stepper_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::stepper::stepper_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new StepperQuickItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    StepperResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::stepper::resolve_stepper_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const auto [lo, hi] = next.normalized_bounds();
        const float cur = next.clamped_value();
        const QString label = nv::qt::scene_string(next.label);
        const QString val_text = nv::qt::scene_string(nv::stepper::format_stepper_value(cur));
        const bool enabled = !next.effective_disabled();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::SpinBox;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = cur;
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
  std::unordered_map<uint32_t, QPointer<StepperQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_stepper_component() {
  return std::make_unique<QtQuickStepperComponent>();
}

}  // namespace nv::stepper_qt
