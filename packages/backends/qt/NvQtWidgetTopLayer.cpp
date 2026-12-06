// Top layer of `NvQtWidget` over the shared `host::TopLayerPolicy` (no host-side copy of it):
// - open overlays are reparented onto the owner widget back to front, above `content_root_`; a
//   closed overlay is hidden and unparented, its subtree kept alive (`RetainedTree` keep-alive);
// - a pooled scrim sits behind every modal / `BACKDROP_SCRIM` overlay: it blocks pointer and wheel
//   input below and paints the item's `backdrop_color` when `BACKDROP_SCRIM` is set;
// - light dismiss runs on primary pointer DOWN from an application event filter, before any
//   widget sees the press (`host::top_layer_press`): a modal swallows it, a non-modal light
//   dismiss lets it through;
// - modal inertness: the content (and overlays below the topmost modal) is covered by the scrim,
//   skipped by Tab, and invisible to accessibility (`kInertProperty`), never disabled; focus is
//   trapped in the modal and restored to its opener when it closes (`host::OverlayFocusRestore`).
#include <nv/qt/widget_internal.hpp>

#include <QAccessible>
#include <QApplication>
#include <QMouseEvent>
#include <QPainter>
#include <QScrollArea>
#include <QWheelEvent>

#include <nv/host/top_layer_scene.hpp>

#include <algorithm>

namespace nv::qt {

namespace {

class NvQtScrimWidget final : public QWidget {
 public:
  NvQtScrimWidget() : QWidget(nullptr) {
    setAttribute(Qt::WA_NoSystemBackground, true);
    setAutoFillBackground(false);
    setFocusPolicy(Qt::NoFocus);
  }

  void configure(QColor color) {
    if (color == color_) return;
    color_ = color;
    update();
  }
  [[nodiscard]] QColor color() const noexcept { return color_; }

 protected:
  void paintEvent(QPaintEvent*) override {
    if (color_.alpha() == 0) return;
    QPainter p(this);
    p.fillRect(rect(), color_);
  }
  // The press itself is decided by the application filter (`press_top_layer`); everything that
  // reaches the scrim is swallowed.
  void mousePressEvent(QMouseEvent* event) override { event->accept(); }
  void mouseReleaseEvent(QMouseEvent* event) override { event->accept(); }
  void wheelEvent(QWheelEvent* event) override { event->accept(); }

 private:
  QColor color_{Qt::transparent};
};

bool tab_candidate(const QWidget* w, const QWidget* owner) noexcept {
  return (w->focusPolicy() & Qt::TabFocus) != 0 && w->isEnabled() && w->isVisibleTo(owner);
}

}  // namespace

class NvQtWidget::Impl::PressFilter final : public QObject {
 public:
  explicit PressFilter(Impl* host) : host_(host) {}

 protected:
  bool eventFilter(QObject* obj, QEvent* event) override {
    if (event->type() != QEvent::MouseButtonPress) return false;
    auto* me = static_cast<QMouseEvent*>(event);
    auto* w = qobject_cast<QWidget*>(obj);
    if (me->button() != Qt::LeftButton || w == nullptr || host_->tree_.top_layer().empty()) return false;
    if (w != host_->owner_ && !host_->owner_->isAncestorOf(w)) return false;
    // A press propagating to a parent widget re-enters the filter: decide it once.
    if (event == last_ && me->timestamp() == last_ts_) return false;
    last_ = event;
    last_ts_ = me->timestamp();
    const QPointF p = host_->owner_->mapFromGlobal(me->globalPosition());
    return host_->press_top_layer(static_cast<float>(p.x()), static_cast<float>(p.y()), node_id_at_or_above(w));
  }

 private:
  Impl* host_;
  const QEvent* last_ = nullptr;
  quint64 last_ts_ = 0u;
};

void NvQtWidget::Impl::install_top_layer() {
  press_filter_ = std::make_unique<PressFilter>(this);
  QCoreApplication::instance()->installEventFilter(press_filter_.get());
}

void NvQtWidget::Impl::teardown_top_layer() {
  if (press_filter_ != nullptr) QCoreApplication::instance()->removeEventFilter(press_filter_.get());
  press_filter_.reset();
  for (QWidget* s : scrim_pool_) delete s;
  scrim_pool_.clear();
  active_scrim_count_ = 0u;
  open_overlays_.clear();
  prev_overlays_.clear();
}

bool NvQtWidget::Impl::press_top_layer(float x, float y, uint32_t hit) {
  return press_top_layer_at(x, y, hit).modal_barrier;
}

void NvQtWidget::Impl::Adapter::set_top_layers(std::span<const host::TopLayerEntry<QtNodeView*>> entries) {
  const host::TopLayerPolicy policy = host->tree_.top_layer();
  std::swap(host->prev_overlays_, host->open_overlays_);
  host->open_overlays_.clear();
  if (host->content_root_ != nullptr) host->content_root_->lower();
  size_t scrim_idx = 0u;
  const QRect bounds = host->owner_->rect();
  for (size_t i = 0u; i < entries.size(); ++i) {
    QtNodeView* v = entries[i].handle != nullptr ? *entries[i].handle : nullptr;
    if (v == nullptr || v->widget == nullptr) continue;
    const NvOverlayItem& ov = entries[i].item;
    v->top_layer = true;
    host->open_overlays_.push_back(v);
    if (host::overlay_blocks_input(ov)) {
      if (scrim_idx == host->scrim_pool_.size()) host->scrim_pool_.push_back(new NvQtScrimWidget());
      auto* scrim = static_cast<NvQtScrimWidget*>(host->scrim_pool_[scrim_idx++]);
      const host::ScrimColor c = host::ScrimColor::of(ov);
      scrim->configure(QColor(c.r, c.g, c.b, c.a));  // transparent without BACKDROP_SCRIM
      if (scrim->parentWidget() != host->owner_) scrim->setParent(host->owner_);
      scrim->setGeometry(bounds);
      scrim->show();
      scrim->raise();
    }
    if (v->widget->parentWidget() != host->owner_) {
      v->widget->setParent(host->owner_);
      if (v->shadow != nullptr) v->shadow->setParent(host->owner_);
    }
    v->widget->setGeometry(pixel_rect(NvLayoutRect{ov.x, ov.y, ov.width, ov.height}));
    if (v->scroll != nullptr) v->scroll->setGeometry(0, 0, v->widget->width(), v->widget->height());
    v->widget->setVisible(v->visible);
    if (v->shadow != nullptr) {
      v->shadow->set_shadow(v->visual, QRectF(ov.x, ov.y, ov.width, ov.height));
      v->shadow->setVisible(v->visible);
      v->shadow->raise();
    }
    v->widget->raise();
    host->set_inert(v->widget, policy.is_inert(i));
  }
  // Overlays that left the top layer keep their subtree alive for reopening. `set_children` ran
  // first and re-nested them (hidden by their `NONE` box kind) under their scene parent; one no
  // parent adopted (removed from the tree) is hidden and unparented.
  for (QtNodeView* prev : host->prev_overlays_) {
    if (std::find(host->open_overlays_.begin(), host->open_overlays_.end(), prev) != host->open_overlays_.end()) continue;
    prev->top_layer = false;
    host->set_inert(prev->widget, false);
    if (prev->widget->parentWidget() != host->owner_) continue;
    if (prev->shadow != nullptr) {
      prev->shadow->hide();
      prev->shadow->setParent(nullptr);
    }
    prev->widget->hide();
    prev->widget->setParent(nullptr);
  }
  for (size_t i = scrim_idx; i < host->active_scrim_count_; ++i) {
    host->scrim_pool_[i]->hide();
    host->scrim_pool_[i]->setParent(nullptr);
  }
  host->active_scrim_count_ = scrim_idx;
  if (host->content_root_ != nullptr) host->set_inert(host->content_root_, policy.topmost_modal() != 0u);
}

void NvQtWidget::Impl::forget_overlay(QtNodeView* v) noexcept {
  std::erase(open_overlays_, v);
  std::erase(prev_overlays_, v);
}

void NvQtWidget::Impl::set_inert(QWidget* w, bool inert) {
  if (w->property(kInertProperty).toBool() == inert) return;
  w->setProperty(kInertProperty, inert ? QVariant(true) : QVariant());
  if (tearing_down_ || !QAccessible::isActive()) return;
  QAccessible::State changed;
  changed.invisible = true;
  QAccessibleStateChangeEvent ev(w, changed);
  QAccessible::updateAccessibility(&ev);
}

bool NvQtWidget::Impl::in_active_layer(const QWidget* w) const noexcept {
  for (; w != nullptr && w != owner_; w = w->parentWidget()) {
    if (w->property(kInertProperty).toBool()) return false;
  }
  return w == owner_;
}

uint32_t NvQtWidget::Impl::focused_node() const noexcept {
  const QWidget* fw = owner_->focusWidget();
  return fw != nullptr && owner_->isAncestorOf(fw) ? node_id_at_or_above(fw) : 0u;
}

bool NvQtWidget::Impl::trap_tab(bool next) {
  if (tree_.top_layer().topmost_modal() == 0u) return false;
  uint32_t target_id = 0u;
  uint32_t out_flags = 0u;
  const uint8_t dir = next ? NV_FOCUS_DIR_NEXT : NV_FOCUS_DIR_PREV;
  if (session().runtime().focus_traverse(focused_node(), dir, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW,
                                         &target_id, &out_flags) == NV_RUNTIME_OK) {
    if ((out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
      const auto alive = alive_token();
      (void)pump();
      if (!alive->load(std::memory_order_acquire)) return true;
    }
    if (target_id != 0u) {
      if (QtNodeView* v = find(target_id); v != nullptr) {
        if (v->kind == NativeKind::NativeComponent) {
          QtWidgetSyncContext ctx{owner_, this};
          if (native_components_.focus_native(v->primary_slot, ctx, v->widget)) return true;
        }
        if (v->widget != nullptr && tab_candidate(v->widget, owner_) &&
            v->widget != owner_->focusWidget()) {
          v->widget->setFocus(next ? Qt::TabFocusReason : Qt::BacktabFocusReason);
          if (owner_->focusWidget() == v->widget || v->widget->hasFocus()) return true;
        }
      }
    }
  }
  // Fallback for embedded native Qt widgets inside a modal that have no scene-level focusable node.
  const QWidget* current = owner_->focusWidget();
  QWidget *first = nullptr, *last = nullptr, *before = nullptr, *after = nullptr;
  bool seen_current = false;
  QWidget* w = owner_->nextInFocusChain();
  for (int guard = 0; w != owner_ && guard < 100000; w = w->nextInFocusChain(), ++guard) {
    if (w == current) {
      seen_current = true;
      continue;
    }
    if (!owner_->isAncestorOf(w) || !in_active_layer(w) || !tab_candidate(w, owner_)) continue;
    if (first == nullptr) first = w;
    last = w;
    if (!seen_current) before = w;
    if (seen_current && after == nullptr) after = w;
  }
  QWidget* target = next ? (after != nullptr ? after : first) : (before != nullptr ? before : last);
  if (target != nullptr) target->setFocus(next ? Qt::TabFocusReason : Qt::BacktabFocusReason);
  return true;  // the modal owns Tab even without focusable content
}

void NvQtWidget::Impl::settle_overlay_focus() {
  // Qt focus changes are queued (no synchronous re-sync / destruction here).
  host::settle_overlay_focus(
      session().runtime(), modal_focus_, [&] { return focused_node(); },
      [&](uint32_t node) {
        QtNodeView* v = node != 0u ? find(node) : nullptr;
        if (v != nullptr && v->kind == NativeKind::NativeComponent) {
          QtWidgetSyncContext ctx{owner_, this};
          if (native_components_.focus_native(v->primary_slot, ctx, v->widget)) return true;
        }
        (v != nullptr ? v->widget : owner_)->setFocus(Qt::OtherFocusReason);  // owner: keys reach the root
        return true;
      },
      [&] { return trap_tab(true); });
}

void NvQtWidget::Impl::resize_layers(const QSize& size) {
  const QRect bounds(QPoint(0, 0), size);
  if (content_root_ != nullptr) content_root_->setGeometry(bounds);
  for (size_t i = 0u; i < active_scrim_count_; ++i) scrim_pool_[i]->setGeometry(bounds);
}

std::optional<QColor> NvQtWidget::Impl::scrim_color(size_t index) const {
  if (index >= active_scrim_count_) return std::nullopt;
  const QColor c = static_cast<const NvQtScrimWidget*>(scrim_pool_[index])->color();
  return c.alpha() != 0 ? std::optional<QColor>(c) : std::nullopt;
}

}  // namespace nv::qt
