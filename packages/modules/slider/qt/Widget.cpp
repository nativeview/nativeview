// `nv.slider` Qt Widgets `NativeViewComponent` plugin (`QSlider` + child-deferral container).
#include <nv/slider/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt_component_helpers.hpp>
#include <nv/slider/nv_slider_tables.generated.h>
#include <nv/slider/state.hpp>

#include <QFocusEvent>
#include <QHideEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPalette>
#include <QPointer>
#include <QSignalBlocker>
#include <QSlider>
#include <QString>
#include <QTimer>
#include <QWheelEvent>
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
class NvFluidSliderWidget;
struct SliderWidgetEntry;
using NvSliderContainer = nv::qt_util::NvForwardingWidget<QWidget, SliderWidgetEntry>;

struct SliderWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvSliderWidget> slider;
  QPointer<NvFluidSliderWidget> fluid_slider;
  QPointer<NvSliderContainer> container;
  QPalette default_palette;
  bool has_visual_children = false;
  bool is_fluid = false;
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

  void mouseReleaseEvent(QMouseEvent* event) override {
    const QPointer<NvSliderWidget> self(this);
    QSlider::mouseReleaseEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->dirty_since_commit) on_commit();
  }

  void wheelEvent(QWheelEvent* event) override {
    const QPointer<NvSliderWidget> self(this);
    QSlider::wheelEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->dirty_since_commit) on_commit();
  }

  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvSliderWidget> self(this);
    NvForwardingWidget<QSlider, SliderWidgetEntry>::focusOutEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (entry_->dirty_since_commit) on_commit();
  }

 private:
  void reconcile_position() {
    if (entry_ == nullptr) return;
    const int want_pos = entry_->state.to_int_pos();
    if (value() != want_pos) {
      entry_->syncing = true;
      const QSignalBlocker blocker(this);
      setValue(want_pos);
      entry_->syncing = false;
    }
  }

  void on_value_changed(int pos) {
    const QPointer<NvSliderWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr) return;
    if (entry_->state.effective_disabled() || entry_->state.has_degenerate_range()) {
      reconcile_position();
      return;
    }
    const float qv = entry_->state.from_int_pos(pos);
    entry_->last_emitted = qv;
    entry_->dirty_since_commit = true;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_position();
  }

  void on_commit() {
    const QPointer<NvSliderWidget> self(this);
    if (entry_ == nullptr || entry_->syncing || entry_->host == nullptr || !entry_->dirty_since_commit) return;
    if (entry_->state.effective_disabled() || entry_->state.has_degenerate_range()) {
      entry_->dirty_since_commit = false;
      reconcile_position();
      return;
    }
    const float qv = entry_->last_emitted;
    entry_->dirty_since_commit = false;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_SLIDER_KEY, id, NV_SLIDER_EVENT_COMMIT, words);
    if (!self.isNull() && entry_ != nullptr) reconcile_position();
  }
};

class NvFluidSliderWidget final : public nv::qt_util::NvForwardingWidget<QWidget, SliderWidgetEntry> {
 public:
  explicit NvFluidSliderWidget(SliderWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QWidget, SliderWidgetEntry>(entry, parent) {
    setFocusPolicy(Qt::StrongFocus);
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAutoFillBackground(false);
    anim_timer_.setInterval(16);
    QObject::connect(&anim_timer_, &QTimer::timeout, this, [this]() { step_animation(); });
  }

  void sync_visual() { update(); }

  void cancel_drag(bool emit_reset = true) {
    const QPointer<NvFluidSliderWidget> self(this);
    const bool was_dragging = dragging_;
    const bool had_stretch = std::fabs(stretch_px_) > 1e-3f;
    dragging_ = false;
    if (entry_ != nullptr) entry_->dirty_since_commit = false;
    if (was_dragging || active_t_ > 0.0f || target_active_t_ > 0.0f) {
      set_target_active(0.0f);
    }
    if (had_stretch) {
      stretch_px_ = 0.0f;
      if (emit_reset) emit_stretch(0.0f);
    }
    if (!self.isNull() && (was_dragging || had_stretch)) update();
  }

  void detach() noexcept {
    dragging_ = false;
    stretch_px_ = 0.0f;
    active_t_ = 0.0f;
    target_active_t_ = 0.0f;
    anim_timer_.stop();
    if (entry_ != nullptr) entry_->dirty_since_commit = false;
    NvForwardingWidget<QWidget, SliderWidgetEntry>::detach();
  }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (entry_ == nullptr || !entry_->synced || entry_->state.defer_to_children()) return;
    const nv::slider::SliderEntry paint_entry = entry_->state.to_paint_entry();
    const auto geom = nv::slider::compute_slider_geometry(paint_entry, static_cast<float>(width()),
                                                          static_cast<float>(height()), active_t_, stretch_px_);
    if (!geom) return;

    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);

    if (geom->draw_inactive) {
      p.setBrush(qt::qcolor(geom->track_color));
      p.drawRoundedRect(QRectF(geom->inactive_x, geom->inactive_y, geom->inactive_w, geom->inactive_h),
                        geom->rail_radius, geom->rail_radius);
    }
    if (geom->draw_fill) {
      p.save();
      QPainterPath clip_path;
      clip_path.addRoundedRect(QRectF(geom->track_x, geom->track_y, geom->track_w, geom->track_h), geom->rail_radius,
                               geom->rail_radius);
      p.setClipPath(clip_path, Qt::IntersectClip);
      p.setBrush(qt::qcolor(geom->fill_color));
      p.drawRect(QRectF(geom->fill_x, geom->fill_y, geom->fill_w, geom->fill_h));
      p.restore();
    }
    if (paint_entry.tick_count >= 2u && geom->tick_radius > 0.0f) {
      p.setBrush(qt::qcolor(geom->tick_color));
      const uint16_t count = std::min(paint_entry.tick_count, nv::slider::policy_max_rendered_ticks());
      for (uint16_t i = 0u; i < count; ++i) {
        const auto [tx, ty] = nv::slider::slider_tick_center(paint_entry, *geom, i, count);
        p.drawEllipse(QPointF(tx, ty), geom->tick_radius, geom->tick_radius);
      }
    }
  }

  void mousePressEvent(QMouseEvent* event) override {
    if (event == nullptr || event->button() != Qt::LeftButton || entry_ == nullptr ||
        entry_->state.effective_disabled() || entry_->state.has_degenerate_range()) {
      QWidget::mousePressEvent(event);
      return;
    }
    setFocus(Qt::MouseFocusReason);
    dragging_ = true;
    set_target_active(1.0f);
    apply_pointer(static_cast<float>(event->position().x()), static_cast<float>(event->position().y()));
    event->accept();
  }

  void mouseMoveEvent(QMouseEvent* event) override {
    if (!dragging_ || event == nullptr || entry_ == nullptr || entry_->state.effective_disabled() ||
        entry_->state.has_degenerate_range()) {
      QWidget::mouseMoveEvent(event);
      return;
    }
    apply_pointer(static_cast<float>(event->position().x()), static_cast<float>(event->position().y()));
    event->accept();
  }

  void mouseReleaseEvent(QMouseEvent* event) override {
    if (!dragging_) {
      QWidget::mouseReleaseEvent(event);
      return;
    }
    finish_drag();
    if (event != nullptr) event->accept();
  }

  void keyPressEvent(QKeyEvent* event) override {
    if (event == nullptr || entry_ == nullptr || !is_slider_nav_key(event->key()) ||
        entry_->state.effective_disabled() || entry_->state.has_degenerate_range()) {
      NvForwardingWidget<QWidget, SliderWidgetEntry>::keyPressEvent(event);
      return;
    }
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const float span = hi - lo;
    const float eff_step = entry_->state.effective_step();
    const float single = (std::isfinite(eff_step) && eff_step > 0.0f) ? eff_step : (span * 0.01f);
    const float page = std::max(single * 10.0f, span * 0.1f);
    const float cur = entry_->state.quantized_value();
    const float sign = (!entry_->state.vertical && entry_->state.rtl) ? -1.0f : 1.0f;
    float target = cur;
    switch (event->key()) {
      case Qt::Key_Left: target = cur - sign * single; break;
      case Qt::Key_Right: target = cur + sign * single; break;
      case Qt::Key_Down: target = cur - single; break;
      case Qt::Key_Up: target = cur + single; break;
      case Qt::Key_PageDown: target = cur - page; break;
      case Qt::Key_PageUp: target = cur + page; break;
      case Qt::Key_Home: target = lo; break;
      case Qt::Key_End: target = hi; break;
      default: break;
    }
    emit_change(entry_->state.quantize(target));
    event->accept();
  }

  void keyReleaseEvent(QKeyEvent* event) override {
    const QPointer<NvFluidSliderWidget> self(this);
    const bool nav = event != nullptr && !event->isAutoRepeat() && is_slider_nav_key(event->key());
    NvForwardingWidget<QWidget, SliderWidgetEntry>::keyReleaseEvent(event);
    if (!self.isNull() && entry_ != nullptr && nav && entry_->dirty_since_commit) emit_commit();
  }

  void wheelEvent(QWheelEvent* event) override {
    const QPointer<NvFluidSliderWidget> self(this);
    if (event == nullptr || entry_ == nullptr || entry_->state.effective_disabled() ||
        entry_->state.has_degenerate_range()) {
      QWidget::wheelEvent(event);
      return;
    }
    const int delta = event->angleDelta().y() != 0 ? event->angleDelta().y() : event->angleDelta().x();
    if (delta == 0) return;
    const auto [lo, hi] = entry_->state.normalized_bounds();
    const float eff_step = entry_->state.effective_step();
    const float step = (std::isfinite(eff_step) && eff_step > 0.0f) ? eff_step : ((hi - lo) * 0.01f);
    const float qv = entry_->state.quantize(entry_->state.quantized_value() + (delta > 0 ? step : -step));
    emit_change(qv);
    if (!self.isNull() && entry_ != nullptr) emit_commit();
    event->accept();
  }

  void hideEvent(QHideEvent* event) override {
    const QPointer<NvFluidSliderWidget> self(this);
    cancel_drag();
    if (!self.isNull()) NvForwardingWidget<QWidget, SliderWidgetEntry>::hideEvent(event);
  }

  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvFluidSliderWidget> self(this);
    NvForwardingWidget<QWidget, SliderWidgetEntry>::focusOutEvent(event);
    if (self.isNull() || entry_ == nullptr) return;
    if (dragging_) {
      cancel_drag();
    } else if (entry_->dirty_since_commit) {
      emit_commit();
    }
  }

 private:
  void set_target_active(float t) {
    target_active_t_ = t;
    if (!anim_timer_.isActive()) anim_timer_.start();
  }

  void step_animation() {
    const float diff = target_active_t_ - active_t_;
    if (std::fabs(diff) <= 0.02f) {
      active_t_ = target_active_t_;
      anim_timer_.stop();
    } else {
      active_t_ += diff * 0.35f;
    }
    update();
  }

  void apply_pointer(float local_x, float local_y) {
    const QPointer<NvFluidSliderWidget> self(this);
    if (entry_ == nullptr || entry_->host == nullptr) return;
    const auto sample = nv::slider::sample_fluid_pointer(entry_->state, local_x, local_y, static_cast<float>(width()),
                                                         static_cast<float>(height()));
    emit_change(sample.value);
    if (self.isNull() || entry_ == nullptr) return;
    if (std::fabs(sample.stretch_px - stretch_px_) > 1e-3f) {
      stretch_px_ = sample.stretch_px;
      emit_stretch(stretch_px_);
      if (!self.isNull()) update();
    }
  }

  void finish_drag() {
    const QPointer<NvFluidSliderWidget> self(this);
    dragging_ = false;
    set_target_active(0.0f);
    if (std::fabs(stretch_px_) > 1e-3f) {
      stretch_px_ = 0.0f;
      emit_stretch(0.0f);
    }
    if (!self.isNull() && entry_ != nullptr && entry_->dirty_since_commit) emit_commit();
    if (!self.isNull()) update();
  }

  void emit_change(float qv) {
    if (entry_ == nullptr || entry_->host == nullptr || entry_->state.effective_disabled() ||
        entry_->state.has_degenerate_range()) {
      return;
    }
    entry_->last_emitted = qv;
    entry_->dirty_since_commit = true;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)entry_->host->dispatch_table_event(NV_TABLE_SLIDER_KEY, entry_->id, NV_SLIDER_EVENT_CHANGE, words);
  }

  void emit_commit() {
    if (entry_ == nullptr || entry_->host == nullptr || !entry_->dirty_since_commit) return;
    if (entry_->state.effective_disabled() || entry_->state.has_degenerate_range()) {
      entry_->dirty_since_commit = false;
      return;
    }
    const float qv = entry_->last_emitted;
    entry_->dirty_since_commit = false;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(qv), 0u, 0u, 0u, 0u, 0u};
    (void)entry_->host->dispatch_table_event(NV_TABLE_SLIDER_KEY, entry_->id, NV_SLIDER_EVENT_COMMIT, words);
  }

  void emit_stretch(float stretch) {
    if (entry_ == nullptr || entry_->host == nullptr) return;
    const std::array<uint32_t, 6> words{nv::slider::encode_f32_bits(stretch), 0u, 0u, 0u, 0u, 0u};
    (void)entry_->host->dispatch_table_event(NV_TABLE_SLIDER_KEY, entry_->id, NV_SLIDER_EVENT_STRETCH, words);
  }

  QTimer anim_timer_;
  float active_t_ = 0.0f;
  float target_active_t_ = 0.0f;
  float stretch_px_ = 0.0f;
  bool dragging_ = false;
};

class QtWidgetSliderComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetSliderComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_SLIDER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::slider::measure_slider_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, QWidget* const&) const noexcept override {
    const auto* e = nv::qt_util::pointer_owner(entries_, node_id);
    return e != nullptr && !e->state.has_degenerate_range();
  }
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
      entry->is_fluid = !entry->has_visual_children && ((host::tag_subtag(it.tag) & 2u) != 0u);
      if (entry->has_visual_children) {
        auto* container = new NvSliderContainer(entry.get(), nullptr);
        container->setAttribute(Qt::WA_NoSystemBackground, true);
        container->setAutoFillBackground(false);
        entry->container = container;
        entry->widget = container;
      } else if (entry->is_fluid) {
        auto* fl = new NvFluidSliderWidget(entry.get(), nullptr);
        entry->fluid_slider = fl;
        entry->widget = fl;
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

      const bool enabled = !e.state.effective_disabled() && !e.state.has_degenerate_range();
      if (!e.has_visual_children && !e.slider.isNull()) {
        QSlider& sl = *e.slider;
        const Qt::Orientation want_orient = e.state.vertical ? Qt::Vertical : Qt::Horizontal;
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        const int want_pos = e.state.to_int_pos();
        {
          e.syncing = true;
          const QSignalBlocker blocker(&sl);
          if (sl.orientation() != want_orient) sl.setOrientation(want_orient);
          if (sl.layoutDirection() != want_dir) sl.setLayoutDirection(want_dir);
          if (sl.minimum() != 0 || sl.maximum() != nv::slider::kSliderIntRange) {
            sl.setRange(0, nv::slider::kSliderIntRange);
          }
          if (sl.value() != want_pos) sl.setValue(want_pos);
          sl.setSingleStep(e.state.int_single_step());
          sl.setPageStep(e.state.int_page_step());
          e.syncing = false;
        }
        // Always enforce enabled state outside `if (changed)` so `WidgetReconciler::apply_semantics`
        // cannot overwrite `Slider::disabled` when only `Accessibility` mutates.
        if (sl.isEnabled() != enabled) sl.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_accent_palette(sl, e.default_palette, e.state.tint);
          const QString css = slider_style_sheet(e.state);
          if (sl.styleSheet() != css) sl.setStyleSheet(css);
        }
      } else if (entry_is_fluid(e)) {
        const bool was_enabled = e.fluid_slider->isEnabled();
        if (was_enabled && !enabled) {
          const QPointer<NvFluidSliderWidget> fl = e.fluid_slider;
          fl->cancel_drag();
          const auto recheck = entries_.find(it.id);
          if (recheck == entries_.end() || !recheck->second || recheck->second->fluid_slider.isNull()) continue;
        }
        if (e.fluid_slider->isEnabled() != enabled) e.fluid_slider->setEnabled(enabled);
        if (changed) e.fluid_slider->sync_visual();
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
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
  static bool entry_is_fluid(const SliderWidgetEntry& e) noexcept {
    return e.is_fluid && !e.fluid_slider.isNull();
  }

  static void detach_entry(SliderWidgetEntry* e) noexcept {
    if (e == nullptr) return;
    if (!e->fluid_slider.isNull()) e->fluid_slider->detach();
    nv::qt_util::detach_dual_widget_entry<SliderWidgetEntry, &SliderWidgetEntry::slider,
                                          &SliderWidgetEntry::container>(e);
  }

  void teardown_entry(uint32_t id) { nv::qt_util::teardown_widget_entry(entries_, id, &detach_entry); }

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
