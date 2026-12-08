// `nv.segmented_control` Qt Quick `NativeViewComponent` plugin (`SegmentedControlQuickItem`
// `QQuickPaintedItem` using `nv::segmented_control::compute_segmented_geometry`).
#include <nv/segmented_control/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/segmented_control/nv_segmented_control_tables.generated.h>
#include <nv/segmented_control/state.hpp>

#include <QColor>
#include <QFont>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::segmented_control_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;
using nv::segmented_control::SegmentedControlResolvedState;

inline QColor to_qcolor(host::Rgba c) noexcept { return QColor(c.r(), c.g(), c.b(), c.a()); }

class SegmentedControlQuickItem final : public QQuickPaintedItem {
 public:
  explicit SegmentedControlQuickItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const SegmentedControlResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvSegmentedIndex", state_.selected_index);
    setProperty("nvSegmentedCount", static_cast<int>(state_.options.size()));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    if (!std::isfinite(box.x()) || !std::isfinite(box.y())) return;
    const auto entry = state_.to_paint_entry();
    const auto geom = nv::segmented_control::compute_segmented_geometry(entry, static_cast<float>(box.width()),
                                                                        static_cast<float>(box.height()));
    if (!geom) return;

    nv::qt_util::paint_with_layer_alpha_qt(p, box, geom->disabled_layer_alpha, [&](QPainter& lp) {
      if (geom->draw_track && geom->track_color.a() > 0u) {
        lp.setPen(Qt::NoPen);
        lp.setBrush(to_qcolor(geom->track_color));
        lp.drawRoundedRect(QRectF(0.0, 0.0, geom->width, geom->height), geom->outer_radius, geom->outer_radius);
      }
      if (geom->draw_border && geom->border_width > 0.0f && geom->border_color.a() > 0u) {
        const float half = geom->border_width * 0.5f;
        const float ir = std::max(0.0f, geom->outer_radius - half);
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->border_color), geom->border_width));
        lp.drawRoundedRect(QRectF(half, half, std::max(0.0f, geom->width - geom->border_width),
                                  std::max(0.0f, geom->height - geom->border_width)),
                           ir, ir);
      }

      // Dividers between adjacent unselected segments.
      if (geom->count > 1u && geom->inner_h > 8.0f && geom->border_color.a() > 0u) {
        const float y0 = geom->inset + geom->inner_h * 0.22f;
        const float y1 = geom->inset + geom->inner_h * 0.78f;
        lp.setBrush(Qt::NoBrush);
        lp.setPen(QPen(to_qcolor(geom->border_color), 1.0));
        for (size_t b = 1u; b < geom->count; ++b) {
          const bool touches =
              geom->selected_visual_slot.has_value() && (*geom->selected_visual_slot == b || *geom->selected_visual_slot + 1u == b);
          if (!touches) {
            const float dx = geom->inset + geom->seg_w * static_cast<float>(b);
            lp.drawLine(QPointF(dx, y0), QPointF(dx, y1));
          }
        }
      }

      // Elevated active selection pill.
      if (geom->selected_visual_slot.has_value() && geom->seg_w > 0.0f && geom->inner_h > 0.0f) {
        const float px = geom->inset + geom->seg_w * static_cast<float>(*geom->selected_visual_slot);
        const float py = geom->inset;
        lp.setPen(Qt::NoPen);
        lp.setBrush(to_qcolor(geom->pill_shadow_color));
        lp.drawRoundedRect(QRectF(px, py + 1.0f, geom->seg_w, geom->inner_h), geom->pill_radius, geom->pill_radius);
        lp.setBrush(to_qcolor(geom->pill_color));
        lp.drawRoundedRect(QRectF(px, py, geom->seg_w, geom->inner_h), geom->pill_radius, geom->pill_radius);
      }

      // Segment labels.
      const int fs_px = std::max(1, static_cast<int>(std::lround(entry.style.font_size.value_or(13.0f))));
      const int base_w = std::clamp<int>(entry.style.font_weight.value_or(500u), 100, 900);
      QFont font;
      if (!entry.style.font_family.empty()) font.setFamily(nv::qt::scene_string(entry.style.font_family));
      font.setPixelSize(fs_px);

      for (size_t i = 0u; i < geom->count; ++i) {
        const auto& opt = entry.options[i];
        if (opt.label.empty() || geom->seg_w <= 2.0f) continue;
        const bool is_sel = geom->selected_index.has_value() && *geom->selected_index == i;
        host::Rgba fg = is_sel ? geom->active_text_color : geom->base_text_color;
        if (opt.disabled && !entry.disabled) {
          fg = host::scale_rgba_alpha(fg, 0.45f);
        }
        if (fg.a() == 0u) continue;
        const auto rc = geom->segment_rect(i);
        const QRectF text_rc(rc.x + 2.0f, 0.0, std::max(0.0f, rc.width - 4.0f), geom->height);
        font.setWeight(static_cast<QFont::Weight>(is_sel ? std::max(base_w, 600) : base_w));
        lp.save();
        lp.setClipRect(text_rc, Qt::IntersectClip);
        lp.setFont(font);
        lp.setPen(to_qcolor(fg));
        lp.drawText(text_rc, Qt::AlignCenter | Qt::TextSingleLine, nv::qt::scene_string(opt.label));
        lp.restore();
      }
    });
  }

 private:
  bool synced_ = false;
  SegmentedControlResolvedState state_;
};

class QtQuickSegmentedControlComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickSegmentedControlComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SEGMENTED_CONTROL_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::segmented_control::measure_segmented_control_leaf(input, options_cache_.find(input.node_id), out_w, out_h);
  }
  [[nodiscard]] bool take_leaf_measure_dirty() noexcept override { return options_cache_.take_layout_dirty(); }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::segmented_control::segmented_control_subtag(scene, index);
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
      auto* item = new SegmentedControlQuickItem(it.id, ctx.root_item);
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

    SegmentedControlResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::segmented_control::resolve_segmented_control_state(scene, tables, table, it.index,
                                                                  options_cache_.find(it.id), next)) {
        continue;
      }
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(next.label);
        const QString val_text = nv::qt::scene_string(next.selected_label());
        const bool enabled = !next.effective_disabled();
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Grouping;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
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
  nv::segmented_control::SegmentedOptionsCache options_cache_;
  std::unordered_map<uint32_t, QPointer<SegmentedControlQuickItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_segmented_control_component() {
  return std::make_unique<QtQuickSegmentedControlComponent>();
}

}  // namespace nv::segmented_control_qt
