// `nv.color_picker` Qt Quick `NativeViewComponent` plugin (`ColorPickerQuickItem`
// `QQuickPaintedItem` using `nv::color_picker::compute_color_picker_geometry`).
#include <nv/color_picker/qt/component.hpp>
#include "Paint.hpp"

#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QPainter>
#include <QPointer>
#include <QQuickPaintedItem>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::color_picker_qt {

namespace {

using nv::color_picker::ColorPickerResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

class ColorPickerQuickItem final : public QQuickPaintedItem {
 public:
  explicit ColorPickerQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const ColorPickerResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvColorRgba", static_cast<uint32_t>(state_.normalized_value().packed));
    setProperty("nvColorHex", nv::qt::scene_string(state_.hex_string()));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::color_picker::compute_color_picker_geometry(entry, static_cast<float>(box.width()),
                                                                      static_cast<float>(box.height()));
    if (!geom) return;

    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->disabled_layer_alpha,
                                           [&](QPainter& lp) { detail::paint_color_picker_swatch_qt(lp, *geom, entry); });
  }

 private:
  bool synced_ = false;
  ColorPickerResolvedState state_;
};

class QtQuickColorPickerComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickColorPickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::color_picker::measure_color_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::color_picker::color_picker_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new ColorPickerQuickItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    ColorPickerResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::color_picker::resolve_color_picker_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        const QString hex = nv::qt::scene_string(next.hex_string());
        const bool enabled = !next.effective_disabled();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Button;
          if (!a11y.has_label) s.label = label;
          s.value_text = hex;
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
  std::unordered_map<uint32_t, QPointer<ColorPickerQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_color_picker_component() {
  return std::make_unique<QtQuickColorPickerComponent>();
}

}  // namespace nv::color_picker_qt
