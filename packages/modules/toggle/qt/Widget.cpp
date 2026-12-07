// `nv.toggle` Qt Widgets `NativeViewComponent` plugin (`QCheckBox` + child-deferral container).
#include <nv/toggle/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/toggle/nv_toggle_tables.generated.h>
#include <nv/toggle/state.hpp>

#include <QCheckBox>
#include <QEnterEvent>
#include <QFocusEvent>
#include <QFont>
#include <QKeyEvent>
#include <QPointer>
#include <QSignalBlocker>
#include <QString>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <memory>
#include <unordered_map>
#include <utility>

namespace nv::toggle_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::qt_util::qss_px;
using nv::qt_util::qss_rgba;
using nv::toggle::ToggleResolvedState;

QString checkbox_style_sheet(const ToggleResolvedState& s) {
  QString css;
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  QString base;
  if (s.visual_background.has_value()) {
    base += QStringLiteral(" background-color: %1;").arg(qss_rgba(*s.visual_background));
  }
  if (s.text_color.has_value()) {
    base += QStringLiteral(" color: %1;").arg(qss_rgba(*s.text_color));
  }
  if (s.has_visual_border()) {
    base += QStringLiteral(" border: %1px solid %2;")
                .arg(qss_px(*s.visual_border_width))
                .arg(qss_rgba(*s.visual_border_color));
  }
  if (s.visual_border_radius.has_value()) {
    base += QStringLiteral(" border-radius: %1px;").arg(qss_px(*s.visual_border_radius));
  }
  if (!base.isEmpty()) {
    css += QStringLiteral("QCheckBox {") + base + QStringLiteral(" }");
  }
  if (s.tint.has_value()) {
    const QString tint = qss_rgba(*s.tint);
    css += QStringLiteral(" QCheckBox::indicator:checked { background-color: %1; border: 1px solid %1; }").arg(tint);
  }
  return css;
}

class NvCheckBox;

struct ToggleWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvCheckBox> checkbox;
  bool has_visual_children = false;
  bool synced = false;
  ToggleResolvedState state;
};

class NvCheckBox final : public QCheckBox {
 public:
  explicit NvCheckBox(ToggleWidgetEntry* entry, QWidget* parent = nullptr) : QCheckBox(parent), entry_(entry) {
    connect(this, &QCheckBox::toggled, this, [this](bool) {
      if (entry_ == nullptr || entry_->host == nullptr || entry_->state.effective_disabled()) return;
      QtHost* const host = entry_->host;
      const uint32_t id = entry_->id;
      (void)host->simulate_press(id);
    });
  }

  void detach() noexcept { entry_ = nullptr; }

 protected:
  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull()) return;
    QCheckBox::keyPressEvent(event);
  }

  void keyReleaseEvent(QKeyEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_UP, *event, false);
    }
    if (self.isNull()) return;
    QCheckBox::keyReleaseEvent(event);
  }

  void focusInEvent(QFocusEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    QCheckBox::focusInEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, true);
  }

  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    QCheckBox::focusOutEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->host != nullptr) entry_->host->forward_native_focus(entry_->id, false);
  }

  void enterEvent(QEnterEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_ENTER, event->position());
    }
    if (self.isNull()) return;
    QCheckBox::enterEvent(event);
  }

  void leaveEvent(QEvent* event) override {
    const QPointer<NvCheckBox> self(this);
    if (entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_hover(entry_->id, NV_INTERACTION_EVENT_POINTER_LEAVE, QPointF());
    }
    if (self.isNull()) return;
    QCheckBox::leaveEvent(event);
  }

 private:
  ToggleWidgetEntry* entry_;
};

class QtWidgetToggleComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetToggleComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_TOGGLE_KEY; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::toggle::toggle_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<ToggleWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new QWidget(nullptr);
        container->setAttribute(Qt::WA_NoSystemBackground, true);
        container->setAutoFillBackground(false);
        entry->widget = container;
      } else {
        auto* cb = new NvCheckBox(entry.get(), nullptr);
        entry->checkbox = cb;
        entry->widget = cb;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    ToggleResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      ToggleWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::toggle::resolve_toggle_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      if (!e.has_visual_children && !e.checkbox.isNull()) {
        QCheckBox& cb = *e.checkbox;
        if (cb.isChecked() != e.state.checked) {
          const QSignalBlocker blocker(&cb);
          cb.setChecked(e.state.checked);
        }
        if (changed) {
          const bool enabled = !e.state.effective_disabled();
          if (cb.isEnabled() != enabled) cb.setEnabled(enabled);
          const QString text = nv::qt::scene_string(e.state.label);
          if (cb.text() != text) cb.setText(text);
          if (e.state.font_size.has_value() || e.state.font_weight.has_value()) {
            QFont font = cb.font();
            if (e.state.font_size.has_value()) {
              font.setPixelSize(std::max(1, static_cast<int>(std::lround(*e.state.font_size))));
            }
            if (e.state.font_weight.has_value()) {
              font.setWeight(static_cast<QFont::Weight>(std::clamp<int>(*e.state.font_weight, 100, 900)));
            }
            if (cb.font() != font) cb.setFont(font);
          }
          const QString css = checkbox_style_sheet(e.state);
          if (cb.styleSheet() != css) cb.setStyleSheet(css);
        }
      } else if (changed) {
        const bool enabled = !e.state.effective_disabled();
        if (e.widget->isEnabled() != enabled) e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::CheckBox;
          if (!a11y.has_label) s.label = label;
          s.checked = static_cast<uint8_t>(e.state.checked ? NV_ARIA_TRI_STATE_TRUE : NV_ARIA_TRI_STATE_FALSE);
          s.focusable = !e.state.effective_disabled();
          s.activatable = !e.state.effective_disabled();
          s.disabled = e.state.effective_disabled();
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
  static void detach_entry(ToggleWidgetEntry* e) noexcept {
    if (e == nullptr || e->checkbox.isNull()) return;
    e->checkbox->detach();
    e->checkbox->disconnect(e->checkbox.data());
  }

  void teardown_entry(uint32_t id) {
    const auto it = entries_.find(id);
    if (it == entries_.end()) return;
    detach_entry(it->second.get());
    entries_.erase(it);
  }

  std::unordered_map<uint32_t, std::unique_ptr<ToggleWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_toggle_component() {
  return std::make_unique<QtWidgetToggleComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_toggle_component() { return nullptr; }
#endif

}  // namespace nv::toggle_qt
