// `nv.button` Qt Widgets `NativeViewComponent` plugin (`QPushButton`).
#include <nv/button/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>

#include <QColor>
#include <QEnterEvent>
#include <QFocusEvent>
#include <QFont>
#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QPushButton>
#include <QString>

#include <algorithm>
#include <cmath>
#include <memory>
#include <string>
#include <unordered_map>
#include <utility>

namespace nv::button_qt {

namespace {

using nv::button::ButtonResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

QString qss_rgba(host::Rgba c) {
  return QStringLiteral("rgba(%1, %2, %3, %4)").arg(c.r()).arg(c.g()).arg(c.b()).arg(c.a());
}

QString qss_px(float v) {
  const double clamped = std::isfinite(v) ? static_cast<double>(std::clamp(v, 0.0f, 10000.0f)) : 0.0;
  return QString::number(clamped, 'f', 2);
}

QString button_style_sheet(const ButtonResolvedState& s, bool has_visual_children) {
  if (has_visual_children) {
    return QStringLiteral("QPushButton { background-color: transparent; border: none; padding: 0px; margin: 0px; }");
  }
  // Host `QGraphicsOpacityEffect` already applies `Visual.opacity`; only apply disabled dim here.
  const float dim = s.disabled_alpha_scale();
  const host::Rgba bg = nv::button::scale_alpha(s.background_color, dim);
  const host::Rgba fg = nv::button::scale_alpha(s.foreground_color, dim);
  const host::Rgba border = nv::button::scale_alpha(s.border_color, dim);
  QString css =
      QStringLiteral("QPushButton { background-color: %1; color: %2; border-radius: %3px; padding: %4px %5px;")
          .arg(bg.a() > 0u ? qss_rgba(bg) : QStringLiteral("transparent"))
          .arg(qss_rgba(fg))
          .arg(qss_px(s.border_radius))
          .arg(qss_px(s.padding_y))
          .arg(qss_px(s.padding_x));
  if (s.has_border() && border.a() > 0u) {
    css += QStringLiteral(" border: %1px solid %2; }").arg(qss_px(s.border_width)).arg(qss_rgba(border));
  } else {
    css += QStringLiteral(" border: none; }");
  }
  return css;
}

class NvPushButton;

struct ButtonEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<NvPushButton> button;
  bool has_visual_children = false;
  bool synced = false;
  ButtonResolvedState state;
};

class NvPushButton final : public QPushButton {
 public:
  explicit NvPushButton(ButtonEntry* entry, QWidget* parent = nullptr) : QPushButton(parent), entry_(entry) {
    connect(this, &QPushButton::clicked, this, [this] {
      if (entry_ == nullptr || entry_->host == nullptr || entry_->state.effective_disabled()) return;
      QtHost* const host = entry_->host;
      const uint32_t id = entry_->id;
      (void)host->simulate_press(id);
    });
  }

  void detach() noexcept { entry_ = nullptr; }

 protected:
  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvPushButton> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull()) return;
    QPushButton::keyPressEvent(event);
  }

  void keyReleaseEvent(QKeyEvent* event) override {
    const QPointer<NvPushButton> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_UP, *event, false);
    }
    if (self.isNull()) return;
    QPushButton::keyReleaseEvent(event);
  }

  void focusInEvent(QFocusEvent* event) override {
    const QPointer<NvPushButton> self(this);
    QPushButton::focusInEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, true);
  }

  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvPushButton> self(this);
    QPushButton::focusOutEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, false);
  }

  void enterEvent(QEnterEvent* event) override {
    const QPointer<NvPushButton> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_ENTER, event->position());
    }
    if (self.isNull()) return;
    QPushButton::enterEvent(event);
  }

  void leaveEvent(QEvent* event) override {
    const QPointer<NvPushButton> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
    }
    if (self.isNull()) return;
    QPushButton::leaveEvent(event);
  }

 private:
  ButtonEntry* entry_;
};

class QtWidgetButtonComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetButtonComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_BUTTON_KEY; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::button::button_subtag(scene, index, false);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<ButtonEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      auto* btn = new NvPushButton(entry.get(), nullptr);
      entry->button = btn;
      entries_[it.id] = std::move(entry);
      *it.handle = btn;
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    ButtonResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->button.isNull()) continue;
      ButtonEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::button::resolve_button_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      if (changed) {
        QPushButton& b = *e.button;
        const bool enabled = !e.state.effective_disabled();
        if (b.isEnabled() != enabled) b.setEnabled(enabled);
        const bool submit = e.state.is_submit();
        if (b.isDefault() != submit) b.setDefault(submit);
        if (b.autoDefault() != submit) b.setAutoDefault(submit);

        if (e.has_visual_children) {
          if (!b.text().isEmpty()) b.setText(QString());
          if (!b.isFlat()) b.setFlat(true);
          b.setPalette(QPalette());
        } else {
          const QString text = nv::qt::scene_string(e.state.display_label());
          if (b.text() != text) b.setText(text);
          const bool flat = e.state.variant == NV_BUTTON_VARIANT_GHOST;
          if (b.isFlat() != flat) b.setFlat(flat);

          QFont font = b.font();
          const int px = std::max(1, static_cast<int>(std::lround(e.state.font_size)));
          font.setPixelSize(px);
          font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(e.state.font_weight, 100, 900)));
          if (b.font() != font) b.setFont(font);

          if (e.state.has_custom_style()) {
            const float dim = e.state.disabled_alpha_scale();
            QPalette pal = b.palette();
            pal.setColor(QPalette::Button, nv::qt::qcolor(nv::button::scale_alpha(e.state.background_color, dim).packed));
            pal.setColor(QPalette::ButtonText,
                         nv::qt::qcolor(nv::button::scale_alpha(e.state.foreground_color, dim).packed));
            b.setPalette(pal);
          } else {
            b.setPalette(QPalette());
          }
        }

        const QString css = button_style_sheet(e.state, e.has_visual_children);
        if (b.styleSheet() != css) b.setStyleSheet(css);
      }

      if (ctx.host != nullptr) {
        bool has_explicit_role = false;
        bool has_explicit_label = false;
        if (const NvNodeRow* row = scene.row(it.index)) {
          if (const host::RowRef a = tables.accessibility.at(it.index, *row); a.present()) {
            has_explicit_role = a.opt_bits(NV_TABLE_ACCESSIBILITY_ROLE).has_value();
            has_explicit_label = !a.str(NV_TABLE_ACCESSIBILITY_LABEL, scene).empty();
          }
        }
        const QString label = nv::qt::scene_string(e.state.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!has_explicit_role) s.role = QAccessible::Button;
          if (!has_explicit_label) s.label = label;
          s.focusable = !e.state.effective_disabled();
          s.activatable = !e.state.effective_disabled();
          s.disabled = e.state.effective_disabled();
          s.busy = e.state.loading;
        });
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  bool focus(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr) return false;
    widget->setFocus(Qt::OtherFocusReason);
    return true;
  }

  void blur(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget != nullptr && widget->hasFocus()) widget->clearFocus();
  }

  void clear() noexcept override {
    for (auto& [id, e] : entries_) detach_entry(e.get());
    entries_.clear();
  }

 private:
  static void detach_entry(ButtonEntry* e) noexcept {
    if (e == nullptr || e->button.isNull()) return;
    e->button->detach();
    e->button->disconnect(e->button.data());
  }

  void teardown_entry(uint32_t id) {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_entry(it->second.get());
    entries_.erase(it);
  }

  std::unordered_map<uint32_t, std::unique_ptr<ButtonEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_button_component() {
  return std::make_unique<QtWidgetButtonComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_button_component() { return nullptr; }
#endif

}  // namespace nv::button_qt
