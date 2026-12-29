// `nv.checkbox` Qt Widgets `NativeViewComponent` plugin (tri-state `QCheckBox` + focusable child-deferral container).
#include <nv/checkbox/qt/component.hpp>

#include <nv/checkbox/nv_checkbox_tables.generated.h>
#include <nv/checkbox/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QCheckBox>
#include <QFont>
#include <QPalette>
#include <QPointer>
#include <QSignalBlocker>
#include <QString>
#include <QWidget>

#include <memory>
#include <unordered_map>

namespace nv::checkbox_qt {

namespace {

using nv::checkbox::CheckboxResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

[[nodiscard]] Qt::CheckState to_qt_check_state(uint8_t state) noexcept {
  switch (nv::checkbox::clamp_checkbox_state(state)) {
    case NV_CHECKBOX_STATE_CHECKED: return Qt::Checked;
    case NV_CHECKBOX_STATE_INDETERMINATE: return Qt::PartiallyChecked;
    default: return Qt::Unchecked;
  }
}

class NvCheckboxWidget;
struct CheckboxWidgetEntry;
using NvCheckboxContainer = nv::qt_util::NvFocusableDeferredContainer<CheckboxWidgetEntry>;

struct CheckboxWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvCheckboxWidget> checkbox;
  QPointer<NvCheckboxContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool synced = false;
  CheckboxResolvedState state;
};

class NvCheckboxWidget final : public nv::qt_util::NvForwardingWidget<QCheckBox, CheckboxWidgetEntry> {
 public:
  explicit NvCheckboxWidget(CheckboxWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QCheckBox, CheckboxWidgetEntry>(entry, parent) {
    setTristate(true);
  }

 protected:
  // Controlled tri-state: forward user activation to Rust (`simulate_press`) without calling
  // `QCheckBox::nextCheckState()` so `sync_batch` remains the single writer of `setCheckState(...)`.
  void nextCheckState() override { nv::qt_util::forward_controlled_check_press(entry_); }
};

class QtWidgetCheckboxComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetCheckboxComponent() override { clear(); }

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

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    nv::qt_util::mount_dual_widget_batch<&CheckboxWidgetEntry::checkbox, &CheckboxWidgetEntry::container>(
        ctx, items, entries_);
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    CheckboxResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      CheckboxWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::checkbox::resolve_checkbox_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      if (!e.has_visual_children && !e.checkbox.isNull()) {
        QCheckBox& cb = *e.checkbox;
        const Qt::CheckState want = to_qt_check_state(e.state.state);
        if (cb.checkState() != want) {
          const QSignalBlocker blocker(&cb);
          cb.setCheckState(want);
        }
        // Always enforce enabled state outside `if (changed)` so `WidgetReconciler::apply_semantics`
        // cannot overwrite `Checkbox::disabled` when only `Accessibility` mutates.
        if (cb.isEnabled() != enabled) cb.setEnabled(enabled);
        if (changed) {
          const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
          if (cb.layoutDirection() != want_dir) cb.setLayoutDirection(want_dir);
          const QString text = nv::qt::scene_string(e.state.label);
          if (cb.text() != text) cb.setText(text);
          nv::qt_util::apply_control_font(cb, e.default_font, e.state.style.font_family, e.state.style.font_size,
                                          e.state.style.font_weight);
          nv::qt_util::apply_accent_palette(cb, e.default_palette, e.state.tint);
          const QString css = nv::qt_util::control_style_sheet(u"QCheckBox", e.state.style);
          if (cb.styleSheet() != css) cb.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::CheckBox;
          if (!a11y.has_label) s.label = label;
          s.checked = e.state.aria_checked();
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
    for (auto& [id, e] : entries_) {
      nv::qt_util::detach_dual_widget_entry<CheckboxWidgetEntry, &CheckboxWidgetEntry::checkbox,
                                            &CheckboxWidgetEntry::container>(e.get());
    }
    entries_.clear();
  }

 private:
  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id,
                                       &nv::qt_util::detach_dual_widget_entry<CheckboxWidgetEntry,
                                                                              &CheckboxWidgetEntry::checkbox,
                                                                              &CheckboxWidgetEntry::container>);
  }

  std::unordered_map<uint32_t, std::unique_ptr<CheckboxWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_checkbox_component() {
  return std::make_unique<QtWidgetCheckboxComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_checkbox_component() { return nullptr; }
#endif

}  // namespace nv::checkbox_qt
