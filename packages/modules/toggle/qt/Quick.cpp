// `nv.toggle` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem` using `nv::toggle::paint_state`).
#include <nv/toggle/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/toggle/nv_toggle_tables.generated.h>
#include <nv/toggle/state.hpp>

#include <QColor>
#include <QPainter>
#include <QPointer>
#include <QQuickPaintedItem>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::toggle_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::toggle::ToggleResolvedState;

class NvQtQuickToggleItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickToggleItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    // Parent `NvQtQuickItem` owns unified pointer picking, hit-testing, and keyboard activation.
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const ToggleResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvToggleChecked", state_.checked);
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto geom = nv::toggle::compute_geometry(state_.to_paint_entry(), static_cast<float>(box.width()),
                                                   static_cast<float>(box.height()));
    if (!geom) return;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`.
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setClipRect(box, Qt::IntersectClip);
    p->translate(box.topLeft());
    p->setPen(Qt::NoPen);

    p->setBrush(QColor(geom->track_color.r(), geom->track_color.g(), geom->track_color.b(), geom->track_color.a()));
    p->drawRoundedRect(QRectF(geom->track_x, geom->track_y, geom->track_w, geom->track_h), geom->radius, geom->radius);

    p->setBrush(QColor(geom->thumb_color.r(), geom->thumb_color.g(), geom->thumb_color.b(), geom->thumb_color.a()));
    p->drawEllipse(QPointF(geom->thumb_cx, geom->thumb_cy), geom->thumb_r, geom->thumb_r);

    p->restore();
  }

 private:
  bool synced_ = false;
  ToggleResolvedState state_;
};

class QtQuickToggleComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickToggleComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::toggle::measure_toggle_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::toggle::toggle_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickToggleItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    ToggleResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::toggle::resolve_toggle_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::CheckBox;
          if (!a11y.has_label) s.label = label;
          s.checked = static_cast<uint8_t>(next.checked ? NV_ARIA_TRI_STATE_TRUE : NV_ARIA_TRI_STATE_FALSE);
          s.focusable = !next.effective_disabled();
          s.activatable = !next.effective_disabled();
          s.disabled = next.effective_disabled();
        });
      }
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) items_.erase(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  std::unordered_map<uint32_t, QPointer<NvQtQuickToggleItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_toggle_component() {
  return std::make_unique<QtQuickToggleComponent>();
}

}  // namespace nv::toggle_qt
