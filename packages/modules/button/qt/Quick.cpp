// `nv.button` Qt Quick `NativeViewComponent` plugin (`QQuickPaintedItem`).
#include <nv/button/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/quick_item.hpp>
#include <nv/qt/text.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>

#include <QColor>
#include <QFont>
#include <QPainter>
#include <QPen>
#include <QPointer>
#include <QQuickPaintedItem>
#include <QString>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::button_qt {

namespace {

using nv::button::ButtonResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtQuickNativeViewComponent;
using nv::qt::QtQuickSyncContext;

class NvQtQuickButtonItem final : public QQuickPaintedItem {
 public:
  NvQtQuickButtonItem(uint32_t id, QQuickItem* parent = nullptr) : QQuickPaintedItem(parent) {
    // Parent `NvQtQuickItem` owns unified pointer picking, hit-testing, and keyboard activation.
    setAcceptedMouseButtons(Qt::NoButton);
    setOpaquePainting(false);
    setProperty("nvNodeId", QVariant::fromValue<qulonglong>(id));
  }

  void sync_state(const ButtonResolvedState& next) {
    if (synced_ && state_ == next) return;
    state_ = next;
    synced_ = true;
    setProperty("nvDisplayText", nv::qt::scene_string(state_.display_label()));
    setProperty("nvButtonVariant", static_cast<int>(state_.variant));
    update();
  }

  void paint(QPainter* p) override {
    if (p == nullptr || !synced_ || state_.defer_to_children()) return;
    const QRectF box = boundingRect();
    const qreal w = box.width();
    const qreal h = box.height();
    if (!(w > 0.0 && h > 0.0)) return;

    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);

    // Host `NvQtQuickItem` already applies `Visual.opacity` via `QQuickItem::setOpacity`.
    const float dim = state_.disabled_alpha_scale();
    const qreal radius = std::min({static_cast<qreal>(state_.border_radius), w * 0.5, h * 0.5});

    if (!state_.overrides.background_color.has_value()) {
      const host::Rgba fill = nv::button::scale_alpha(state_.background_color, dim);
      if (fill.a() > 0u) {
        p->setPen(Qt::NoPen);
        p->setBrush(nv::qt::qcolor(fill.packed));
        p->drawRoundedRect(box, radius, radius);
      }
    }

    if (!(state_.overrides.border_width.has_value() && state_.overrides.border_color.has_value())) {
      const host::Rgba border = nv::button::scale_alpha(state_.border_color, dim);
      if (state_.border_width > 0.0f && border.a() > 0u) {
        const qreal bw = static_cast<qreal>(state_.border_width);
        const qreal half = bw * 0.5;
        const QRectF inset = box.adjusted(half, half, -half, -half);
        if (inset.width() > 0.0 && inset.height() > 0.0) {
          const qreal br = std::max<qreal>(0.0, radius - half);
          QPen pen(nv::qt::qcolor(border.packed), bw);
          p->setPen(pen);
          p->setBrush(Qt::NoBrush);
          p->drawRoundedRect(inset, br, br);
        }
      }
    }

    const host::Rgba fg = nv::button::scale_alpha(state_.foreground_color, dim);
    if (state_.loading) {
      if (fg.a() > 0u) {
        const auto dots = nv::button::compute_loading_dots(static_cast<float>(box.x()), static_cast<float>(box.y()),
                                                           static_cast<float>(w), static_cast<float>(h));
        p->setPen(Qt::NoPen);
        p->setBrush(nv::qt::qcolor(fg.packed));
        for (const float dx : {-dots.spacing, 0.0f, dots.spacing}) {
          p->drawEllipse(QPointF(dots.cx + dx, dots.cy), dots.radius, dots.radius);
        }
      }
    } else if (!state_.label.empty() && fg.a() > 0u) {
      QFont font;
      font.setPixelSize(std::max(1, static_cast<int>(std::lround(state_.font_size))));
      font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(state_.font_weight, 100, 900)));
      p->setFont(font);
      p->setPen(nv::qt::qcolor(fg.packed));
      p->drawText(box, Qt::AlignCenter | Qt::TextSingleLine, nv::qt::scene_string(state_.label));
    }

    p->restore();
  }

 private:
  bool synced_ = false;
  ButtonResolvedState state_;
};

class QtQuickButtonComponent final : public QtQuickNativeViewComponent {
 public:
  ~QtQuickButtonComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::button::button_subtag(scene, index, false);
  }

  void mount_batch(QtQuickSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QQuickItem*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto* item = new NvQtQuickButtonItem(it.id, ctx.root_item);
      items_[it.id] = item;
      *it.handle = item;
    }
  }

  void sync_batch(QtQuickSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QQuickItem*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) forget(id);

    ButtonResolvedState next;
    for (const auto& it : items) {
      const auto iit = items_.find(it.id);
      if (iit == items_.end() || iit->second.isNull()) continue;
      if (!nv::button::resolve_button_state(scene, tables, table, it.index, next)) continue;
      iit->second->sync_state(next);

      if (ctx.host != nullptr) {
        bool has_explicit_role = false;
        bool has_explicit_label = false;
        if (const NvNodeRow* row = scene.row(it.index)) {
          if (const host::RowRef a = tables.accessibility.at(it.index, *row); a.present()) {
            has_explicit_role = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE).has_value();
            has_explicit_label = !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
          }
        }
        const QString label = nv::qt::scene_string(next.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!has_explicit_role) s.role = QAccessible::Button;
          if (!has_explicit_label) s.label = label;
          s.focusable = !next.effective_disabled();
          s.activatable = !next.effective_disabled();
          s.disabled = next.effective_disabled();
          s.busy = next.loading;
        });
      }
    }
  }

  void unmount_batch(QtQuickSyncContext&, std::span<host::UnmountItem<QQuickItem*>> items) override {
    for (const auto& it : items) forget(it.id);
  }

  void clear() noexcept override { items_.clear(); }

 private:
  void forget(uint32_t id) noexcept { items_.erase(id); }

  std::unordered_map<uint32_t, QPointer<NvQtQuickButtonItem>> items_;
};

}  // namespace

std::unique_ptr<QtQuickNativeViewComponent> make_quick_button_component() {
  return std::make_unique<QtQuickButtonComponent>();
}

}  // namespace nv::button_qt
