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
#include <QClipboard>
#include <QGuiApplication>
#include <QHoverEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QNativeGestureEvent>
#include <QPainter>
#include <QPointer>
#include <QPointingDevice>
#include <QScrollArea>
#include <QTouchEvent>
#include <QWheelEvent>

#include <nv/host/top_layer_scene.hpp>

#include <algorithm>
#include <cmath>
#include <bit>
#include <utility>

namespace nv::qt {

namespace {

constexpr uint32_t kPointerSwallow =
    NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;

class NvQtScrimWidget final : public QWidget {
 public:
  NvQtScrimWidget() : QWidget(nullptr) {
    setAttribute(Qt::WA_NoSystemBackground, true); setAutoFillBackground(false); setFocusPolicy(Qt::NoFocus);
  }
  void configure(QColor color) { if (color != color_) { color_ = color; update(); } }
  [[nodiscard]] QColor color() const noexcept { return color_; }
 protected:
  void paintEvent(QPaintEvent*) override { if (color_.alpha() != 0) { QPainter p(this); p.fillRect(rect(), color_); } }
  void mousePressEvent(QMouseEvent* event) override { event->accept(); }
  void mouseReleaseEvent(QMouseEvent* event) override { event->accept(); }
  void wheelEvent(QWheelEvent* event) override { event->accept(); }
 private:
  QColor color_{Qt::transparent};
};

bool tab_candidate(const QWidget* w, const QWidget* owner) noexcept {
  return (w->focusPolicy() & Qt::TabFocus) != 0 && w->isEnabled() && w->isVisibleTo(owner);
}

uint64_t mix64(uint64_t h, uint64_t v) noexcept { return h ^ (v + 0x9e3779b97f4a7c15ULL + (h << 6) + (h >> 2)); }

uint64_t touch_fingerprint(const QTouchEvent& te) noexcept {
  uint64_t h = mix64(0x243f6a8885a308d3ULL, static_cast<uint64_t>(te.points().size()));
  for (const QEventPoint& pt : te.points()) {
    h = mix64(mix64(h, static_cast<uint64_t>(pt.id())), static_cast<uint64_t>(pt.state()));
    h = mix64(mix64(h, std::bit_cast<uint64_t>(static_cast<double>(pt.globalPosition().x()) + 0.0)),
              std::bit_cast<uint64_t>(static_cast<double>(pt.globalPosition().y()) + 0.0));
  }
  return h;
}

}  // namespace

uint16_t qt_buttons_mask(Qt::MouseButtons bs) noexcept {
  return static_cast<uint16_t>((bs.testFlag(Qt::LeftButton) ? 1u : 0u) | (bs.testFlag(Qt::RightButton) ? 2u : 0u) |
                               (bs.testFlag(Qt::MiddleButton) ? 4u : 0u) | (bs.testFlag(Qt::BackButton) ? 8u : 0u) |
                               (bs.testFlag(Qt::ForwardButton) ? 16u : 0u));
}

uint8_t qt_button_code(Qt::MouseButton b) noexcept {
  return b == Qt::MiddleButton ? 1u : b == Qt::RightButton ? 2u
       : b == Qt::BackButton   ? 3u : b == Qt::ForwardButton ? 4u : 0u;
}

class NvQtWidget::Impl::PressFilter final : public QObject {
 public:
  explicit PressFilter(Impl* host) : host_(host) {}

 protected:
  bool eventFilter(QObject* obj, QEvent* event) override {
    auto* w = qobject_cast<QWidget*>(obj);
    if (w == nullptr || (w != host_->owner_ && !host_->owner_->isAncestorOf(w))) return false;
    const QEvent::Type t = event->type();
    switch (t) {
      case QEvent::MouseButtonPress:
      case QEvent::MouseButtonDblClick:
      case QEvent::MouseMove:
      case QEvent::MouseButtonRelease: {
        if (host_->retargeting_mouse_) return false;
        auto* me = static_cast<QMouseEvent*>(event);
        if (t == last_type_ && (me->timestamp() == last_ts_ || me->timestamp() == 0u) && is_propagated_to(w) &&
            me->globalPosition() == last_global_ && me->button() == last_button_ && me->buttons() == last_buttons_) return false;
        const bool paired_hover = t == QEvent::MouseMove && me->buttons() == Qt::NoButton &&
            last_move_type_ == QEvent::HoverMove && (me->timestamp() == last_move_ts_ || me->timestamp() == 0u) &&
            me->globalPosition() == last_move_global_;
        record_propagation(w, t, me->timestamp());
        last_global_ = me->globalPosition(); last_button_ = me->button(); last_buttons_ = me->buttons();
        last_move_type_ = (t == QEvent::MouseMove && me->buttons() == Qt::NoButton) ? QEvent::MouseMove : QEvent::None;
        if (last_move_type_ != QEvent::None) { last_move_ts_ = me->timestamp(); last_move_global_ = last_global_; }
        const QPointF p = host_->owner_->mapFromGlobal(me->globalPosition());
        if (paired_hover) return host_->retarget_transformed_mouse(w, me, p, false);
        const NvInteractionEvent kind =
            (t == QEvent::MouseButtonPress || t == QEvent::MouseButtonDblClick) ? NV_INTERACTION_EVENT_POINTER_DOWN
            : t == QEvent::MouseButtonRelease ? NV_INTERACTION_EVENT_POINTER_UP : NV_INTERACTION_EVENT_POINTER_MOVE;
        const uint32_t outcome = host_->dispatch_raw_pointer(
            kind, static_cast<float>(p.x()), static_cast<float>(p.y()), 1u, NV_POINTER_TYPE_MOUSE,
            qt_button_code(me->button()), qt_buttons_mask(me->buttons()), nullptr,
            static_cast<uint64_t>(me->timestamp()) * 1000ULL, w);
        if ((outcome & kPointerSwallow) != 0u) {
          if (me->button() == Qt::LeftButton) host_->clear_pressed_node();
          event->accept(); return true;
        }
        return host_->retarget_transformed_mouse(w, me, p);
      }
      case QEvent::HoverEnter:
      case QEvent::HoverMove: {
        if (w != host_->owner_) return false;
        auto* he = static_cast<QHoverEvent*>(event);
        if (last_move_type_ == QEvent::MouseMove && (he->timestamp() == last_move_ts_ || he->timestamp() == 0u) &&
            he->globalPosition() == last_move_global_) return false;
        clear_propagation();
        last_move_type_ = QEvent::HoverMove; last_move_ts_ = he->timestamp(); last_move_global_ = he->globalPosition();
        const QPointF p = he->position();
        (void)host_->dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_MOVE, static_cast<float>(p.x()),
                                          static_cast<float>(p.y()), 1u, NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr,
                                          static_cast<uint64_t>(he->timestamp()) * 1000ULL);
        if (host_->has_transformed_nodes()) host_->update_transformed_hover(p);
        return false;
      }
      case QEvent::HoverLeave:
      case QEvent::Leave: {
        if (w != host_->owner_) return false;
        clear_propagation(); last_move_type_ = QEvent::None;
        host_->clear_transformed_hover();
        (void)host_->dispatch_raw_pointer(NV_INTERACTION_EVENT_POINTER_LEAVE, 0.0f, 0.0f, 1u,
                                          NV_POINTER_TYPE_MOUSE, 0u, 0u, nullptr, 0u);
        return false;
      }
      case QEvent::Wheel: {
        if (host_->retargeting_wheel_ || !host_->has_transformed_nodes()) return false;
        auto* we = static_cast<QWheelEvent*>(event);
        return host_->retarget_transformed_wheel(w, we, host_->owner_->mapFromGlobal(we->globalPosition()));
      }
      case QEvent::TouchBegin:
      case QEvent::TouchUpdate:
      case QEvent::TouchEnd:
      case QEvent::TouchCancel: {
        auto* te = static_cast<QTouchEvent*>(event);
        const uint64_t fp = touch_fingerprint(*te);
        if (t == last_type_ && (te->timestamp() == last_ts_ || te->timestamp() == 0u) && is_propagated_to(w) && fp == last_touch_fp_) return false;
        record_propagation(w, t, te->timestamp()); last_touch_fp_ = fp; last_move_type_ = QEvent::None;
        const uint8_t ptype = (te->pointingDevice() != nullptr &&
                               te->pointingDevice()->type() == QInputDevice::DeviceType::Stylus)
                                  ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
        uint32_t agg = 0u;
        for (const QEventPoint& pt : te->points()) {
          if (t != QEvent::TouchCancel && pt.state() != QEventPoint::Pressed &&
              pt.state() != QEventPoint::Released && pt.state() != QEventPoint::Updated) continue;
          const NvInteractionEvent kind = t == QEvent::TouchCancel ? NV_INTERACTION_EVENT_POINTER_CANCEL
              : pt.state() == QEventPoint::Pressed ? NV_INTERACTION_EVENT_POINTER_DOWN
              : pt.state() == QEventPoint::Released ? NV_INTERACTION_EVENT_POINTER_UP : NV_INTERACTION_EVENT_POINTER_MOVE;
          const QPointF p = host_->owner_->mapFromGlobal(pt.globalPosition());
          const uint16_t btns = kind == NV_INTERACTION_EVENT_POINTER_DOWN || kind == NV_INTERACTION_EVENT_POINTER_MOVE ? 1u : 0u;
          NvPointerExt ext{};
          const NvPointerExt* ext_ptr = nullptr;
          if (pt.pressure() > 0.0) { ext.pressure = std::clamp(static_cast<float>(pt.pressure()), 0.0f, 1.0f); ext_ptr = &ext; }
          const uint64_t ts_us = static_cast<uint64_t>(pt.timestamp() != 0u ? pt.timestamp() : te->timestamp()) * 1000ULL;
          const QWidget* target_w = host_->owner_->childAt(p.toPoint());
          if (target_w == nullptr) target_w = w;
          agg |= host_->dispatch_raw_pointer(kind, static_cast<float>(p.x()), static_cast<float>(p.y()),
                                             static_cast<uint32_t>(pt.id()), ptype, 0u, btns, ext_ptr, ts_us, target_w);
        }
        if ((agg & kPointerSwallow) != 0u) { event->accept(); return true; }
        return false;
      }
      case QEvent::NativeGesture: {
        // Qt propagates an unaccepted native gesture to the parent widgets with the same event.
        auto* ge = static_cast<QNativeGestureEvent*>(event);
        if (!is_trackpad_gesture(*ge) || !std::isfinite(ge->value())) return false;
        if (t == last_type_ && ge->timestamp() == last_ts_ && is_propagated_to(w) &&
            ge->gestureType() == last_gesture_ && ge->value() == last_gesture_value_) return false;
        record_propagation(w, t, ge->timestamp()); last_move_type_ = QEvent::None;
        last_gesture_ = ge->gestureType(); last_gesture_value_ = ge->value();
        const QPointF p = host_->owner_->mapFromGlobal(ge->globalPosition());
        if ((host_->dispatch_native_gesture(*ge, p) & kPointerSwallow) == 0u) return false;
        event->accept(); return true;
      }
      case QEvent::WindowDeactivate:
        if (w == host_->owner_) (void)host_->cancel_native_gesture();
        return false;
      default: return false;
    }
  }

 private:
  [[nodiscard]] bool is_propagated_to(const QWidget* w) const noexcept {
    return (!last_w_.isNull() && w != last_w_.data() && w->isAncestorOf(last_w_.data())) ||
           (!last_parent_.isNull() && (w == last_parent_.data() || w->isAncestorOf(last_parent_.data())));
  }
  void record_propagation(QWidget* w, QEvent::Type t, quint64 ts) noexcept { last_w_ = w; last_parent_ = w->parentWidget(); last_type_ = t; last_ts_ = ts; }
  void clear_propagation() noexcept { last_w_.clear(); last_parent_.clear(); }
  Impl* host_; QPointer<QWidget> last_w_, last_parent_;
  QEvent::Type last_type_ = QEvent::None, last_move_type_ = QEvent::None;
  quint64 last_ts_ = 0u, last_move_ts_ = 0u, last_touch_fp_ = 0u;
  QPointF last_global_, last_move_global_;
  Qt::MouseButton last_button_ = Qt::NoButton; Qt::MouseButtons last_buttons_ = Qt::NoButton;
  Qt::NativeGestureType last_gesture_ = Qt::BeginNativeGesture; qreal last_gesture_value_ = 0.0;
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
  yielded_native_pointers_.clear();
}

bool NvQtWidget::Impl::owns_native_pointer_at(float x, float y, const QWidget* target_widget) const noexcept {
    const auto check_chain = [&](const QWidget* start) noexcept -> bool {
    for (const QWidget* cur = start; cur != nullptr && cur != owner_; cur = cur->parentWidget()) {
      if (const QVariant id = cur->property(kNodeIdProperty); id.isValid()) {
        if (const QtNodeView* v = const_cast<Impl*>(this)->find(static_cast<uint32_t>(id.toULongLong()));
            v != nullptr && v->kind == NativeKind::NativeComponent &&
            native_components_.owns_native_pointer(v->primary_slot, v->id, v->widget)) return true;
      }
    }
    return false;
  };
  if (has_transformed_nodes()) { const QtNodeView* p = pick(QPointF(x, y)); return p != nullptr && check_chain(p->widget); }
  if (target_widget != nullptr && target_widget != owner_ && target_widget != content_root_) return check_chain(target_widget);
  uint32_t hit_id = 0u;
  auto* self = const_cast<Impl*>(this);
  if (self->session().runtime().hit_test_painted(x, y, &hit_id) == NV_RUNTIME_OK && hit_id != 0u) {
    if (const QtNodeView* v = self->find(hit_id); v != nullptr && check_chain(v->widget)) return true;
  }
  return false;
}

uint32_t NvQtWidget::Impl::dispatch_raw_pointer(NvInteractionEvent kind, float x, float y, uint32_t pointer_id,
                                                uint8_t pointer_type, uint8_t button, uint16_t buttons,
                                                const NvPointerExt* ext, uint64_t timestamp_us,
                                                const QWidget* target_widget) {
  if (tearing_down_ || !is_loaded()) return 0u;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && button == 0u) {
    yielded_native_pointers_.erase(pointer_id);
    if (owns_native_pointer_at(x, y, target_widget)) {
      raw_pointer_handled_release_ = false;
      if (!tree_.top_layer().empty()) {
        uint32_t hit_node = (target_widget != nullptr && target_widget != owner_ && target_widget != content_root_)
                                ? node_id_at_or_above(target_widget)
                                : 0u;
        if (hit_node == 0u) (void)session().runtime().hit_test_painted(x, y, &hit_node);
        const auto alive = alive_token();
        const host::PressResult r = session().press_top_layer(x, y, hit_node);
        if (!alive->load(std::memory_order_acquire)) return r.modal_barrier ? NV_POINTER_OUTCOME_MODAL_BARRIER : 0u;
        if (r.outcome == host::PressOutcome::LightDismiss) (void)sync();
        if (r.modal_barrier) return NV_POINTER_OUTCOME_MODAL_BARRIER;
      }
      yielded_native_pointers_.insert(pointer_id);
      return 0u;
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && yielded_native_pointers_.contains(pointer_id)) {
    if (pointer_type == NV_POINTER_TYPE_MOUSE && (buttons & 1u) == 0u) {
      yielded_native_pointers_.erase(pointer_id);
    } else {
      raw_pointer_handled_release_ = false;
      return 0u;
    }
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_CANCEL ||
              (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u)) &&
             yielded_native_pointers_.erase(pointer_id) > 0u) {
    raw_pointer_handled_release_ = false;
    return 0u;
  }
  const auto alive = alive_token();
  const uint32_t outcome = session().dispatch_pointer_raw(kind, x, y, pointer_id, pointer_type, button, buttons, ext, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  if (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u &&
      (outcome & NV_POINTER_OUTCOME_TARGETED) != 0u && (outcome & kPointerSwallow) == 0u) {
    raw_pointer_handled_release_ = true;
    const uint64_t gen = ++raw_release_gen_;
    std::weak_ptr<std::atomic<bool>> weak_alive = alive;
    if (owner_ != nullptr) {
      QMetaObject::invokeMethod(owner_, [weak_alive, this, gen] {
        if (const auto a = weak_alive.lock(); a && a->load(std::memory_order_acquire) && raw_release_gen_ == gen)
          raw_pointer_handled_release_ = false;
      }, Qt::QueuedConnection);
    }
  } else {
    raw_pointer_handled_release_ = false;
  }
  (void)sync();
  if ((outcome & (NV_POINTER_OUTCOME_MODAL_BARRIER | NV_POINTER_OUTCOME_CONSUMED)) == 0u) {
    const bool is_touch = pointer_type == NV_POINTER_TYPE_TOUCH;
    const bool shift = (QGuiApplication::keyboardModifiers() & Qt::ShiftModifier) != 0;
    if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && button == 0u) {
      handle_selection_pointer(kind, QPointF(x, y), timestamp_us, is_touch, shift);
    } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && selection_.dragging() && (is_touch || (buttons & 1u) != 0u)) {
      handle_selection_pointer(kind, QPointF(x, y), timestamp_us, is_touch, false);
    } else if ((kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) && selection_.dragging()) {
      handle_selection_pointer(kind, QPointF(x, y), timestamp_us, is_touch, false);
    }
  }
  return outcome;
}

namespace {
void collect_widget_text(NvQtWidget::Impl& impl, std::optional<uint32_t> scope_id) {
  impl.sel_views_scratch_.clear();
  size_t count = 0u;
  auto walk = [&](auto&& self, QWidget* w) -> void {
    if (w == nullptr || !w->isVisibleTo(impl.owner_)) return;
    if (const QVariant id_var = w->property(kNodeIdProperty); id_var.isValid()) {
      if (QtNodeView* v = impl.find(static_cast<uint32_t>(id_var.toULongLong()));
          v != nullptr && v->visible && v->frame != nullptr && v->frame->content() == NodeContent::Text &&
          !v->frame->paint().text_utf8.empty() &&
          (!scope_id.has_value() || v->frame->paint().selection_area_id == *scope_id)) {
        impl.sel_views_scratch_.push_back(v);
        const auto& p = v->frame->paint();
        push_selectable_node(impl.sel_nodes_scratch_, count, v->id, p.text_utf8, p.user_select);
      }
    }
    for (QObject* child : w->children()) if (auto* cw = qobject_cast<QWidget*>(child)) self(self, cw);
  };
  walk(walk, impl.content_root_);
  for (QtNodeView* ov : impl.open_overlays_) if (ov != nullptr) walk(walk, ov->widget);
  impl.sel_nodes_scratch_.resize(count);
}

void sync_widget_selection_visuals(NvQtWidget::Impl& impl) {
  for (QtNodeView* v : impl.sel_views_scratch_) {
    auto& p = v->frame->edit_paint();
    const auto sp = impl.selection_.span_for_node(impl.sel_nodes_scratch_, v->id, p.dark_scheme);
    if (p.live_selection != sp) { p.live_selection = sp; v->frame->update(); }
  }
}
}  // namespace

void NvQtWidget::Impl::handle_selection_pointer(NvInteractionEvent kind, QPointF pos, uint64_t ts_us, bool is_touch,
                                                bool shift_extend) {
  if (owner_ == nullptr || content_root_ == nullptr) return;
  if (const auto ep = tree_.scene_epoch()) selection_.sync_scene_epoch(*ep);
  collect_widget_text(*this, selection_.scope_id());
  auto& views = sel_views_scratch_; auto& nodes = sel_nodes_scratch_;
  auto map_local = [&](const QtNodeView& v, QPointF p, QPointF& out) -> bool {
    if (has_transformed_nodes()) return map_surface_to_view(v, p, out);
    out = v.frame->mapFrom(owner_, p); return true;
  };
  auto hit_text = [&](QPointF p, QtNodeView** out_v = nullptr) -> std::optional<std::pair<uint32_t, uint32_t>> {
    for (size_t ri = views.size(); ri > 0u; --ri) {
      QtNodeView* v = views[ri - 1u]; QPointF loc;
      if (!map_local(*v, p, loc) || !QRectF(v->frame->rect()).contains(loc)) continue;
      if (out_v != nullptr) *out_v = v;
      const int u16 = v->frame->paint().text_layout.hit_test_utf16(loc - v->frame->content_box().topLeft());
      return std::make_pair(static_cast<uint32_t>(ri - 1u), host::utf16_index_to_utf8_byte(v->frame->paint().text_utf8, static_cast<uint32_t>(std::max(0, u16))));
    }
    return std::nullopt;
  };
  bool changed = false;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
    bool hit_handle = false;
    if ((is_touch || selection_.touch_handles()) && selection_.active()) {
      for (QtNodeView* v : views) {
        const host::SelectionHandles& sh = v->frame->paint().text_layout.painted_handles();
        if (!sh.has_start && !sh.has_end) continue;
        QPointF loc; if (!map_local(*v, pos, loc)) continue;
        const QPointF rel = loc - v->frame->content_box().topLeft();
        const float rx = static_cast<float>(rel.x()), ry = static_cast<float>(rel.y());
        if (sh.has_start && host::hit_test_selection_handle(sh.start, rx, ry)) { changed = selection_.begin_handle_drag(nodes, true, rx - sh.start.x, ry - (sh.start.top_y + sh.start.bottom_y) * 0.5f); hit_handle = true; break; }
        if (sh.has_end && host::hit_test_selection_handle(sh.end, rx, ry)) { changed = selection_.begin_handle_drag(nodes, false, rx - sh.end.x, ry - (sh.end.top_y + sh.end.bottom_y) * 0.5f); hit_handle = true; break; }
      }
    }
    if (!hit_handle) {
      QtNodeView* hit_v = nullptr;
      collect_widget_text(*this, std::nullopt);
      if (auto hit = hit_text(pos, &hit_v); hit.has_value() && hit_v != nullptr) {
        const uint32_t new_scope = hit_v->frame->paint().selection_area_id;
        const bool scope_changed = new_scope != selection_.scope_id();
        if (scope_changed && selection_.active()) { selection_.clear(); sync_widget_selection_visuals(*this); }
        selection_.set_scope_id(new_scope);
        collect_widget_text(*this, new_scope);
        hit = hit_text(pos);
        if (hit) changed = selection_.begin_press(nodes, hit->first, hit->second, ts_us, static_cast<float>(pos.x()), static_cast<float>(pos.y()), is_touch, shift_extend && !scope_changed);
      } else if (selection_.active()) { selection_.clear(); changed = true; }
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE) {
    const auto [ax, ay] = selection_.adjust_drag_point(static_cast<float>(pos.x()), static_cast<float>(pos.y()));
    if (const auto hit = hit_text(QPointF(ax, ay))) changed = selection_.update_drag(nodes, hit->first, hit->second);
  } else { selection_.end_drag(); }
  if (changed) sync_widget_selection_visuals(*this);
}

bool NvQtWidget::Impl::handle_selection_key(const QKeyEvent& event) {
  if (owner_ == nullptr || content_root_ == nullptr) return false;
  if (const auto ep = tree_.scene_epoch()) selection_.sync_scene_epoch(*ep);
  const Qt::KeyboardModifiers mods = event.modifiers();
  const bool primary = (mods & (Qt::ControlModifier | Qt::MetaModifier)) != 0, shift = (mods & Qt::ShiftModifier) != 0;
  collect_widget_text(*this, selection_.scope_id());
  if (primary && event.key() == Qt::Key_A) { if (selection_.select_all(sel_nodes_scratch_)) { sync_widget_selection_visuals(*this); return true; } return false; }
  if (primary && event.key() == Qt::Key_C && selection_.active()) {
    if (const std::string copied = selection_.selected_text(sel_nodes_scratch_); !copied.empty()) {
      if (QClipboard* cb = QGuiApplication::clipboard()) cb->setText(QString::fromUtf8(copied.data(), static_cast<qsizetype>(copied.size())));
      return true;
    }
  }
  if (event.key() == Qt::Key_Escape && selection_.active()) { selection_.clear(); sync_widget_selection_visuals(*this); return true; }
  if (shift && selection_.has_anchor()) {
    if (const std::string_view kn = qt_selection_move_key(event.key()); !kn.empty() && selection_.extend_shift_arrow(sel_nodes_scratch_, kn)) { sync_widget_selection_visuals(*this); return true; }
  }
  return false;
}

bool NvQtWidget::Impl::consume_raw_pointer_release() noexcept {
  return std::exchange(raw_pointer_handled_release_, false);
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
    v->top_layer_box = NvLayoutRect{ov.x, ov.y, ov.width, ov.height};
    v->widget->setGeometry(pixel_rect(v->top_layer_box));
    if (v->scroll != nullptr) {
      host::ScopedBoolFlag guard(v->scrolling_programmatically);
      v->scroll->setGeometry(0, 0, v->widget->width(), v->widget->height());
    }
    v->widget->setVisible(v->widget_shown());
    if (v->shadow != nullptr) {
      v->shadow->set_shadow(v->visual, QRectF(ov.x, ov.y, ov.width, ov.height));
      v->shadow->setVisible(v->visible);
      v->shadow->raise();
    }
    sync_layer_effect(*v);  // the shadow's pivot follows its top-layer position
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
  if (virtual_focused_node_ != 0u) return virtual_focused_node_;
  const QWidget* fw = owner_->focusWidget();
  return fw != nullptr && owner_->isAncestorOf(fw) ? node_id_at_or_above(fw) : 0u;
}

void NvQtWidget::Impl::clear_virtual_focus() {
  if (virtual_focused_node_ == 0u) return;
  const uint32_t prev = std::exchange(virtual_focused_node_, 0u);
  (void)dispatch_focus(prev, false);
}

bool NvQtWidget::Impl::focus_virtual_node(uint32_t target_id) {
  if (target_id == 0u) { clear_virtual_focus(); return false; }
  const uint32_t prev = focused_node();
  QWidget* host_w = owner_;
  if (auto guard = session().runtime().acquire_scene()) {
    const auto& s = guard->reader();
    for (uint32_t cur = target_id, hops = 0u; cur != 0u && hops < s.node_capacity(); ++hops) {
      if (QtNodeView* v = find(cur); v != nullptr && v->widget != nullptr) { host_w = v->widget; break; }
      const uint32_t idx = host::node_index(cur);
      const NvNodeRow* row = s.is_live(idx) ? s.row(idx) : nullptr;
      if (row == nullptr || idx == host::kRootIndex || row->parent == cur) break;
      cur = row->parent;
    }
  }
  virtual_focused_node_ = target_id;
  if (host_w != nullptr && owner_->focusWidget() != host_w) {
    const bool prev_sup = std::exchange(suppressing_native_focus_, true);
    host_w->setFocus(Qt::TabFocusReason);
    suppressing_native_focus_ = prev_sup;
  }
  if (prev != target_id) {
    if (prev != 0u) (void)dispatch_focus(prev, false);
    (void)dispatch_focus(target_id, true);
  }
  return true;
}

bool NvQtWidget::Impl::trap_tab(bool next) {
  const bool has_modal = tree_.top_layer().topmost_modal() != 0u;
  uint32_t target_id = 0u;
  uint32_t out_flags = 0u;
  const uint8_t dir = next ? NV_FOCUS_DIR_NEXT : NV_FOCUS_DIR_PREV;
  const uint32_t trav_flags =
      NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW | (has_modal ? 0u : NV_FOCUS_TRAVERSE_NO_WRAP);
  if (session().runtime().focus_traverse(focused_node(), dir, trav_flags,
                                         &target_id, &out_flags) == NV_RUNTIME_OK) {
    if ((out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
      const auto alive = alive_token();
      (void)pump();
      if (!alive->load(std::memory_order_acquire)) return true;
    }
    if (target_id != 0u) {
      if (QtNodeView* v = find(target_id); v != nullptr) {
        clear_virtual_focus();
        if (v->kind == NativeKind::NativeComponent) {
          QtWidgetSyncContext ctx{owner_, this};
          if (native_components_.focus_native(v->primary_slot, ctx, v->widget)) return true;
        }
        if (v->widget != nullptr && tab_candidate(v->widget, owner_) &&
            v->widget != owner_->focusWidget()) {
          v->widget->setFocus(next ? Qt::TabFocusReason : Qt::BacktabFocusReason);
          if (owner_->focusWidget() == v->widget || v->widget->hasFocus()) return true;
        }
      } else {
        return focus_virtual_node(target_id);
      }
    } else if (!has_modal) {
      clear_virtual_focus();
    }
  }
  if (!has_modal) return false;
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

bool NvQtWidget::Impl::settle_overlay_focus() {
  const auto alive = alive_token();
  return host::settle_overlay_focus(
      alive, session().runtime(), modal_focus_, [&] { return focused_node(); },
      [&](uint32_t node) {
        QtNodeView* v = node != 0u ? find(node) : nullptr;
        if (node != 0u && v == nullptr) { (void)focus_virtual_node(node); return; }
        clear_virtual_focus();
        if (!alive->load(std::memory_order_acquire)) return;
        QtWidgetSyncContext ctx{owner_, this};
        if (v != nullptr && v->kind == NativeKind::NativeComponent &&
            native_components_.focus_native(v->primary_slot, ctx, v->widget)) return;
        (v != nullptr ? v->widget : owner_)->setFocus(Qt::OtherFocusReason);  // owner: keys reach the root
      },
      [&] { (void)trap_tab(true); });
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
