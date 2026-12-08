// `nv.date_picker` Qt Quick `NativeViewComponent` plugin (`DatePickerQuickItem` `QQuickPaintedItem`
// using `nv::date_picker::compute_date_picker_geometry` + `nv::qt_util::paint_trigger_box_base_qt`).
#include <nv/date_picker/qt/component.hpp>

#include <nv/date_picker/nv_date_picker_tables.generated.h>
#include <nv/date_picker/state.hpp>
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

namespace nv::date_picker_qt {

namespace {

using nv::date_picker::DatePickerResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

class DatePickerQuickItem final : public QQuickPaintedItem {
 public:
  explicit DatePickerQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const DatePickerResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvDateValue", state_.clamped_value());
    setProperty("nvDateIso", nv::qt::scene_string(nv::date_picker::format_iso_date_string(state_.clamped_value())));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::date_picker::compute_date_picker_geometry(entry, static_cast<float>(box.width()),
                                                                    static_cast<float>(box.height()));
    if (!geom) return;

    char iso_buf[10]{};
    const auto [disp, is_placeholder] = state_.display_text(iso_buf);
    (void)is_placeholder;

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`;
    // disabled dim composites in a single offscreen layer without overlap darkening.
    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->box.disabled_layer_alpha, [&](QPainter& lp) {
      nv::qt_util::paint_trigger_box_base_qt(lp, geom->box, disp, entry.style.font_family, entry.style.font_size,
                                             entry.style.font_weight, entry.rtl);

      if (geom->draw_icon && geom->box.icon_color.a() > 0u) {
        const host::Rgba c = geom->box.icon_color;
        const QColor qc(c.r(), c.g(), c.b(), c.a());
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(qc, geom->stroke_width, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        lp.drawRoundedRect(QRectF(geom->body_x, geom->body_y, geom->body_w, geom->body_h), geom->body_radius,
                           geom->body_radius);
        lp.drawLine(QPointF(geom->body_x, geom->bar_y), QPointF(geom->body_x + geom->body_w, geom->bar_y));
        lp.drawLine(QPointF(geom->ring_lx, geom->ring_top), QPointF(geom->ring_lx, geom->ring_bot));
        lp.drawLine(QPointF(geom->ring_rx, geom->ring_top), QPointF(geom->ring_rx, geom->ring_bot));
        lp.setPen(Qt::NoPen);
        lp.setBrush(qc);
        for (int r = 0; r < 2; ++r) {
          for (int col = 0; col < 2; ++col) {
            lp.drawEllipse(QPointF(geom->dot_x[col], geom->dot_y[r]), geom->dot_r, geom->dot_r);
          }
        }
      }
    });
  }

 private:
  bool synced_ = false;
  DatePickerResolvedState state_;
};

class QtQuickDatePickerComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickDatePickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_DATE_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::date_picker::measure_date_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::date_picker::date_picker_subtag(scene, index);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new DatePickerQuickItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) items_.erase(id);

    DatePickerResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::date_picker::resolve_date_picker_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        const QString val_text = nv::qt::scene_string(nv::date_picker::format_iso_date_string(next.clamped_value()));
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
  std::unordered_map<uint32_t, QPointer<DatePickerQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_date_picker_component() {
  return std::make_unique<QtQuickDatePickerComponent>();
}

}  // namespace nv::date_picker_qt
