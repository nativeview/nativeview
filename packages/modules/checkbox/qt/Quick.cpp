// `nv.checkbox` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem` using `nv::checkbox::compute_checkbox_geometry`).
#include <nv/checkbox/qt/component.hpp>

#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/state.hpp>
#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QColor>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::checkbox_qt {

namespace {

using nv::checkbox::CheckboxResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

class NvQtQuickCheckboxItem final : public QQuickPaintedItem {
 public:
  explicit NvQtQuickCheckboxItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    // Parent `NvQtQuickItem` owns unified pointer picking, hit-testing, and keyboard activation.
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const CheckboxResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvCheckboxState", static_cast<int>(state_.state));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto geom = nv::checkbox::compute_checkbox_geometry(state_.to_paint_entry(), static_cast<float>(box.width()),
                                                              static_cast<float>(box.height()));
    if (!geom) return;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`.
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);
    p->setClipRect(box, Qt::IntersectClip);
    p->translate(box.topLeft());

    const auto to_qcolor = [](host::Rgba c) { return QColor(c.r(), c.g(), c.b(), c.a()); };
    const QRectF rect(geom->box_x, geom->box_y, geom->box_size, geom->box_size);

    if (geom->draw_fill) {
      p->setPen(Qt::NoPen);
      p->setBrush(to_qcolor(geom->fill_color));
      p->drawRoundedRect(rect, geom->radius, geom->radius);
    }
    if (geom->draw_border && geom->border_width > 0.0f) {
      const float half = geom->border_width * 0.5f;
      const QRectF inner(geom->box_x + half, geom->box_y + half, std::max(0.0f, geom->box_size - geom->border_width),
                         std::max(0.0f, geom->box_size - geom->border_width));
      const float ir = std::max(0.0f, geom->radius - half);
      p->setBrush(Qt::NoBrush);
      p->setPen(QPen(to_qcolor(geom->border_color), geom->border_width));
      p->drawRoundedRect(inner, ir, ir);
    }
    if (geom->active) {
      QPen glyph_pen(to_qcolor(geom->glyph_color), geom->glyph_stroke_width, Qt::SolidLine, Qt::RoundCap,
                     Qt::RoundJoin);
      p->setPen(glyph_pen);
      if (geom->is_checked) {
        p->drawLine(QPointF(geom->p0x, geom->p0y), QPointF(geom->p1x, geom->p1y));
        p->drawLine(QPointF(geom->p1x, geom->p1y), QPointF(geom->p2x, geom->p2y));
      } else {
        p->drawLine(QPointF(geom->p0x, geom->p0y), QPointF(geom->p1x, geom->p1y));
      }
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  CheckboxResolvedState state_;
};

class QtQuickCheckboxComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickCheckboxComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_CHECKBOX_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::checkbox::measure_checkbox_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::checkbox::checkbox_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickCheckboxItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    CheckboxResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::checkbox::resolve_checkbox_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::CheckBox;
          if (!a11y.has_label) s.label = label;
          s.checked = next.aria_checked();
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
  std::unordered_map<uint32_t, QPointer<NvQtQuickCheckboxItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_checkbox_component() {
  return std::make_unique<QtQuickCheckboxComponent>();
}

}  // namespace nv::checkbox_qt
