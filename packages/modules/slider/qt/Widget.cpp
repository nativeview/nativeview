// `nv.slider` Qt Widgets `NativeViewComponent` plugin (`QSlider` + child-deferral container).
#include <nv/slider/qt/component.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QSignalBlocker>
#include <QSlider>
#include <QString>
#include <QWidget>

#include <algorithm>
#include <array>
#include <cmath>
#include <memory>
#include <unordered_map>

namespace nv::slider_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::slider::SliderResolvedState;

QString slider_style_sheet(const SliderResolvedState& s) {
  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  // `tint` is applied via `QPalette::Accent` so native groove/handle rendering stays intact.
  const QString props = nv::qt_util::visual_qss_props(s.style.visual_background, std::nullopt,
                                                      s.style.has_visual_border(), s.style.visual_border_width,
                                                      s.style.visual_border_color, s.style.visual_border_radius);
  return props.isEmpty() ? QString() : (QStringLiteral("QSlider {") + props + QStringLiteral(" }"));
}

[[nodiscard]] bool is_slider_nav_key(int key) noexcept {
  switch (key) {
    case Qt::Key_Left:
    case Qt::Key_Right:
    case Qt::Key_Up:
    case Qt::Key_Down:
    case Qt::Key_PageUp:
    case Qt::Key_PageDown:
    case Qt::Key_Home:
    case Qt::Key_End: return true;
    default: return false;
  }
}

class NvSliderWidget;
struct SliderWidgetEntry;
using NvSliderContainer = nv::qt_util::NvForwardingWidget<QWidget, SliderWidgetEntry>;

struct SliderWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvSliderWidget> slider;
  QPointer<NvSliderContainer> container;
  QPalette default_palette;
  bool has_visual_children = false;
  bool syncing = false;
  bool synced = false;
  bool dirty_since_commit = false;
  float last_emitted = 0.0f;
  SliderResolvedState state;
};

class NvSliderWidget final : public nv::qt_util::NvForwardingWidget<QSlider, SliderWidgetEntry> {
 public:
  explicit NvSliderWidget(SliderWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QSlider, SliderWidgetEntry>(entry, parent) {
    setRange(0, nv::slider::kSliderIntRange);
    QObject::connect(this, &QSlider::valueChanged, this, [this](int pos) { on_value_changed(pos); });
    QObject::connect(this, &QSlider::sliderReleased, this, [this]() { on_commit(); });
  }

 protected:
  void keyReleaseEvent(QKeyEvent* event) override {
    const QPointer<NvSliderWidget> self(this);
    const bool nav = event != nullptr && !event->isAutoRepeat() && is_slider_nav_key(event->key());
    NvForwardingWidget<QSlider, SliderWidgetEntry>::keyReleaseEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (nav && entry_->dirty_since_commit) on_commit();
  }

 private:
  void on_value_changed(int pos) {
    const QPointer<NvSliderWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr || entry_->state.effective_disabled()) return;
    const float qv = entry_->state.from_int_pos(pos);
    entry_->last_emitted = qv;
    entry_->dirty_since_commit = true;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
    (void)self;
  }

  void on_commit() {
    const QPointer<NvSliderWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr || entry_->state.effective_disabled()) return;
    const float qv = entry_->dirty_since_commit ? entry_->last_emitted : entry_->state.from_int_pos(value());
    entry_->dirty_since_commit = false;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_COMMIT, words);
    (void)self;
  }
};

class QtWidgetSliderComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetSliderComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::slider::slider_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<SliderWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvSliderContainer(entry.get(), nullptr);
        container->setAttribute(Qt::WA_NoSystemBackground, true);
        container->setAutoFillBackground(false);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* sl = new NvSliderWidget(entry.get(), nullptr);
        entry->default_palette = sl->palette();
        entry->slider = sl;
        entry->widget = sl;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    SliderResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      SliderWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::slider::resolve_slider_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = next;
      e.synced = true;

      if (!e.has_visual_children && !e.slider.isNull()) {
        QSlider& sl = *e.slider;
        const Qt::Orientation want_orient = e.state.vertical ? Qt::Vertical : Qt::Horizontal;
        const int want_pos = e.state.to_int_pos();
        {
          e.syncing = true;
          const QSignalBlocker blocker(&sl);
          if (sl.orientation() != want_orient) sl.setOrientation(want_orient);
          if (sl.minimum() != 0 || sl.maximum() != nv::slider::kSliderIntRange) {
            sl.setRange(0, nv::slider::kSliderIntRange);
          }
          if (sl.value() != want_pos) sl.setValue(want_pos);
          const auto [lo, hi] = e.state.normalized_bounds();
          const double span = static_cast<double>(hi) - static_cast<double>(lo);
          int step_int = nv::slider::kSliderIntRange / 100;
          if (span > 0.0 && std::isfinite(e.state.step) && e.state.step > 0.0f) {
            step_int = std::max(1, static_cast<int>(std::lround((static_cast<double>(e.state.step) / span) *
                                                                static_cast<double>(nv::slider::kSliderIntRange))));
          }
          sl.setSingleStep(step_int);
          sl.setPageStep(std::max(step_int * 10, nv::slider::kSliderIntRange / 10));
          e.syncing = false;
        }
        if (changed) {
          const bool enabled = !e.state.effective_disabled();
          if (sl.isEnabled() != enabled) sl.setEnabled(enabled);
          nv::qt_util::apply_accent_palette(sl, e.default_palette, e.state.tint);
          const QString css = slider_style_sheet(e.state);
          if (sl.styleSheet() != css) sl.setStyleSheet(css);
        }
      } else if (changed) {
        const bool enabled = !e.state.effective_disabled();
        if (e.widget->isEnabled() != enabled) e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto [lo, hi] = e.state.normalized_bounds();
        const float qv = e.state.quantized_value();
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Slider;
          if (!a11y.has_label) s.label = label;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = qv;
          s.orientation =
              static_cast<uint8_t>(e.state.vertical ? NV_ARIA_ORIENTATION_VERTICAL : NV_ARIA_ORIENTATION_HORIZONTAL);
          s.focusable = !e.state.effective_disabled();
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
      nv::qt_util::detach_dual_widget_entry<SliderWidgetEntry, &SliderWidgetEntry::slider,
                                            &SliderWidgetEntry::container>(e.get());
    }
    entries_.clear();
  }

 private:
  void teardown_entry(uint32_t id) {
    nv::qt_util::teardown_widget_entry(entries_, id,
                                       &nv::qt_util::detach_dual_widget_entry<SliderWidgetEntry,
                                                                              &SliderWidgetEntry::slider,
                                                                              &SliderWidgetEntry::container>);
  }

  std::unordered_map<uint32_t, std::unique_ptr<SliderWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_slider_component() {
  return std::make_unique<QtWidgetSliderComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_slider_component() { return nullptr; }
#endif

}  // namespace nv::slider_qt
