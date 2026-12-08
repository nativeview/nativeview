// `nv.stepper` Qt Widgets `NativeViewComponent` plugin (horizontal split `−` / `+` `QToolButton`
// pair with center divider + focusable child-deferral container).
#include <nv/stepper/qt/component.hpp>

#include <nv/qt_component_helpers.hpp>
#include <nv/stepper/nv_stepper_tables.generated.h>
#include <nv/stepper/state.hpp>

#include <QApplication>
#include <QFont>
#include <QFrame>
#include <QHBoxLayout>
#include <QKeyEvent>
#include <QPalette>
#include <QPointer>
#include <QString>
#include <QToolButton>
#include <QWidget>

#include <algorithm>
#include <array>
#include <memory>
#include <unordered_map>

namespace nv::stepper_qt {

namespace {

using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::stepper::StepperNavKey;
using nv::stepper::StepperResolvedState;

QString stepper_style_sheet(const StepperResolvedState& s) {
  const bool dark = s.style.is_dark;
  const host::Rgba surface = s.style.visual_background.value_or(nv::stepper::policy_surface_color(dark));
  const host::Rgba border =
      s.style.has_visual_border() ? *s.style.visual_border_color : nv::stepper::policy_border_color(dark);
  const float bw =
      s.style.has_visual_border() ? *s.style.visual_border_width : nv::stepper::policy_border_width_px();
  const float radius = s.style.visual_border_radius.value_or(nv::stepper::policy_corner_radius_px());
  const host::Rgba divider = nv::stepper::policy_divider_color(dark);
  const host::Rgba glyph =
      s.tint.value_or(s.style.text_color.value_or(nv::stepper::policy_glyph_color(dark)));
  const host::Rgba dis_glyph = host::scale_rgba_alpha(glyph, 0.38f);

  // Do NOT apply `Visual.opacity` in QSS: host `QGraphicsOpacityEffect` already applies it.
  return QStringLiteral(
             "QWidget#nvStepperRoot { background-color: %1; border: %2px solid %3; border-radius: %4px; }"
             "QWidget#nvStepperRoot QToolButton { background-color: transparent; border: none; color: %5; "
             "font-weight: 600; }"
             "QWidget#nvStepperRoot QToolButton:disabled { color: %6; }"
             "QFrame#nvStepperDiv { background-color: %7; border: none; }")
      .arg(nv::qt_util::qss_rgba(surface))
      .arg(nv::qt_util::qss_px(bw))
      .arg(nv::qt_util::qss_rgba(border))
      .arg(nv::qt_util::qss_px(radius))
      .arg(nv::qt_util::qss_rgba(glyph))
      .arg(nv::qt_util::qss_rgba(dis_glyph))
      .arg(nv::qt_util::qss_rgba(divider));
}

class NvStepperWidget;
struct StepperWidgetEntry;
using NvStepperContainer = nv::qt_util::NvFocusableDeferredContainer<StepperWidgetEntry>;

struct StepperWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<QWidget> widget;
  QPointer<NvStepperWidget> control;
  QPointer<NvStepperContainer> container;
  QFont default_font;
  QPalette default_palette;
  bool has_visual_children = false;
  bool synced = false;
  StepperResolvedState state;
};

class NvStepperButton final : public QToolButton {
 public:
  NvStepperButton(StepperWidgetEntry* entry, NvStepperWidget* owner, int32_t delta, const QString& glyph,
                  const QString& a11y_name, QWidget* parent = nullptr)
      : QToolButton(parent), entry_(entry), owner_(owner) {
    setText(glyph);
    setAccessibleName(a11y_name);
    setAutoRaise(true);
    setAutoRepeat(true);
    setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Expanding);
    setProperty("nvStepperDelta", delta);
  }

  void detach() noexcept {
    entry_ = nullptr;
    owner_ = nullptr;
  }

 protected:
  void keyPressEvent(QKeyEvent* event) override;
  void keyReleaseEvent(QKeyEvent* event) override;
  void focusInEvent(QFocusEvent* event) override {
    const QPointer<NvStepperButton> self(this);
    QToolButton::focusInEvent(event);
    if (!self.isNull() && entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_focus(entry_->id, true);
    }
  }
  void focusOutEvent(QFocusEvent* event) override {
    const QPointer<NvStepperButton> self(this);
    QToolButton::focusOutEvent(event);
    if (!self.isNull() && entry_ != nullptr && entry_->host != nullptr) {
      entry_->host->forward_native_focus(entry_->id, false);
    }
  }

 private:
  StepperWidgetEntry* entry_ = nullptr;
  NvStepperWidget* owner_ = nullptr;
};

class NvStepperWidget final : public nv::qt_util::NvForwardingWidget<QWidget, StepperWidgetEntry> {
 public:
  explicit NvStepperWidget(StepperWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QWidget, StepperWidgetEntry>(entry, parent),
        layout_(new QHBoxLayout(this)),
        dec_btn_(new NvStepperButton(entry, this, -1, QString::fromUtf8("\xE2\x88\x92"),
                                     QStringLiteral("Decrement"), this)),
        divider_(new QFrame(this)),
        inc_btn_(new NvStepperButton(entry, this, 1, QStringLiteral("+"), QStringLiteral("Increment"), this)) {
    setObjectName(QStringLiteral("nvStepperRoot"));
    setAttribute(Qt::WA_StyledBackground, true);
    layout_->setContentsMargins(0, 0, 0, 0);
    layout_->setSpacing(0);

    divider_->setObjectName(QStringLiteral("nvStepperDiv"));
    divider_->setFixedWidth(1);
    divider_->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Expanding);

    layout_->addWidget(dec_btn_, 1);
    layout_->addWidget(divider_, 0);
    layout_->addWidget(inc_btn_, 1);

    QObject::connect(dec_btn_, &QToolButton::clicked, this, [this]() { dispatch_step(-1); });
    QObject::connect(inc_btn_, &QToolButton::clicked, this, [this]() { dispatch_step(1); });
  }

  void detach_all() noexcept {
    if (!dec_btn_.isNull()) dec_btn_->detach();
    if (!inc_btn_.isNull()) inc_btn_->detach();
    detach();
  }

  void sync_buttons(const QFont& base_font) {
    if (entry_ == nullptr) return;
    const bool dec_en = entry_->state.decrement_enabled();
    const bool inc_en = entry_->state.increment_enabled();
    if (!dec_btn_.isNull()) {
      if (dec_btn_->isEnabled() != dec_en) dec_btn_->setEnabled(dec_en);
      nv::qt_util::apply_control_font(*dec_btn_, base_font, entry_->state.style.font_family,
                                      entry_->state.style.font_size, entry_->state.style.font_weight);
    }
    if (!inc_btn_.isNull()) {
      if (inc_btn_->isEnabled() != inc_en) inc_btn_->setEnabled(inc_en);
      nv::qt_util::apply_control_font(*inc_btn_, base_font, entry_->state.style.font_family,
                                      entry_->state.style.font_size, entry_->state.style.font_weight);
    }
  }

  void dispatch_value(float next_val) {
    const QPointer<NvStepperWidget> self(this);
    if (entry_ == nullptr || entry_->host == nullptr || entry_->state.effective_disabled()) return;
    QtHost* const host = entry_->host;
    const uint32_t id = entry_->id;
    const std::array<uint32_t, 6> words{nv::stepper::encode_stepper_value(next_val), 0u, 0u, 0u, 0u, 0u};
    (void)host->dispatch_table_event(NV_TABLE_STEPPER_KEY, id, NV_STEPPER_EVENT_CHANGE, words);
    if (!self.isNull() && entry_ != nullptr && entry_->host != nullptr) {
      (void)host->dispatch_table_event(NV_TABLE_STEPPER_KEY, id, NV_STEPPER_EVENT_COMMIT, words);
    }
  }

  void dispatch_step(int32_t delta) {
    if (entry_ == nullptr) return;
    const auto next = entry_->state.step_by(delta);
    if (next.has_value()) dispatch_value(*next);
  }

  void focus_preferred_button() {
    if (!inc_btn_.isNull() && inc_btn_->isEnabled()) {
      inc_btn_->setFocus(Qt::OtherFocusReason);
      return;
    }
    if (!dec_btn_.isNull() && dec_btn_->isEnabled()) {
      dec_btn_->setFocus(Qt::OtherFocusReason);
      return;
    }
    setFocus(Qt::OtherFocusReason);
  }

 private:
  QHBoxLayout* layout_ = nullptr;
  QPointer<NvStepperButton> dec_btn_;
  QPointer<QFrame> divider_;
  QPointer<NvStepperButton> inc_btn_;
};

void NvStepperButton::keyPressEvent(QKeyEvent* event) {
  const QPointer<NvStepperButton> self(this);
  bool handled = false;
  if (entry_ != nullptr && entry_->host != nullptr) {
    handled = entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
  }
  if (self.isNull() || entry_ == nullptr) return;
  if (handled) {
    event->accept();
    return;
  }
  std::optional<StepperNavKey> nav;
  switch (event->key()) {
    case Qt::Key_Up: nav = StepperNavKey::ArrowUp; break;
    case Qt::Key_Down: nav = StepperNavKey::ArrowDown; break;
    case Qt::Key_Left: nav = StepperNavKey::ArrowLeft; break;
    case Qt::Key_Right: nav = StepperNavKey::ArrowRight; break;
    case Qt::Key_Home: nav = StepperNavKey::Home; break;
    case Qt::Key_End: nav = StepperNavKey::End; break;
    default: break;
  }
  if (nav.has_value() && owner_ != nullptr && !entry_->state.effective_disabled()) {
    const auto next = nv::stepper::resolve_stepper_nav(*nav, entry_->state.value, entry_->state.min, entry_->state.max,
                                                       entry_->state.step, entry_->state.wraps, entry_->state.rtl);
    if (next.has_value()) {
      event->accept();
      owner_->dispatch_value(*next);
      return;
    }
  }
  QToolButton::keyPressEvent(event);
}

void NvStepperButton::keyReleaseEvent(QKeyEvent* event) {
  const QPointer<NvStepperButton> self(this);
  if (entry_ != nullptr && entry_->host != nullptr) {
    entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_UP, *event, false);
  }
  if (self.isNull()) return;
  QToolButton::keyReleaseEvent(event);
}

class QtWidgetStepperComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetStepperComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_STEPPER_KEY; }
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::stepper::measure_stepper_leaf(input, out_w, out_h);
  }
  [[nodiscard]] bool owns_native_pointer(uint32_t node_id, QWidget* const&) const noexcept override {
    const auto it = entries_.find(node_id);
    return it != entries_.end() && it->second && !it->second->widget.isNull() && !it->second->has_visual_children &&
           !it->second->state.effective_disabled() && !it->second->state.has_degenerate_range();
  }
  [[nodiscard]] bool invalidates_on_children() const noexcept override { return true; }
  [[nodiscard]] bool watches_typography() const noexcept override { return true; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] uint16_t subtag(const host::SceneReader& scene, const host::SceneTables&,
                                uint32_t index) const noexcept override {
    return nv::stepper::stepper_subtag(scene, index);
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<StepperWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      entry->has_visual_children = (host::tag_subtag(it.tag) & 1u) != 0u;
      if (entry->has_visual_children) {
        auto* container = new NvStepperContainer(entry.get(), nullptr);
        entry->container = container;
        entry->widget = container;
      } else {
        auto* ctrl = new NvStepperWidget(entry.get(), nullptr);
        entry->default_font = ctrl->font();
        entry->default_palette = ctrl->palette();
        entry->control = ctrl;
        entry->widget = ctrl;
      }
      *it.handle = entry->widget.data();
      entries_[it.id] = std::move(entry);
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    StepperResolvedState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      StepperWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::stepper::resolve_stepper_state(scene, tables, table, it.index, next)) continue;

      const bool changed = !e.synced || !(e.state == next);
      e.state = std::move(next);
      e.synced = true;

      const bool enabled = !e.state.effective_disabled();
      const QString label = nv::qt::scene_string(e.state.label);
      if (!e.has_visual_children && !e.control.isNull()) {
        NvStepperWidget& ctrl = *e.control;
        ctrl.sync_buttons(e.default_font);
        const Qt::LayoutDirection want_dir = e.state.rtl ? Qt::RightToLeft : Qt::LeftToRight;
        if (ctrl.layoutDirection() != want_dir) ctrl.setLayoutDirection(want_dir);
        if (ctrl.accessibleName() != label) ctrl.setAccessibleName(label);
        if (ctrl.isEnabled() != enabled) ctrl.setEnabled(enabled);
        if (changed) {
          nv::qt_util::apply_accent_palette(ctrl, e.default_palette, e.state.tint);
          const QString css = stepper_style_sheet(e.state);
          if (ctrl.styleSheet() != css) ctrl.setStyleSheet(css);
        }
      } else if (e.widget->isEnabled() != enabled) {
        e.widget->setEnabled(enabled);
      }

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const auto [lo, hi] = e.state.normalized_bounds();
        const float cur = e.state.clamped_value();
        const QString val_text = nv::qt::scene_string(nv::stepper::format_stepper_value(cur));
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::SpinBox;
          if (!a11y.has_label) s.label = label;
          s.value_text = val_text;
          s.value_min = lo;
          s.value_max = hi;
          s.value_now = cur;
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
    if (auto* ctrl = dynamic_cast<NvStepperWidget*>(widget)) {
      ctrl->focus_preferred_button();
      return true;
    }
    widget->setFocus(Qt::OtherFocusReason);
    return true;
  }

  void blur(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr) return;
    if (QWidget* fw = QApplication::focusWidget(); fw != nullptr && (fw == widget || widget->isAncestorOf(fw))) {
      fw->clearFocus();
    }
    if (QWidget* lfw = widget->focusWidget(); lfw != nullptr && (lfw == widget || widget->isAncestorOf(lfw))) {
      lfw->clearFocus();
    }
    if (widget->hasFocus()) widget->clearFocus();
  }

  void clear() noexcept override {
    for (auto& [id, e] : entries_) detach_entry(e.get());
    entries_.clear();
  }

 private:
  static void detach_entry(StepperWidgetEntry* e) noexcept {
    if (e == nullptr) return;
    if (!e->control.isNull()) e->control->detach_all();
    if (!e->container.isNull()) e->container->detach();
  }

  void teardown_entry(uint32_t id) { nv::qt_util::teardown_widget_entry(entries_, id, &detach_entry); }

  std::unordered_map<uint32_t, std::unique_ptr<StepperWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_stepper_component() {
  return std::make_unique<QtWidgetStepperComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_stepper_component() { return nullptr; }
#endif

}  // namespace nv::stepper_qt
