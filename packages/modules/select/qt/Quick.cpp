// `nv.select` Qt Quick `NativeViewComponent` plugin (`SelectQuickItem` `QQuickPaintedItem` using
// `nv::select::compute_select_geometry` + shared `nv::qt_util::paint_trigger_box_base_qt`).
#include <nv/select/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <QColor>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::select_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::select::SelectResolvedState;

class SelectQuickItem final : public QQuickPaintedItem {
 public:
  explicit SelectQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const SelectResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvSelectIndex", state_.selected_index);
    setProperty("nvSelectText", nv::qt::scene_string(state_.display_text().first));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::select::compute_select_geometry(entry, static_cast<float>(box.width()),
                                                          static_cast<float>(box.height()));
    if (!geom) return;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`;
    // disabled dim composites in a single offscreen layer without overlap darkening.
    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->box.disabled_layer_alpha, [&](QPainter& lp) {
      nv::qt_util::paint_trigger_box_base_qt(lp, geom->box, entry.display_text, entry.style.font_family,
                                             entry.style.font_size, entry.style.font_weight, entry.rtl);

      if (geom->draw_chevron && geom->box.icon_color.a() > 0u) {
        const host::Rgba c = geom->box.icon_color;
        QPen pen(QColor(c.r(), c.g(), c.b(), c.a()), geom->chevron_stroke_width, Qt::SolidLine, Qt::RoundCap,
                 Qt::RoundJoin);
        lp.setBrush(Qt::NoBrush);
        lp.setPen(pen);
        QPainterPath chev;
        chev.moveTo(geom->p0x, geom->p0y);
        chev.lineTo(geom->p1x, geom->p1y);
        chev.lineTo(geom->p2x, geom->p2y);
        lp.drawPath(chev);
      }
    });
  }

 private:
  bool synced_ = false;
  SelectResolvedState state_;
};

class QtQuickSelectComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickSelectComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::select::measure_select_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::select::select_subtag(scene, index);
  }

  void prepare_batch(const host::SceneReader& scene, const host::SceneTables&, const host::TableReader& table,
                     std::span<const uint32_t> dirty_owners, std::span<const uint32_t> detached_owners,
                     std::span<const uint32_t> resource_dirty_owners, host::ResourceBinder& binder,
                     host::ResourceLookup resources, bool full) override {
    options_cache_.prepare_batch(scene, table, dirty_owners, detached_owners, resource_dirty_owners, binder, resources,
                                 full);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new SelectQuickItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      options_cache_.erase(id);
      items_.erase(id);
    }

    SelectResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::select::resolve_select_state(scene, tables, table, it.index, options_cache_.find(it.id), next)) {
        continue;
      }
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        const QString val_text = nv::qt::scene_string(next.selected_label());
        const QString ph = nv::qt::scene_string(next.placeholder);
        const bool enabled = !next.effective_disabled();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::ComboBox;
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
    for (const auto& it : items) {
      options_cache_.erase(it.id);
      items_.erase(it.id);
    }
  }

  void clear() noexcept override {
    options_cache_.clear();
    items_.clear();
  }

 private:
  nv::select::SelectOptionsCache options_cache_;
  std::unordered_map<uint32_t, QPointer<SelectQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_select_component() {
  return std::make_unique<QtQuickSelectComponent>();
}

}  // namespace nv::select_qt
