// `nv.button` Qt Widgets `NativeViewComponent` plugin (`QPushButton`).
#include <nv/button/qt/component.hpp>

#include <nv/qt/paint.hpp>
#include <nv/qt/text.hpp>

#include <nv/button/nv_button_tables.generated.h>
#include <nv/button/state.hpp>
#include <nv/qt_component_helpers.hpp>

#include <QColor>
#include <QEnterEvent>
#include <QFocusEvent>
#include <QFont>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPalette>
#include <QPointer>
#include <QPushButton>
#include <QRegion>
#include <QString>
#include <QWidget>

#include <algorithm>
#include <cmath>
#include <memory>
#include <string>
#include <unordered_map>
#include <utility>

namespace nv::button_qt {

namespace {

using nv::button::ButtonResolvedState;
using nv::button::PressableState;
using nv::qt::BoxVisual;
using nv::qt::NodeSemantics;
using nv::qt::QtHost;
using nv::qt::QtWidgetNativeViewComponent;
using nv::qt::QtWidgetSyncContext;
using nv::qt_util::qss_px;
using nv::qt_util::qss_rgba;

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
  [[nodiscard]] bool has_leaf_measurer() const noexcept override { return true; }
  [[nodiscard]] bool measure_leaf(const NvLeafMeasureInput& input, float& out_w, float& out_h) const noexcept override {
    return nv::button::measure_button_leaf(input, out_w, out_h);
  }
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
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        const QString label = nv::qt::scene_string(e.state.label);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Button;
          if (!a11y.has_label) s.label = label;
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

  void teardown_entry(uint32_t id) { nv::qt_util::teardown_widget_entry(entries_, id, detach_entry); }

  std::unordered_map<uint32_t, std::unique_ptr<ButtonEntry>> entries_;
};

class NvPressableWidget;

struct PressableWidgetEntry {
  QtHost* host = nullptr;
  uint32_t id = 0u;
  QPointer<NvPressableWidget> widget;
  bool pointer_events_none = false;
  bool wants_press = false;
  bool synced = false;
  PressableState state;
  BoxVisual visual;
  bool clips_rounded = false;
};

class NvPressableWidget final : public nv::qt_util::NvForwardingWidget<QWidget, PressableWidgetEntry> {
 public:
  explicit NvPressableWidget(PressableWidgetEntry* entry, QWidget* parent = nullptr)
      : NvForwardingWidget<QWidget, PressableWidgetEntry>(entry, parent) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAutoFillBackground(false);
    setFocusPolicy(Qt::StrongFocus);
  }

  void sync_visual(const BoxVisual& next, bool clips_rounded) {
    if (visual_ == next && clips_rounded_ == clips_rounded) return;
    const bool mask_changed = clips_rounded != clips_rounded_ || next.radius != visual_.radius ||
                              next.corner_curve != visual_.corner_curve || next.clip_path_bytes != visual_.clip_path_bytes;
    visual_ = next;
    clips_rounded_ = clips_rounded;
    if (mask_changed) update_mask();
    update();
  }

 protected:
  void resizeEvent(QResizeEvent* event) override {
    QWidget::resizeEvent(event);
    if (clips_rounded_ || (visual_.has_clip_path())) update_mask();
  }

  void paintEvent(QPaintEvent*) override {
    if (visual_.background.alpha() == 0 && !visual_.has_border() && !visual_.has_outline() &&
        !visual_.has_inset_shadow()) {
      return;
    }
    QPainter p(this);
    const QRectF box(rect());
    nv::qt::paint_box_background(p, box, visual_);
    nv::qt::paint_box_border(p, box, visual_);
    if (visual_.has_outline() && visual_.outline_offset < 0.0) {
      nv::qt::paint_box_outline(p, box, visual_);
    }
  }

  void mousePressEvent(QMouseEvent* event) override {
    if (visual_.has_clip_path() &&
        !host::box_shape_contains_point(visual_.clip_path_bytes, static_cast<float>(event->position().x()),
                                         static_cast<float>(event->position().y()), static_cast<float>(width()),
                                         static_cast<float>(height()))) {
      event->ignore();
      return;
    }
    if (event->button() != Qt::LeftButton || entry_ == nullptr || entry_->pointer_events_none ||
        entry_->state.effective_disabled() || !entry_->wants_press) {
      event->ignore();
      return;
    }
    pressed_ = true;
    if (focusPolicy() != Qt::NoFocus) setFocus(Qt::MouseFocusReason);
    event->accept();
  }

  void mouseReleaseEvent(QMouseEvent* event) override {
    if (event->button() != Qt::LeftButton || !pressed_) {
      event->ignore();
      return;
    }
    pressed_ = false;
    event->accept();
    if (entry_ == nullptr || entry_->host == nullptr || entry_->state.effective_disabled() || !entry_->wants_press) {
      return;
    }
    if (entry_->host->consume_raw_pointer_release()) return;
    if (rect().contains(event->position().toPoint())) {
      QtHost* const host = entry_->host;
      const uint32_t id = entry_->id;
      const QPointF pos = event->position();
      (void)host->simulate_press(id, static_cast<float>(pos.x()), static_cast<float>(pos.y()));
    }
  }

  void keyPressEvent(QKeyEvent* event) override {
    const QPointer<NvPressableWidget> self(this);
    bool handled = false;
    if (entry_ != nullptr && entry_->host != nullptr) {
      handled = entry_->host->forward_native_key(entry_->id, NV_INTERACTION_EVENT_KEY_DOWN, *event, false);
    }
    if (self.isNull() || entry_ == nullptr) return;
    if (handled) {
      event->accept();
      return;
    }
    const int k = event->key();
    if (!event->isAutoRepeat() && (k == Qt::Key_Space || k == Qt::Key_Return || k == Qt::Key_Enter) &&
        entry_->host != nullptr && !entry_->state.effective_disabled() && entry_->wants_press) {
      QtHost* const host = entry_->host;
      const uint32_t id = entry_->id;
      event->accept();
      (void)host->simulate_press(id);
      return;
    }
    QWidget::keyPressEvent(event);
  }

 private:
  void update_mask() {
    const bool has_clip = visual_.has_clip_path();
    const bool has_round = clips_rounded_ && visual_.radius > 0.0;
    if ((has_clip || has_round) && width() > 0 && height() > 0) {
      const QRectF r(rect());
      QPainterPath p = has_round ? nv::qt::rounded_path(r, visual_.radius, visual_.corner_curve)
                                 : nv::qt::box_shape_path(r, visual_.clip_path_bytes);
      if (has_round && has_clip) p = p.intersected(nv::qt::box_shape_path(r, visual_.clip_path_bytes));
      QRegion region;
      for (const QPolygonF& poly : p.toFillPolygons()) region += QRegion(poly.toPolygon(), p.fillRule());
      setMask(region);
    } else {
      clearMask();
    }
  }

  BoxVisual visual_;
  bool clips_rounded_ = false;
  bool pressed_ = false;
};

class QtWidgetPressableComponent final : public QtWidgetNativeViewComponent {
 public:
  ~QtWidgetPressableComponent() override { clear(); }

  [[nodiscard]] uint64_t table_key() const noexcept override { return NV_TABLE_PRESSABLE_KEY; }
  [[nodiscard]] bool watches_visual() const noexcept override { return true; }
  [[nodiscard]] bool watches_interaction() const noexcept override { return true; }

  [[nodiscard]] bool owns_native_pointer(uint32_t id, QWidget* const&) const noexcept override {
    const auto it = entries_.find(id);
    return it != entries_.end() && it->second && it->second->state.effective_disabled();
  }

  void mount_batch(QtWidgetSyncContext& ctx, const host::SceneReader&, const host::SceneTables&,
                   std::span<host::MountItem<QWidget*>> items, host::ResourceLookup) override {
    for (auto& it : items) {
      auto entry = std::make_unique<PressableWidgetEntry>();
      entry->host = ctx.host;
      entry->id = it.id;
      auto* w = new NvPressableWidget(entry.get(), nullptr);
      entry->widget = w;
      entries_[it.id] = std::move(entry);
      *it.handle = w;
    }
  }

  void sync_batch(QtWidgetSyncContext& ctx, const host::SceneReader& scene, const host::SceneTables& tables,
                  const host::TableReader& table, std::span<const host::SyncItem<QWidget*>> items,
                  std::span<const uint32_t> detached_owners) override {
    for (const uint32_t id : detached_owners) teardown_entry(id);

    const host::ResourceLookup res =
        host::ResourceLookup::from_guard(ctx.host != nullptr ? ctx.host->active_scene() : nullptr);
    PressableState next;
    for (const auto& it : items) {
      const auto eit = entries_.find(it.id);
      if (eit == entries_.end() || !eit->second || eit->second->widget.isNull()) continue;
      PressableWidgetEntry& e = *eit->second;
      e.host = ctx.host;
      if (!nv::button::resolve_pressable_state(scene, tables, table, it.index, next)) continue;

      e.state = next;
      e.synced = true;

      const host::NodeData node = host::read_node(scene, tables, it.index, {});
      e.pointer_events_none = node.pointer_events_none;
      e.wants_press = node.wants(NV_INTERACTION_EVENT_PRESS);

      std::vector<host::BoxShadow> shadows;
      if (node.visual.box_shadows != 0u) {
        if (auto dec = host::decode_box_shadows(res.get(node.visual.box_shadows, host::kBoxShadowsKind))) {
          shadows = std::move(*dec);
        }
      }
      std::vector<uint8_t> clip_path;
      if (node.visual.clip_path != 0u) {
        const auto raw = res.get(node.visual.clip_path, host::kBoxShapeKind);
        clip_path.assign(raw.begin(), raw.end());
      }
      std::optional<QColor> bg_override;
      if (node.visual.background_fill != 0u) {
        bg_override = nv::qt::resolve_background_fill_color(
            res.get(node.visual.background_fill, host::kBackgroundFillKind));
      }
      const bool clips = node.visual.overflow_x != NV_OVERFLOW_VISIBLE || node.visual.overflow_y != NV_OVERFLOW_VISIBLE;
      e.visual = nv::qt::box_visual(node, std::move(shadows), std::move(clip_path), bg_override);
      e.clips_rounded = clips;
      e.widget->sync_visual(e.visual, clips);

      const bool enabled = !e.state.effective_disabled();
      if (e.widget->isEnabled() != enabled) e.widget->setEnabled(enabled);
      const Qt::FocusPolicy want_fp = enabled ? Qt::StrongFocus : Qt::NoFocus;
      if (e.widget->focusPolicy() != want_fp) e.widget->setFocusPolicy(want_fp);
      if (!enabled && e.widget->hasFocus()) e.widget->clearFocus();

      if (ctx.host != nullptr) {
        const auto a11y = nv::qt_util::read_explicit_a11y(scene, tables, it.index);
        ctx.host->update_native_semantics(it.id, [&](NodeSemantics& s) {
          if (!a11y.has_role) s.role = QAccessible::Button;
          s.focusable = enabled;
          s.activatable = enabled && e.wants_press;
          s.disabled = !enabled;
          s.busy = e.state.loading;
        });
      }
    }
  }

  void unmount_batch(QtWidgetSyncContext&, std::span<host::UnmountItem<QWidget*>> items) override {
    for (const auto& it : items) teardown_entry(it.id);
  }

  bool focus(QtWidgetSyncContext&, QWidget*& widget) override {
    if (widget == nullptr || !widget->isEnabled()) return false;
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
  static void detach_entry(PressableWidgetEntry* e) noexcept {
    if (e != nullptr && !e->widget.isNull()) e->widget->detach();
  }

  void teardown_entry(uint32_t id) { nv::qt_util::teardown_widget_entry(entries_, id, detach_entry); }

  std::unordered_map<uint32_t, std::unique_ptr<PressableWidgetEntry>> entries_;
};

}  // namespace

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_button_component() {
  return std::make_unique<QtWidgetButtonComponent>();
}

std::unique_ptr<QtWidgetNativeViewComponent> make_widget_pressable_component() {
  return std::make_unique<QtWidgetPressableComponent>();
}

#if !defined(NV_QT_HAS_QUICK)
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_button_component() { return nullptr; }
std::unique_ptr<nv::qt::QtQuickNativeViewComponent> make_quick_pressable_component() { return nullptr; }
#endif

}  // namespace nv::button_qt
