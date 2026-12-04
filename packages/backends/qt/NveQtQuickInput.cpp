// `NveQtQuickItem` input: picking in paint order, press / link activation, pointer events with
// hover enter / leave per node, cursors, wheel scrolling (with chaining to outer scroll views),
// focus traversal, keyboard activation, and generic native-component event forwarding.
#include "NveQtQuickInternal.hpp"

#include <QCoreApplication>
#include <QCursor>
#include <QGuiApplication>
#include <QInputMethod>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QWheelEvent>

#include <nve/host/top_layer_scene.hpp>

#include <algorithm>

namespace nve::qt {

namespace {

/// Children in reverse paint order (topmost first): re-sorted only after the child list or a
/// child's paint order changed (`pick_order_dirty`), never allocated per pick.
std::span<QuickNodeView* const> topmost_first(QuickNodeView& v) {
  if (v.pick_order_dirty) {
    v.pick_order.assign(v.children.begin(), v.children.end());
    std::sort(v.pick_order.begin(), v.pick_order.end(),
              [](const QuickNodeView* a, const QuickNodeView* b) { return paints_before(b, a); });
    v.pick_order_dirty = false;
  }
  return v.pick_order;
}

/// `p` in `parent`'s content coordinates (its box origin, plus its scroll offset).
QuickNodeView* pick_in(QuickNodeView& parent, QPointF p) {
  for (QuickNodeView* v : topmost_first(parent)) {
    if (!v->visible) continue;
    const QPointF local = p - v->local.topLeft();
    const bool inside = local.x() >= 0.0 && local.y() >= 0.0 && local.x() <= v->local.width() &&
                        local.y() <= v->local.height() && v->local.width() > 0.0 && v->local.height() > 0.0;
    if (!inside && v->clips) continue;
    if (QuickNodeView* hit = pick_in(*v, local + v->scroll)) return hit;
    if (inside) return v;
  }
  return nullptr;
}

/// Nearest of `v` and its ancestors within the same portal layer (root excluded) satisfying `pred`.
template <class Pred>
QuickNodeView* nearest(QuickNodeView* v, Pred&& pred) {
  for (; v != nullptr && v->id != host::kRootIndex; v = v->parent) {
    if (pred(*v)) return v;
    if (v->top_layer) break;
  }
  return nullptr;
}

}  // namespace

QuickNodeView* NveQtQuickItem::Impl::pick(QPointF item_pos) {
  for (auto it = top_layers_.rbegin(); it != top_layers_.rend(); ++it) {
    QuickNodeView* ov = it->view;
    if (!ov->visible) continue;
    const NveOverlayItem& item = it->item;
    const QPointF local = item_pos - QPointF(item.x, item.y);
    const bool inside = host::TopLayerPolicy::contains(item, static_cast<float>(item_pos.x()),
                                                       static_cast<float>(item_pos.y()));
    if (inside || !ov->clips) {
      if (QuickNodeView* hit = pick_in(*ov, local + ov->scroll)) return hit;
    }
    if (inside) return ov;
    if (host::overlay_blocks_input(item)) return nullptr;  // modal barrier / scrim
  }
  return pick_in(root_, item_pos);
}

// --- Pointer -----------------------------------------------------------------------------------

void NveQtQuickItem::Impl::press(QPointF pos) {
  QuickNodeView* hit = pick(pos);
  if (!top_layers_.empty()) {
    const host::PressResult r =
        press_top_layer_at(static_cast<float>(pos.x()), static_cast<float>(pos.y()), hit != nullptr ? hit->id : 0u);
    if (r.modal_barrier) {
      pressed_ = 0u;
      return;
    }
    if (r.outcome == host::PressOutcome::LightDismiss) hit = pick(pos);  // the dismiss resynced: press what is below
  }
  QuickNodeView* focus = nearest(hit, [this](const QuickNodeView& v) { return is_node_focusable(v); });
  QuickNodeView* target = nearest(hit, [](const QuickNodeView& v) { return v.activatable(); });
  pressed_ = target != nullptr ? target->id : 0u;
  const uint32_t down = [&] {
    QuickNodeView* d = nearest(hit, [](const QuickNodeView& v) { return v.wants(NVE_INTERACTION_EVENT_POINTER_DOWN); });
    return d != nullptr ? d->id : 0u;
  }();
  set_focus(focus != nullptr ? focus->id : 0u);  // may dispatch: records can change
  if (const QuickNodeView* d = find(down); d != nullptr && down != 0u) {
    const QPointF local = pos - origin_of(*d);
    (void)dispatch_pointer(down, NVE_INTERACTION_EVENT_POINTER_DOWN, static_cast<float>(local.x()),
                           static_cast<float>(local.y()));
  }
}

void NveQtQuickItem::Impl::release(QPointF pos) {
  QuickNodeView* hit = pick(pos);
  if (QuickNodeView* up =
          nearest(hit, [](const QuickNodeView& v) { return v.wants(NVE_INTERACTION_EVENT_POINTER_UP); })) {
    const QPointF local = pos - origin_of(*up);
    (void)dispatch_pointer(up->id, NVE_INTERACTION_EVENT_POINTER_UP, static_cast<float>(local.x()),
                           static_cast<float>(local.y()));
    hit = pick(pos);  // the dispatch may have changed the scene
  }
  const uint32_t pressed = std::exchange(pressed_, 0u);
  QuickNodeView* target = nearest(hit, [pressed](const QuickNodeView& v) { return v.id == pressed; });
  if (pressed == 0u || target == nullptr || !target->activatable()) return;  // released elsewhere
  const QPointF local = pos - origin_of(*target);
  const std::string href = target->href;
  // May destroy records: touch nothing afterwards.
  (void)activate(pressed, target->wants_press, href, static_cast<float>(local.x()), static_cast<float>(local.y()));
}

void NveQtQuickItem::Impl::hover(QPointF pos, bool inside) {
  QuickNodeView* hit = inside ? pick(pos) : nullptr;
  std::vector<uint32_t> path;
  for (QuickNodeView* v = hit; v != nullptr && v != &root_; v = v->parent) {
    path.insert(path.begin(), v->id);
    if (v->top_layer) break;
  }
  // Leave nodes no longer hovered (deepest first), enter new ones (outermost first).
  const std::vector<uint32_t> before = std::exchange(hovered_, path);
  for (auto it = before.rbegin(); it != before.rend(); ++it) {
    if (std::find(path.begin(), path.end(), *it) != path.end()) continue;
    if (const QuickNodeView* v = find(*it); v != nullptr && v->wants(NVE_INTERACTION_EVENT_POINTER_LEAVE)) {
      (void)dispatch_pointer(*it, NVE_INTERACTION_EVENT_POINTER_LEAVE, 0.0f, 0.0f);
    }
  }
  for (const uint32_t id : path) {
    if (std::find(before.begin(), before.end(), id) != before.end()) continue;
    if (const QuickNodeView* v = find(id); v != nullptr && v->wants(NVE_INTERACTION_EVENT_POINTER_ENTER)) {
      const QPointF local = pos - origin_of(*v);
      (void)dispatch_pointer(id, NVE_INTERACTION_EVENT_POINTER_ENTER, static_cast<float>(local.x()),
                             static_cast<float>(local.y()));
    }
  }
  hit = inside ? pick(pos) : nullptr;
  if (QuickNodeView* mv =
          nearest(hit, [](const QuickNodeView& v) { return v.wants(NVE_INTERACTION_EVENT_POINTER_MOVE); })) {
    const QPointF local = pos - origin_of(*mv);
    (void)dispatch_pointer(mv->id, NVE_INTERACTION_EVENT_POINTER_MOVE, static_cast<float>(local.x()),
                           static_cast<float>(local.y()));
    hit = inside ? pick(pos) : nullptr;
  }
  // Cursor: the nearest explicit one, else a hand over pressables, an I-beam over inputs.
  Qt::CursorShape shape = Qt::ArrowCursor;
  for (const QuickNodeView* v = hit; v != nullptr && v != &root_; v = v->parent) {
    if (v->cursor != NVE_CURSOR_KIND_AUTO) {
      shape = qt_cursor_shape(v->cursor);
      break;
    }
    if (v->activatable()) {
      shape = Qt::PointingHandCursor;
      break;
    }
    if (v->captures_text_keys ||
        (v->native_item != nullptr && native_components_.captures_text_keys(v->primary_slot, v->native_item))) {
      shape = Qt::IBeamCursor;
      break;
    }
    if (v->top_layer) break;
  }
  if (owner_->cursor().shape() != shape) owner_->setCursor(shape);
}

bool NveQtQuickItem::Impl::wheel(QPointF pos, QPointF delta) {
  float rem_x = static_cast<float>(-delta.x());
  float rem_y = static_cast<float>(-delta.y());
  bool consumed_any = false;
  // Walk innermost -> outermost, honoring `scroll_axes` and per-axis `overscroll-behavior`.
  for (QuickNodeView* v = pick(pos); v != nullptr && v != &root_; v = v->top_layer ? nullptr : v->parent) {
    if (std::abs(rem_x) <= 1e-4f && std::abs(rem_y) <= 1e-4f) break;
    if (!v->scrollable) continue;
    const bool allow_x = v->scroll_axes == NVE_SCROLL_AXES_HORIZONTAL || v->scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool allow_y = v->scroll_axes == NVE_SCROLL_AXES_VERTICAL || v->scroll_axes == NVE_SCROLL_AXES_BOTH;
    const float try_x = allow_x ? rem_x : 0.0f;
    const float try_y = allow_y ? rem_y : 0.0f;
    const QPointF prev = v->scroll;
    if (std::abs(try_x) > 1e-4f || std::abs(try_y) > 1e-4f) {
      if (const std::optional<QPointF> now = scroll_by(v->id, try_x, try_y); now && *now != prev) {
        if (now->x() != prev.x()) rem_x = 0.0f;
        if (now->y() != prev.y()) rem_y = 0.0f;
        v->scroll = *now;
        mark_dirty(*v);
        QSizeF extent = v->local.size();
        for (const QuickNodeView* c : v->children) {
          extent = extent.expandedTo(QSizeF(c->local.right(), c->local.bottom()));
        }
        (void)dispatch_scroll(v->id, static_cast<float>(now->x()), static_cast<float>(now->y()),
                              static_cast<float>(extent.width()), static_cast<float>(extent.height()));
        consumed_any = true;
      }
    }
    if (allow_x && v->overscroll_behavior_x != NVE_OVERSCROLL_BEHAVIOR_AUTO) rem_x = 0.0f;
    if (allow_y && v->overscroll_behavior_y != NVE_OVERSCROLL_BEHAVIOR_AUTO) rem_y = 0.0f;
  }
  return consumed_any;
}

// --- Focus & keyboard --------------------------------------------------------------------------

void NveQtQuickItem::Impl::set_focus(uint32_t id) {
  if (id == focused_) return;
  const uint32_t before = std::exchange(focused_, id);
  const auto alive = alive_token();
  if (before != 0u) {
    if (QuickNodeView* prev = find(before); prev != nullptr && prev->native_item != nullptr) {
      QtQuickSyncContext ctx{owner_, this};
      native_components_.blur_native(prev->primary_slot, ctx, prev->native_item);
      if (!alive->load(std::memory_order_acquire)) return;
    }
  }
  if (id != 0u) {
    if (QuickNodeView* cur = find(id); cur != nullptr && cur->native_item != nullptr) {
      QtQuickSyncContext ctx{owner_, this};
      (void)native_components_.focus_native(cur->primary_slot, ctx, cur->native_item);
      if (!alive->load(std::memory_order_acquire)) return;
    }
  }
  if (id != 0u && !owner_->hasActiveFocus()) owner_->forceActiveFocus(Qt::MouseFocusReason);
  QGuiApplication::inputMethod()->update(Qt::ImQueryAll);
  if (id != 0u) a11y_focused(id);
  if (before != 0u && find(before) != nullptr) {
    (void)dispatch_focus(before, false);
    if (!alive->load(std::memory_order_acquire)) return;
  }
  if (id != 0u && find(id) != nullptr) (void)dispatch_focus(id, true);
}

bool NveQtQuickItem::Impl::key(QKeyEvent& event) {
  const auto alive = alive_token();
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing =
      f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const MappedQtKey mapped = map_qt_key(event, composing);
  const bool owns_close_request = tree_.top_layer().owns_close_request(mapped.key);
  bool key_dispatched = false;
  if (!mapped.key.empty()) {
    QuickNodeView* listener =
        f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NVE_INTERACTION_EVENT_KEY_DOWN); })
                     : nullptr;
    if (listener == nullptr && root_.wants(NVE_INTERACTION_EVENT_KEY_DOWN)) listener = &root_;
    // A close-request key always reaches the app (the runtime closes the overlay when unconsumed).
    if (listener == nullptr && host::is_close_request_key(mapped.key)) listener = f != nullptr ? f : &root_;
    if (listener != nullptr) {
      key_dispatched = dispatch_key(listener->id, NVE_INTERACTION_EVENT_KEY_DOWN, mapped.key, mapped.code,
                                    mapped.flags, mapped.key_code);
      if (!alive->load(std::memory_order_acquire)) return true;
      f = focused_ != 0u ? find(focused_) : nullptr;
    }
  }
  const int k = event.key();
  // Never hijack Tab/Enter/Space/text edits while an IME composition is active (matches GTK4 & Win32).
  if (composing) return false;
  // Consumed iff a listener took it or an open overlay closes for it (the runtime's request).
  if (host::is_close_request_key(mapped.key)) return key_dispatched || owns_close_request;
  if (k == Qt::Key_Tab || k == Qt::Key_Backtab) return step_tab(k == Qt::Key_Tab) || key_dispatched;
  if (f == nullptr) return key_dispatched;
  if (f->native_item != nullptr) {
    if (f->disabled) return true;
    event.setAccepted(false);
    QCoreApplication::sendEvent(f->native_item, &event);
    if (event.isAccepted()) return true;
    if (!alive->load(std::memory_order_acquire)) return true;
    f = focused_ != 0u ? find(focused_) : nullptr;
    if (f == nullptr) return key_dispatched;
  }
  const bool captures_text =
      f->captures_text_keys ||
      (f->native_item != nullptr && native_components_.captures_text_keys(f->primary_slot, f->native_item));
  if (!captures_text) {
    const bool is_enter = k == Qt::Key_Return || k == Qt::Key_Enter;
    if (f->activatable() && (is_enter || (k == Qt::Key_Space && f->wants_press))) {
      (void)activate(f->id, f->wants_press, f->href, static_cast<float>(f->local.width() * 0.5),
                     static_cast<float>(f->local.height() * 0.5));
      return true;
    }
  }
  return key_dispatched;
}

bool NveQtQuickItem::Impl::key_release(QKeyEvent& event) {
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing =
      f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const MappedQtKey mapped = map_qt_key(event, composing);
  if (mapped.key.empty()) return false;
  QuickNodeView* listener =
      f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NVE_INTERACTION_EVENT_KEY_UP); })
                   : nullptr;
  if (listener == nullptr && root_.wants(NVE_INTERACTION_EVENT_KEY_UP)) listener = &root_;
  if (listener == nullptr) return false;
  return dispatch_key(listener->id, NVE_INTERACTION_EVENT_KEY_UP, mapped.key, mapped.code, mapped.flags,
                      mapped.key_code);
}

void NveQtQuickItem::Impl::ime(QInputMethodEvent& event) {
  QuickNodeView* f = find(focused_);
  if (f == nullptr || focused_ == 0u || f->disabled || f->native_item == nullptr) return;
  QCoreApplication::sendEvent(f->native_item, &event);
}

QVariant NveQtQuickItem::Impl::ime_query(Qt::InputMethodQuery query) const {
  const QuickNodeView* f = find(focused_);
  if (f == nullptr || focused_ == 0u || f->native_item == nullptr) {
    return query == Qt::ImEnabled ? QVariant(false) : QVariant();
  }
  return f->native_item->inputMethodQuery(query);
}

// --- NveQtQuickItem event handlers -------------------------------------------------------------

void NveQtQuickItem::mousePressEvent(QMouseEvent* event) {
  if (event->button() != Qt::LeftButton) {
    event->ignore();
    return;
  }
  event->accept();
  impl_->press(event->position());
}

void NveQtQuickItem::mouseMoveEvent(QMouseEvent* event) { impl_->hover(event->position(), contains(event->position())); }

void NveQtQuickItem::mouseReleaseEvent(QMouseEvent* event) {
  event->accept();
  impl_->release(event->position());
}

void NveQtQuickItem::hoverMoveEvent(QHoverEvent* event) { impl_->hover(event->position(), true); }

void NveQtQuickItem::hoverLeaveEvent(QHoverEvent* event) { impl_->hover(event->position(), false); }

void NveQtQuickItem::wheelEvent(QWheelEvent* event) {
  // Pixel deltas from touchpads; one wheel notch (120) scrolls 48 px.
  const bool is_pixel = !event->pixelDelta().isNull();
  QPointF delta = is_pixel ? QPointF(event->pixelDelta())
                           : QPointF(event->angleDelta()) * (48.0 / 120.0);
  // Cross-platform Shift+Wheel normalization strictly for discrete mouse wheels (never touchpads;
  // zero macOS double-swap since dx != 0 skips).
  if (!is_pixel && (event->modifiers() & Qt::ShiftModifier) &&
      std::abs(delta.x()) < 1e-4 && std::abs(delta.y()) >= 1e-4) {
    delta = QPointF(delta.y(), 0.0);
  }
  event->setAccepted(impl_->wheel(event->position(), delta));
}

void NveQtQuickItem::keyPressEvent(QKeyEvent* event) {
  if (!impl_->key(*event)) QQuickItem::keyPressEvent(event);
}

void NveQtQuickItem::keyReleaseEvent(QKeyEvent* event) {
  if (!impl_->key_release(*event)) QQuickItem::keyReleaseEvent(event);
}

void NveQtQuickItem::inputMethodEvent(QInputMethodEvent* event) {
  impl_->ime(*event);
  event->accept();
}

QVariant NveQtQuickItem::inputMethodQuery(Qt::InputMethodQuery query) const {
  const QVariant own = impl_->ime_query(query);
  return own.isValid() ? own : QQuickItem::inputMethodQuery(query);
}

void NveQtQuickItem::focusOutEvent(QFocusEvent* event) {
  QQuickItem::focusOutEvent(event);
  impl_->set_focus(0u);
}

uint32_t NveQtQuickItem::hitTestNode(QPointF item_pos, bool interactive_only) const {
  QuickNodeView* hit = impl_->pick(item_pos);
  if (interactive_only) {
    hit = nearest(hit, [this](const QuickNodeView& v) {
      return v.interaction_events != 0u || v.activatable() || impl_->is_node_focusable(v) || v.scrollable;
    });
  }
  return hit != nullptr ? hit->id : 0u;
}

}  // namespace nve::qt
