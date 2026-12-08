// `nv.color_picker` Qt Widgets `NativeViewComponent` plugin (swatch `QPushButton` launching
// `QColorDialog` + focusable child-deferral container).
#include <nv/color_picker/qt/component.hpp>
#include "Paint.hpp"

#include <nv/color_picker/nv_color_picker_tables.generated.h>
#include <nv/color_picker/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QColor>
#include <QColorDialog>
#include <QPainter>
#include <QPointer>
#include <QPushButton>
#include <QSignalBlocker>
#include <QString>
#include <QWidget>

#include <array>
#include <memory>
#include <unordered_map>

namespace nv::color_picker_qt {

namespace {

using nv::color_picker::ColorPickerResolvedState;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;

[[nodiscard]] host::Rgba from_qcolor(const QColor& c) noexcept {
  return host::rgba_color(static_cast<uint8_t>(c.red()), static_cast<uint8_t>(c.green()),
                          static_cast<uint8_t>(c.blue()), static_cast<uint8_t>(c.alpha()));
}

class NvColorPickerWidget;
struct ColorPickerWidgetEntry;
using NvColorPickerContainer = nv::qt_util::NvFocusableDeferredContainer<ColorPickerWidgetEntry>;

struct ColorPickerWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvColorPickerWidget> button;
  QPointer<NvColorPickerContainer> container;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  ColorPickerResolvedState state;
};

class NvColorPickerWidget final : public nv::qt_util::NvForwardingWidget<QPushButton, ColorPickerWidgetEntry> {
 public:
  explicit NvColorPickerWidget(ColorPickerWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QPushButton, ColorPickerWidgetEntry>(entry, parent) {
    setFlat(true);
    setCursor(Qt::PointingHandCursor);
    QObject::connect(this, &QPushButton::clicked, this, [this]() { open_dialog(); });
  }

  ~NvColorPickerWidget() override { close_dialog(); }

  void detach_all() noexcept {
    close_dialog();
    detach();
  }

  void sync_dialog_state() {
    if (entry_ == nullptr) return;
    setProperty("nvColorRgba", static_cast<uint32_t>(entry_->state.normalized_value().packed));
    setProperty("nvColorHex", nv::qt::scene_string(entry_->state.hex_string()));
    if (entry_->state.effective_disabled()) {
      close_dialog();
    } else if (!dialog_.isNull()) {
      entry_->syncing = true;
      const QSignalBlocker blocker(dialog_.data());
      dialog_->setOption(QColorDialog::ShowAlphaChannel, entry_->state.supports_alpha);
      const QColor want = detail::to_qcolor(entry_->state.normalized_value());
      if (dialog_->currentColor() != want) dialog_->setCurrentColor(want);
      entry_->syncing = false;
    }
    update();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (entry_ == nullptr || !entry_->synced || entry_->state.defer_to_children()) return;
    const QRectF box = rect();
    const auto entry = entry_->state.to_paint_entry();
    const auto geom = nv::color_picker::compute_color_picker_geometry(entry, static_cast<float>(box.width()),
                                                                      static_cast<float>(box.height()));
    if (!geom) return;
    QPainter p(this);
    nv::qt_util::paint_with_layer_alpha_qt(&p, box, geom->disabled_layer_alpha,
                                           [&](QPainter& lp) { detail::paint_color_picker_swatch_qt(lp, *geom, entry); });
  }

 private:
  void close_dialog() noexcept {
    if (!dialog_.isNull()) {
      QColorDialog* dlg = dialog_.data();
      dialog_.clear();
      dlg->disconnect(this);
      dlg->hide();
      dlg->setParent(nullptr);
      dlg->deleteLater();
    }
  }

  void open_dialog() {
    if (entry_ == nullptr || entry_->state.effective_disabled()) return;
    if (dialog_.isNull()) {
      auto* dlg = new QColorDialog(detail::to_qcolor(entry_->state.normalized_value()), this);
      dlg->setObjectName(QStringLiteral("nvColorPickerDialog"));
      dlg->setOption(QColorDialog::DontUseNativeDialog, true);
      dlg->setOption(QColorDialog::ShowAlphaChannel, entry_->state.supports_alpha);
      QObject::connect(dlg, &QColorDialog::currentColorChanged, this,
                       [this](const QColor& c) { on_dialog_color(c, /*commit=*/false); });
      QObject::connect(dlg, &QColorDialog::colorSelected, this,
                       [this](const QColor& c) { on_dialog_color(c, /*commit=*/true); });
      dialog_ = dlg;
    } else {
      sync_dialog_state();
    }
    dialog_->open();
  }

  void on_dialog_color(const QColor& c, bool commit) {
    const QPointer<NvColorPickerWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr || !c.isValid()) return;
    if (entry_->state.effective_disabled()) {
      sync_dialog_state();
      return;
    }
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const uint32_t word = nv::color_picker::encode_color_payload(from_qcolor(c), entry_->state.supports_alpha);
    const std::array<uint32_t, 6> words{word, 0u, 0u, 0u, 0u, 0u};
    const uint8_t ev_id =
        commit ? static_cast<uint8_t>(NV_COLOR_PICKER_EVENT_COMMIT) : static_cast<uint8_t>(NV_COLOR_PICKER_EVENT_CHANGE);
    (void)host->dispatch_table_event(NV_TABLE_COLOR_PICKER_KEY, id, ev_id, words);
    if (!self.isNull() && entry_ != nullptr) sync_dialog_state();
  }

  QPointer<QColorDialog> dialog_;
};

class QtWidgetColorPickerComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetColorPickerComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_COLOR_PICKER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::color_picker::measure_color_picker_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, QWidget* const&) const noexcept override {
    const auto it = entries_.find(node_id);
    return it != entries_.end() && it->second && !it->second->has_visual_children &&
           !it->second->state.effective_disabled();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::color_picker::color_picker_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<ColorPickerWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvColorPickerContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* btn = new NvColorPickerWidget(entry.get(), nullptr);
        entry->button = btn;
        entry->widget = btn;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    ColorPickerResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      ColorPickerWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::color_picker::resolve_color_picker_state(scene, tables, table, it.index, next)) continue;

      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      if (!e.has_visual_children && !e.button.isNull()) {
        NvColorPickerWidget& btn = *e.button;
        btn.sync_dialog_state();
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        if (btn.layoutDirection() != want_dir) btn.setLayoutDirection(want_dir);
        if (btn.isEnabled() != enabled) btn.setEnabled(enabled);
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        const QString hex = nv::qt::scene_string(e.state.hex_string());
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
  static void detach_entry(ColorPickerWidgetEntry* e) noexcept {
    if (e == nullptr) return;
    if (!e->button.isNull()) e->button->detach_all();
    if (!e->container.isNull()) e->container->detach();
  }

  void teardown_entry(uint32_t id) { nv::qt_util::teardown_widget_entry(entries_, id, &detach_entry); }

  std::unordered_map<uint32_t, std::unique_ptr<ColorPickerWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_color_picker_component() {
  return std::make_unique<QtWidgetColorPickerComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_color_picker_component() { return nullptr; }
#endif

}  // namespace nv::color_picker_qt
