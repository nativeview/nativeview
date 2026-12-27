// `nv.select` Qt Widgets `NativeViewComponent` plugin (`QComboBox` + focusable child-deferral container).
#include <nv/select/qt/component.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/select/nv_select_tables.generated.h>
#include <nv/select/state.hpp>

#include <QApplication>
#include <QComboBox>
#include <QFont>
#include <QPalette>
#include <QPointer>
#include <QSize>
#include <QSignalBlocker>
#include <QStandardItem>
#include <QStandardItemModel>
#include <QString>
#include <QThread>
#include <QWidget>

#include <array>
#include <memory>
#include <string_view>
#include <unordered_map>
#include <vector>

namespace nv::select_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::select::SelectOption;
using nv::select::SelectResolvedState;

QString select_style_sheet(const SelectResolvedState& s) {
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  const QString props = nv::qt_util::visual_qss_props(s.style.visual_background, s.style.text_color,
                                                      s.style.has_visual_border(), s.style.visual_border_width,
                                                      s.style.visual_border_color, s.style.visual_border_radius);
  return props.isEmpty() ? QString() : (QStringLiteral("QComboBox {") + props + QStringLiteral(" }"));
}

class NvSelectWidget;
struct SelectWidgetEntry;
using NvSelectContainer = nv::qt_util::NvFocusableDeferredContainer<SelectWidgetEntry>;

struct SelectWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvSelectWidget> combo;
  QPointer<NvSelectContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  std::vector<SelectOption> synced_options;
  SelectResolvedState state;
};

class NvSelectWidget final : public nv::qt_util::NvForwardingWidget<QComboBox, SelectWidgetEntry> {
 public:
  explicit NvSelectWidget(SelectWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QComboBox, SelectWidgetEntry>(entry, parent) {
    QObject::connect(this, QOverload<int>::of(&QComboBox::activated), this,
                     [this](int index) { on_activated(index); });
  }

  void reconcile_selection() {
    if (entry_ == nullptr) return;
    const auto valid = entry_->state.valid_selected_index();
    const int want = valid.has_value() ? static_cast<int>(*valid) : -1;
    if (currentIndex() != want) {
      entry_->syncing = true;
      const QSignalBlocker blocker(this);
      setCurrentIndex(want);
      entry_->syncing = false;
    }
  }

 private:
  void on_activated(int index) {
    const QPointer<NvSelectWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr) return;
    if (entry_->state.effective_disabled() || index < 0 ||
        static_cast<size_t>(index) >= entry_->state.options.size() ||
        entry_->state.is_option_disabled(static_cast<size_t>(index))) {
      reconcile_selection();
      return;
    }
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::select::encode_select_index(static_cast<size_t>(index)),
                                        0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SELECT_KEY, id, NV_SELECT_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_selection();
  }
};

class QtWidgetSelectComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetSelectComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SELECT_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  /// Sizes the trigger to a real `QComboBox` fitting its placeholder and longest option label, so the
  /// frame matches the style's own combo box height. Off the `QApplication` thread it falls back to
  /// the shared content measure at the last native height.
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::select::measure_native_select_leaf(
        input, native_h_, [&](float& w, float& h) { return probe_native_trigger(input, w, h); }, out_w, out_h);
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

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<SelectWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvSelectContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* cb = new NvSelectWidget(entry.get(), nullptr);
        entry->default_font = cb->font();
        entry->default_palette = cb->palette();
        entry->combo = cb;
        entry->widget = cb;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) {
      options_cache_.erase(id);
      teardown_entry(id);
    }

    SelectResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      SelectWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::select::resolve_select_state(scene, tables, table, it.index, options_cache_.find(it.id), next)) {
        continue;
      }

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      if (!e.has_visual_children && !e.combo.isNull()) {
        NvSelectWidget& cb = *e.combo;
        const bool opts_dirty = (cb.count() != static_cast<int>(e.state.options.size())) ||
                                (e.synced_options != e.state.options);
        {
          e.syncing = true;
          const QSignalBlocker blocker(&cb);
          if (opts_dirty) {
            cb.clear();
            auto* model = qobject_cast<QStandardItemModel*>(cb.model());
            for (size_t i = 0u; i < e.state.options.size(); ++i) {
              const auto& opt = e.state.options[i];
              cb.addItem(nv::qt::scene_string(opt.label));
              if (model != nullptr) {
                if (QStandardItem* row_item = model->item(static_cast<int>(i))) {
                  Qt::ItemFlags flags = row_item->flags();
                  if (opt.disabled) flags &= ~Qt::ItemIsEnabled;
                  else flags |= Qt::ItemIsEnabled;
                  row_item->setFlags(flags);
                }
              }
            }
            e.synced_options = e.state.options;
          }
          const QString ph = nv::qt::scene_string(e.state.placeholder);
          if (cb.placeholderText() != ph) cb.setPlaceholderText(ph);
          const auto valid = e.state.valid_selected_index();
          const int want_idx = valid.has_value() ? static_cast<int>(*valid) : -1;
          if (cb.currentIndex() != want_idx) cb.setCurrentIndex(want_idx);
          const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
          if (cb.layoutDirection() != want_dir) cb.setLayoutDirection(want_dir);
          e.syncing = false;
        }
        // Always enforce enabled state outside `if (changed)` so `WidgetReconciler::apply_semantics`
        // cannot overwrite `Select::disabled` when only `Accessibility` mutates.
        if (cb.isEnabled() != enabled) cb.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_control_font(cb, e.default_font, e.state.style.font_family, e.state.style.font_size,
                                          e.state.style.font_weight);
          nv::qt_util::apply_accent_palette(cb, e.default_palette, e.state.tint);
          const QString css = select_style_sheet(e.state);
          if (cb.styleSheet() != css) cb.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        const QString val_text = nv::qt::scene_string(e.state.selected_label());
        const QString ph = nv::qt::scene_string(e.state.placeholder);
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

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) {
      options_cache_.erase(it.id);
      teardown_entry(it.id);
    }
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
    options_cache_.clear();
    for (auto& [id, e] : entries_) {
      nv::qt_util::detach_dual_widget_entry<SelectWidgetEntry, &SelectWidgetEntry::combo,
                                            &SelectWidgetEntry::container>(e.get());
    }
    entries_.clear();
  }

 private:
  /// `sizeHint()` of the probe `QComboBox` holding every trigger label as an item (it sizes to the
  /// widest). `false` off the `QApplication` thread: Qt Widgets are single-threaded.
  bool probe_native_trigger(const NvLeafMeasureInput& input, float& out_w, float& out_h) const {
    const QCoreApplication* app = QCoreApplication::instance();
    if (qobject_cast<const QApplication*>(app) == nullptr || QThread::currentThread() != app->thread()) return false;
    if (!probe_) {
      probe_ = std::make_unique<QComboBox>();
      probe_->setSizeAdjustPolicy(QComboBox::AdjustToContents);
    }
    QComboBox* probe = probe_.get();
    float size;
    uint16_t weight;
    host::leaf_authored_font_or(input, 0.0f, 0u, size, weight);
    nv::qt_util::apply_control_font(*probe, QApplication::font(probe), {},
                                    size > 0 ? std::optional{size} : std::nullopt,
                                    weight > 0 ? std::optional{weight} : std::nullopt);
    probe->clear();
    nv::select::for_each_trigger_label(input,
                                       [&](std::string_view label) { probe->addItem(nv::qt::scene_string(label)); });
    const QSize hint = probe->sizeHint();
    out_w = static_cast<float>(hint.width());
    out_h = static_cast<float>(hint.height());
    return true;
  }

  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id,
                                       &nv::qt_util::detach_dual_widget_entry<SelectWidgetEntry,
                                                                              &SelectWidgetEntry::combo,
                                                                              &SelectWidgetEntry::container>);
  }

  nv::select::SelectOptionsCache options_cache_;
  std::unordered_map<uint32_t, std::unique_ptr<SelectWidgetEntry>> entries_;
  mutable std::unique_ptr<QComboBox> probe_;
  mutable host::LeafNativeHeight native_h_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_select_component() {
  return std::make_unique<QtWidgetSelectComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_select_component() { return nullptr; }
#endif

}  // namespace nv::select_qt
