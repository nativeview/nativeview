// `NvQtQuickItem` input: picking in paint order, press / link activation, pointer events with
// hover enter / leave per node, cursors, wheel scrolling (with chaining to outer scroll views),
// focus traversal, keyboard activation, and generic native-component event forwarding.
#include <nv/qt/quick_internal.hpp>

#include <QCoreApplication>
#include <QCursor>
#include <QGuiApplication>
#include <QInputMethod>
#include <QInputMethodEvent>
#include <QKeyEvent>
#include <QMouseEvent>
#include <QNativeGestureEvent>
#include <QPointingDevice>
#include <QTimer>
#include <QTouchEvent>
#include <QWheelEvent>

#include <nv/host/box_shape.hpp>
#include <nv/host/scroll_snap.hpp>
#include <nv/host/top_layer_scene.hpp>

#include <algorithm>
#include <cmath>
#include <utility>

namespace nv::qt {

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
bool passes_clip_path(const QuickNodeView& v, QPointF local) noexcept {
  if (!v.paint.visual.has_clip_path()) return true;
  return host::box_shape_contains_point(v.paint.visual.clip_path_bytes, static_cast<float>(local.x()),
                                         static_cast<float>(local.y()), static_cast<float>(v.local.width()),
                                         static_cast<float>(v.local.height()));
}

bool passes_border_shape(const QuickNodeView& v, QPointF local) noexcept {
  if (!v.paint.visual.has_border_shape()) return true;
  return host::box_shape_contains_point(v.paint.visual.border_shape_bytes, static_cast<float>(local.x()),
                                        static_cast<float>(local.y()), static_cast<float>(v.local.width()),
                                        static_cast<float>(v.local.height()));
}

QuickNodeView* pick_in(QuickNodeView& parent, QPointF p, QuickNodeView*& outset,
                       const host::Mat4& parent_mat = host::Mat4::identity(), bool parent_has_3d = false) {
  for (QuickNodeView* v : topmost_first(parent)) {
    if (!v->visible) continue;
    const bool has_3d = parent_has_3d || v->transform.has_3d();
    QPointF local = p - v->local.topLeft();
    host::Mat4 child_mat = parent_mat;
    bool backface_culled = false;
    if (has_3d) {
      if (!pick_step_3d(*v, p, parent_mat, local, child_mat, backface_culled)) continue;
    } else if (!v->transform.is_identity()) {
      const host::Affine2D m = v->transform.matrix(static_cast<float>(v->local.width()), static_cast<float>(v->local.height()));
      float x = 0.0f, y = 0.0f;
      if (!m.inverse_map(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y)) continue;
      local = QPointF(x, y);
    }
    if (!passes_clip_path(*v, local)) continue;
    const bool inside = !backface_culled && local.x() >= 0.0 && local.y() >= 0.0 && local.x() <= v->local.width() &&
                        local.y() <= v->local.height() && v->local.width() > 0.0 && v->local.height() > 0.0 &&
                        passes_border_shape(*v, local);
    if (!inside && v->clips) continue;
    QuickNodeView* sub_outset = nullptr;
    if (QuickNodeView* hit = pick_in(*v, has_3d ? p : (local + v->scroll), sub_outset, child_mat, has_3d)) return hit;
    const bool self_hittable = inside && !v->pointer_events_none;
    if (sub_outset != nullptr) {
      if (self_hittable) return sub_outset;
      if (outset == nullptr) outset = sub_outset;
      continue;
    }
    if (self_hittable) return v;
    if (!v->pointer_events_none && !v->hit_outset.is_zero() &&
        v->hit_outset.contains(static_cast<float>(local.x()), static_cast<float>(local.y()),
                               static_cast<float>(v->local.width()), static_cast<float>(v->local.height()))) {
      if (outset == nullptr) outset = v;
    }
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

QuickNodeView* NvQtQuickItem::Impl::pick(QPointF item_pos) {
  for (auto it = top_layers_.rbegin(); it != top_layers_.rend(); ++it) {
    QuickNodeView* ov = it->view;
    if (!ov->visible) continue;
    const NvOverlayItem& item = it->item;
    QPointF local = item_pos - QPointF(item.x, item.y);
    bool mapped = true;  // hit where it paints: through the overlay root's inverse `nv.transform`
    if (!ov->transform.is_identity()) {
      float x = 0.0f, y = 0.0f;
      if (ov->transform.has_3d()) {
        const host::Mat4 m3 = ov->transform.matrix_3d(item.width, item.height);
        mapped = !(ov->transform.is_backface_hidden() && m3.is_backface(item.width * 0.5f, item.height * 0.5f)) &&
                 m3.unproject_2d(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y);
      } else {
        mapped = ov->transform.matrix(item.width, item.height)
                     .inverse_map(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y);
      }
      local = QPointF(x, y);
    }
    if (!mapped || !passes_clip_path(*ov, local)) {
      if (host::overlay_blocks_input(item)) return nullptr;
      continue;
    }
    const bool inside = item.width > 0.0f && item.height > 0.0f && local.x() >= 0.0 && local.y() >= 0.0 &&
                        local.x() <= item.width && local.y() <= item.height && passes_border_shape(*ov, local);
    QuickNodeView* ov_outset = nullptr;
    if (inside || !ov->clips) {
      if (QuickNodeView* hit = pick_in(*ov, local + ov->scroll, ov_outset)) return hit;
    }
    if (ov_outset != nullptr) return ov_outset;
    if (inside && !ov->pointer_events_none) return ov;
    if (!ov->pointer_events_none && !ov->hit_outset.is_zero() &&
        ov->hit_outset.contains(static_cast<float>(local.x()), static_cast<float>(local.y()), item.width, item.height)) {
      return ov;
    }
    if (host::overlay_blocks_input(item)) return nullptr;  // modal barrier / scrim
  }
  QuickNodeView* root_outset = nullptr;
  if (QuickNodeView* hit = pick_in(root_, item_pos, root_outset)) return hit;
  return root_outset;
}

// --- Pointer -----------------------------------------------------------------------------------
//
// Every OS sample goes to the core pointer stage untargeted (`push_pointer_raw`): it alone runs
// the top-layer press (light dismiss, modal barrier), hit testing, W3C capture, `:hover` /
// `:active`, `Press`, and the gesture arena (tap vs touch scroll drag vs long press). The item
// keeps only press focus and the cursor.

struct PagingBefore {
  uint32_t id = 0u;
  QPointF offset;
  uint32_t requested_seq = 0u;
};

uint32_t NvQtQuickItem::Impl::pointer(NvInteractionEvent kind, QPointF pos, uint32_t id, uint8_t type,
                                      uint8_t button, uint16_t buttons, uint64_t timestamp_us) {
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && button == 0u) {
    yielded_native_pointers_.erase(id);
    QuickNodeView* hit = pick(pos);
    for (const QuickNodeView* v = hit; v != nullptr && v != &root_; v = v->parent) {
      if (v->native_item != nullptr && native_components_.owns_native_pointer(v->primary_slot, v->id, v->native_item)) {
        if (!tree_.top_layer().empty()) {
          const auto alive = alive_token();
          const host::PressResult r = session().press_top_layer(static_cast<float>(pos.x()),
                                                                static_cast<float>(pos.y()), hit != nullptr ? hit->id : 0u);
          if (!alive->load(std::memory_order_acquire)) return r.modal_barrier ? NV_POINTER_OUTCOME_MODAL_BARRIER : 0u;
          if (r.outcome == host::PressOutcome::LightDismiss) (void)sync();
          if (r.modal_barrier) return NV_POINTER_OUTCOME_MODAL_BARRIER;
        }
        yielded_native_pointers_.insert(id);
        return 0u;
      }
      if (v->top_layer) break;
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && yielded_native_pointers_.contains(id)) {
    if (type == NV_POINTER_TYPE_MOUSE && (buttons & 1u) == 0u) {
      yielded_native_pointers_.erase(id);
    } else {
      return 0u;
    }
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_CANCEL ||
              (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u)) &&
             yielded_native_pointers_.erase(id) > 0u) {
    return 0u;
  }
  std::vector<PagingBefore> paging_before;
  if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && (buttons != 0u || type == NV_POINTER_TYPE_TOUCH) &&
      !scrollers_.empty()) {
    for (const QuickNodeView* sc : scrollers_) {
      if (sc->has_scroll_snap() && !is_subtree_disabled(*sc)) {
        paging_before.push_back(PagingBefore{sc->id, sc->scroll, sc->last_requested_seq});
      }
    }
  }
  const auto alive = alive_token();
  const uint32_t outcome = dispatch_pointer_raw(kind, static_cast<float>(pos.x()), static_cast<float>(pos.y()), id,
                                                type, button, buttons, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  for (const PagingBefore& pb : paging_before) {
    if (const QuickNodeView* cur = find(pb.id);
        cur != nullptr && cur->has_scroll_snap() && !is_subtree_disabled(*cur) &&
        cur->last_requested_seq == pb.requested_seq && (cur->scroll - pb.offset).manhattanLength() > 0.5) {
      drag_snap_node_ = pb.id;
      break;
    }
  }
  if ((kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) &&
      drag_snap_node_ != 0u) {
    settle_scroll_snap(std::exchange(drag_snap_node_, 0u));
  }
  return outcome;
}

void NvQtQuickItem::Impl::press_focus(QPointF pos) {
  QuickNodeView* focus =
      nearest(pick(pos), [this](const QuickNodeView& v) { return v.keep_focus_on_press || is_node_focusable(v); });
  if (focus != nullptr && focus->keep_focus_on_press) return;  // focus (an active editor's) stays put
  set_focus(focus != nullptr ? focus->id : 0u);
}

void NvQtQuickItem::Impl::cancel_touches() {
  for (const auto [id, type] : std::exchange(touches_, {})) {
    (void)pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, QPointF(), id, type, 0u, 0u);
  }
}

void NvQtQuickItem::Impl::update_cursor(QPointF pos, bool inside) {
  // The nearest explicit cursor, else a hand over pressables, an I-beam over inputs.
  Qt::CursorShape shape = Qt::ArrowCursor;
  for (const QuickNodeView* v = inside ? pick(pos) : nullptr; v != nullptr && v != &root_; v = v->parent) {
    if (v->cursor != NV_CURSOR_KIND_AUTO) {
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

bool NvQtQuickItem::Impl::is_subtree_disabled(const QuickNodeView& v) const noexcept {
  for (const QuickNodeView* cur = &v; cur != nullptr; cur = cur->parent) {
    if (cur->disabled) return true;
  }
  return false;
}

QSizeF NvQtQuickItem::Impl::scroll_content_size(const QuickNodeView& v) const noexcept {
  qreal cw = v.local.width();
  qreal ch = v.local.height();
  for (const QuickNodeView* c : v.children) {
    cw = std::max(cw, c->local.right());
    ch = std::max(ch, c->local.bottom());
  }
  return QSizeF(cw, ch);
}

void NvQtQuickItem::Impl::cancel_scroll_snap(uint32_t node_id) noexcept {
  if (node_id == 0u || pending_snap_node_ == node_id) {
    pending_snap_node_ = 0u;
    if (scroll_settle_timer_ != nullptr) scroll_settle_timer_->stop();
  }
  if (node_id == 0u || drag_snap_node_ == node_id) drag_snap_node_ = 0u;
}

void NvQtQuickItem::Impl::schedule_scroll_snap(uint32_t node_id) {
  pending_snap_node_ = node_id;
  if (scroll_settle_timer_ != nullptr) scroll_settle_timer_->start();
}

void NvQtQuickItem::Impl::settle_scroll_snap(uint32_t node_id) {
  cancel_scroll_snap(node_id);
  if (syncing() || node_id == 0u) return;
  QuickNodeView* v = find(node_id);
  if (v == nullptr || !v->scrollable || !v->has_scroll_snap() || is_subtree_disabled(*v)) return;
  const bool has_item_snap = v->scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  const QSizeF content = scroll_content_size(*v);
  const float cw = static_cast<float>(content.width()), ch = static_cast<float>(content.height());
  const float cur_x = static_cast<float>(v->scroll.x()), cur_y = static_cast<float>(v->scroll.y());
  const host::SceneScrollSnapResult snap = host::resolve_session_scroll_snap(
      session().runtime(), node_id, cur_x, cur_y, cur_x, cur_y, 0.0f, 0.0f,
      static_cast<float>(v->local.width()), static_cast<float>(v->local.height()), cw, ch);
  const auto alive = alive_token();
  if (std::abs(snap.x - cur_x) > 0.5f || std::abs(snap.y - cur_y) > 0.5f) {
    if (const auto now = set_scroll_offset(node_id, snap.x, snap.y)) {
      v->scroll = *now;
      if (v->fading_edge_length > 0.0f) bump_paint(*v);
      else mark_dirty(*v);
    }
    (void)dispatch_scroll(node_id, snap.x, snap.y, cw, ch);
    if (!alive->load(std::memory_order_acquire)) return;
    v = find(node_id);
  }
  if (v != nullptr && v->scrollable && (v->scroll_paging || (has_item_snap && snap.snapped())) &&
      v->wants_scroll_snap && !is_subtree_disabled(*v)) {
    (void)dispatch_scroll_snap(node_id, snap.x, snap.y, cw, ch, snap.item_index_plus_one);
  }
}

bool NvQtQuickItem::Impl::wheel(QPointF pos, QPointF delta, uint64_t timestamp_us) {
  QuickNodeView* hit = pick(pos);
  if (hit == nullptr || hit == &root_) return false;
  std::vector<PagingBefore> paging_before;
  std::vector<uint32_t> prepare_candidates;
  for (const QuickNodeView* cur = hit; cur != nullptr && cur != &root_; cur = cur->parent) {
    if (cur->scrollable && !is_subtree_disabled(*cur)) {
      if (cur->has_scroll_snap()) paging_before.push_back(PagingBefore{cur->id, cur->scroll, cur->last_requested_seq});
      if (cur->wants_scroll_prepare) prepare_candidates.push_back(cur->id);
    }
    if (cur->top_layer) break;
  }
  const float scroll_dx = static_cast<float>(-delta.x());
  const float scroll_dy = static_cast<float>(-delta.y());
  const auto alive = alive_token();
  const bool consumed = dispatch_wheel(hit->id, scroll_dx, scroll_dy, 0u, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return consumed;
  if (consumed) {
    for (const uint32_t pid : prepare_candidates) {
      const QuickNodeView* cur = find(pid);
      if (cur == nullptr || !cur->scrollable || !cur->wants_scroll_prepare || is_subtree_disabled(*cur)) continue;
      const QSizeF content = scroll_content_size(*cur);
      host::ScrollPrepareRect prep{};
      if (host::scroll_prepare_rect(cur->scroll_axes, static_cast<float>(cur->scroll.x()),
                                    static_cast<float>(cur->scroll.y()), static_cast<float>(cur->local.width()),
                                    static_cast<float>(cur->local.height()), static_cast<float>(content.width()),
                                    static_cast<float>(content.height()), scroll_dx, scroll_dy, prep)) {
        (void)dispatch_scroll_prepare(pid, prep.x, prep.y, prep.width, prep.height);
        if (!alive->load(std::memory_order_acquire)) return consumed;
        break;
      }
    }
    for (const PagingBefore& pb : paging_before) {
      if (const QuickNodeView* cur = find(pb.id);
          cur != nullptr && cur->has_scroll_snap() && !is_subtree_disabled(*cur) &&
          cur->last_requested_seq == pb.requested_seq && (cur->scroll - pb.offset).manhattanLength() > 0.5) {
        schedule_scroll_snap(pb.id);
        break;
      }
    }
  }
  return consumed;
}

// --- Focus & keyboard --------------------------------------------------------------------------

void NvQtQuickItem::Impl::set_focus(uint32_t id) {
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

bool NvQtQuickItem::Impl::key(QKeyEvent& event) {
  const auto alive = alive_token();
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing =
      f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const MappedQtKey mapped = map_qt_key(event, composing);
  const bool owns_close_request = tree_.top_layer().owns_close_request(mapped.key);
  bool key_dispatched = false;
  if (!mapped.key.empty()) {
    QuickNodeView* listener =
        f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NV_INTERACTION_EVENT_KEY_DOWN); })
                     : nullptr;
    if (listener == nullptr && root_.wants(NV_INTERACTION_EVENT_KEY_DOWN)) listener = &root_;
    // A close-request key always reaches the app (the runtime closes the overlay when unconsumed).
    if (listener == nullptr && host::is_close_request_key(mapped.key)) listener = f != nullptr ? f : &root_;
    if (listener != nullptr) {
      key_dispatched = dispatch_key(listener->id, NV_INTERACTION_EVENT_KEY_DOWN, mapped.key, mapped.code,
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
      (void)activate(f->id, f->wants_press, static_cast<float>(f->local.width() * 0.5),
                     static_cast<float>(f->local.height() * 0.5));
      return true;
    }
  }
  return key_dispatched;
}

bool NvQtQuickItem::Impl::key_release(QKeyEvent& event) {
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing =
      f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const MappedQtKey mapped = map_qt_key(event, composing);
  if (mapped.key.empty()) return false;
  QuickNodeView* listener =
      f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NV_INTERACTION_EVENT_KEY_UP); })
                   : nullptr;
  if (listener == nullptr && root_.wants(NV_INTERACTION_EVENT_KEY_UP)) listener = &root_;
  if (listener == nullptr) return false;
  return dispatch_key(listener->id, NV_INTERACTION_EVENT_KEY_UP, mapped.key, mapped.code, mapped.flags,
                      mapped.key_code);
}

void NvQtQuickItem::Impl::ime(QInputMethodEvent& event) {
  QuickNodeView* f = find(focused_);
  if (f == nullptr || focused_ == 0u || f->disabled || f->native_item == nullptr) return;
  QCoreApplication::sendEvent(f->native_item, &event);
}

QVariant NvQtQuickItem::Impl::ime_query(Qt::InputMethodQuery query) const {
  const QuickNodeView* f = find(focused_);
  if (f == nullptr || focused_ == 0u || f->native_item == nullptr) {
    return query == Qt::ImEnabled ? QVariant(false) : QVariant();
  }
  return f->native_item->inputMethodQuery(query);
}

// --- NvQtQuickItem event handlers -------------------------------------------------------------

namespace {

/// W3C `button`: 0 primary, 1 auxiliary, 2 secondary.
uint8_t w3c_button(Qt::MouseButton b) { return b == Qt::RightButton ? 2u : (b == Qt::MiddleButton ? 1u : 0u); }

/// W3C `buttons` bitmask: 1 primary, 2 secondary, 4 auxiliary.
uint16_t w3c_buttons(Qt::MouseButtons b) {
  return static_cast<uint16_t>((b & Qt::LeftButton ? 1u : 0u) | (b & Qt::RightButton ? 2u : 0u) |
                               (b & Qt::MiddleButton ? 4u : 0u));
}

uint64_t qt_timestamp_us(const QInputEvent* event) noexcept {
  return event != nullptr ? static_cast<uint64_t>(event->timestamp()) * 1000ULL : 0u;
}

constexpr uint32_t kMouseId = 1u;  // the W3C mouse pointer id every host reports
constexpr uint32_t kKeepStream = NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;

}  // namespace

void NvQtQuickItem::mousePressEvent(QMouseEvent* event) {
  event->accept();
  impl_->mouse_pressed_ = true;
  const uint32_t outcome = impl_->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, event->position(), kMouseId,
                                          NV_POINTER_TYPE_MOUSE, w3c_button(event->button()),
                                          w3c_buttons(event->buttons()), qt_timestamp_us(event));
  if (event->button() == Qt::LeftButton && (outcome & NV_POINTER_OUTCOME_MODAL_BARRIER) == 0u) {
    impl_->press_focus(event->position());
  }
  // A claimed / consumed stream stays here: an enclosing `Flickable` must not steal it.
  setKeepMouseGrab((outcome & kKeepStream) != 0u);
}

void NvQtQuickItem::mouseMoveEvent(QMouseEvent* event) {
  const uint32_t outcome = impl_->pointer(NV_INTERACTION_EVENT_POINTER_MOVE, event->position(), kMouseId,
                                          NV_POINTER_TYPE_MOUSE, 0u, w3c_buttons(event->buttons()),
                                          qt_timestamp_us(event));
  if ((outcome & kKeepStream) != 0u) setKeepMouseGrab(true);
  impl_->update_cursor(event->position(), contains(event->position()));
}

void NvQtQuickItem::mouseReleaseEvent(QMouseEvent* event) {
  event->accept();
  impl_->mouse_pressed_ = event->buttons() != Qt::NoButton;
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_UP, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE,
                       w3c_button(event->button()), w3c_buttons(event->buttons()), qt_timestamp_us(event));
  setKeepMouseGrab(false);
}

void NvQtQuickItem::mouseUngrabEvent() {
  // Another item (a `Flickable`) took a pressed mouse: W3C `pointercancel`. Qt also ungrabs after
  // a normal release, which must not cancel (it would drop `:hover`).
  if (!std::exchange(impl_->mouse_pressed_, false)) return;
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, QPointF(), kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u);
}

void NvQtQuickItem::hoverMoveEvent(QHoverEvent* event) {
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_MOVE, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                       qt_timestamp_us(event));
  impl_->update_cursor(event->position(), true);
}

void NvQtQuickItem::hoverLeaveEvent(QHoverEvent* event) {
  // Qt reports an infinite position while no cursor was seen yet, and the core rejects those events.
  const QPointF at = event->position();
  const QPointF pos = std::isfinite(at.x()) && std::isfinite(at.y()) ? at : QPointF();
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_LEAVE, pos, kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u,
                       qt_timestamp_us(event));
  impl_->update_cursor(pos, false);
}

void NvQtQuickItem::touchEvent(QTouchEvent* event) {
  event->accept();
  if (event->type() == QEvent::TouchCancel) {
    impl_->cancel_touches();
    setKeepTouchGrab(false);
    return;
  }
  const bool pen = event->pointingDevice() != nullptr &&
                   event->pointingDevice()->type() == QInputDevice::DeviceType::Stylus;
  const uint8_t type = pen ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
  const uint64_t ts = qt_timestamp_us(event);
  uint32_t outcome = 0u;
  for (const QEventPoint& p : event->points()) {
    const auto id = static_cast<uint32_t>(p.id());
    NvInteractionEvent kind = NV_INTERACTION_EVENT_POINTER_MOVE;
    switch (p.state()) {
      case QEventPoint::Pressed: kind = NV_INTERACTION_EVENT_POINTER_DOWN; break;
      case QEventPoint::Released: kind = NV_INTERACTION_EVENT_POINTER_UP; break;
      case QEventPoint::Stationary: continue;
      default: break;
    }
    const bool first = impl_->touches_.empty();
    if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) impl_->touches_.emplace_back(id, type);
    if (kind == NV_INTERACTION_EVENT_POINTER_UP) std::erase_if(impl_->touches_, [id](auto t) { return t.first == id; });
    const uint64_t pt_ts = p.timestamp() != 0u ? static_cast<uint64_t>(p.timestamp()) * 1000ULL : ts;
    const uint32_t o = impl_->pointer(kind, p.position(), id, type, 0u,
                                      kind == NV_INTERACTION_EVENT_POINTER_UP ? 0u : 1u, pt_ts);
    if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && first && (o & NV_POINTER_OUTCOME_MODAL_BARRIER) == 0u) {
      impl_->press_focus(p.position());
    }
    outcome |= o;
  }
  if ((outcome & kKeepStream) != 0u) setKeepTouchGrab(true);
  if (impl_->touches_.empty()) setKeepTouchGrab(false);
}

void NvQtQuickItem::touchUngrabEvent() {
  impl_->cancel_touches();
  setKeepTouchGrab(false);
}

void NvQtQuickItem::wheelEvent(QWheelEvent* event) {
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
  const auto alive = impl_->alive_token();
  const bool scroll_end = event->phase() == Qt::ScrollEnd;
  event->setAccepted(impl_->wheel(event->position(), delta, qt_timestamp_us(event)));
  if (!alive->load(std::memory_order_acquire)) return;
  if (scroll_end && impl_->pending_snap_node_ != 0u) {
    impl_->settle_scroll_snap(impl_->pending_snap_node_);
  }
}

bool NvQtQuickItem::event(QEvent* event) {
  if (event->type() != QEvent::NativeGesture || !is_trackpad_gesture(*static_cast<QNativeGestureEvent*>(event))) {
    return QQuickItem::event(event);  // smart zoom, swipe, pan: not forwarded
  }
  // The item under the cursor owns the stream (no item below sees half of it).
  auto* ge = static_cast<QNativeGestureEvent*>(event);
  (void)impl_->dispatch_native_gesture(*ge, ge->position());
  event->accept();
  return true;
}

void NvQtQuickItem::keyPressEvent(QKeyEvent* event) {
  if (!impl_->key(*event)) QQuickItem::keyPressEvent(event);
}

void NvQtQuickItem::keyReleaseEvent(QKeyEvent* event) {
  if (!impl_->key_release(*event)) QQuickItem::keyReleaseEvent(event);
}

void NvQtQuickItem::inputMethodEvent(QInputMethodEvent* event) {
  impl_->ime(*event);
  event->accept();
}

QVariant NvQtQuickItem::inputMethodQuery(Qt::InputMethodQuery query) const {
  const QVariant own = impl_->ime_query(query);
  return own.isValid() ? own : QQuickItem::inputMethodQuery(query);
}

void NvQtQuickItem::focusOutEvent(QFocusEvent* event) {
  QQuickItem::focusOutEvent(event);
  const auto alive = impl_->alive_token();
  (void)impl_->cancel_native_gesture();
  if (!alive->load(std::memory_order_acquire)) return;
  impl_->set_focus(0u);
}

uint32_t NvQtQuickItem::hitTestNode(QPointF item_pos, bool interactive_only) const {
  QuickNodeView* hit = impl_->pick(item_pos);
  if (interactive_only) {
    hit = nearest(hit, [this](const QuickNodeView& v) {
      return v.interaction_events != 0u || v.activatable() || impl_->is_node_focusable(v) || v.scrollable;
    });
  }
  return hit != nullptr ? hit->id : 0u;
}

}  // namespace nv::qt
