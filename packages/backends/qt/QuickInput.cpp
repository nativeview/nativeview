// `NvQtQuickItem` input: picking in paint order, press / link activation, pointer events,
// cursors, wheel scrolling, focus traversal, keyboard activation, selection, and native forwarding.
#include <nv/qt/quick_internal.hpp>

#include <QClipboard>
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
#include <nv/host/interactive_control.hpp>
#include <nv/host/scroll_snap.hpp>
#include <nv/host/top_layer_scene.hpp>

#include <algorithm>
#include <utility>

namespace nv::qt {

namespace {

std::span<QuickNodeView* const> topmost_first(QuickNodeView& v) {
  if (v.pick_order_dirty) {
    v.pick_order.assign(v.paint_order.rbegin(), v.paint_order.rend());
    v.pick_order_dirty = false;
  }
  return v.pick_order;
}

bool passes_clip_and_cutout(const QuickNodeView& v, QPointF local, float w, float h) noexcept {
  const float lx = static_cast<float>(local.x()), ly = static_cast<float>(local.y());
  if (v.paint.visual.has_clip_path() && !host::box_shape_contains_point(v.paint.visual.clip_path_bytes, lx, ly, w, h)) return false;
  return cutout_mask_contains_point(v.paint.visual.mask_image_bytes, lx, ly, w, h);
}

bool passes_border_shape(const QuickNodeView& v, QPointF local, float w, float h) noexcept {
  return !v.paint.visual.has_border_shape() ||
         host::box_shape_contains_point(v.paint.visual.border_shape_bytes, static_cast<float>(local.x()), static_cast<float>(local.y()), w, h);
}

QuickNodeView* pick_in(QuickNodeView& parent, QPointF p, QuickNodeView*& outset,
                       const host::Mat4& parent_mat = host::Mat4::identity(), bool parent_has_3d = false) {
  for (QuickNodeView* v : topmost_first(parent)) {
    if (v->display_none) continue;
    const QRectF& loc = v->effective_local();
    const bool has_3d = parent_has_3d || v->transform.has_3d();
    const float vw = static_cast<float>(loc.width()), vh = static_cast<float>(loc.height());
    QPointF local = p - loc.topLeft();
    host::Mat4 child_mat = parent_mat;
    bool backface_culled = false;
    if (has_3d) {
      if (!pick_step_3d(*v, p, parent_mat, local, child_mat, backface_culled)) continue;
    } else if (!v->transform.is_identity()) {
      float x = 0.0f, y = 0.0f;
      if (!v->transform.matrix(vw, vh).inverse_map(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y)) continue;
      local = QPointF(x, y);
    }
    if (!passes_clip_and_cutout(*v, local, vw, vh)) continue;
    const bool inside = !backface_culled && local.x() >= 0.0 && local.y() >= 0.0 && local.x() <= loc.width() &&
                        local.y() <= loc.height() && vw > 0.0f && vh > 0.0f && passes_border_shape(*v, local, vw, vh);
    if (!inside && v->clips) continue;
    QuickNodeView* sub_outset = nullptr;
    if (QuickNodeView* hit = pick_in(*v, has_3d ? p : (local + v->scroll), sub_outset, child_mat, has_3d)) return hit;
    const bool self_hittable = v->visible && inside && !v->pointer_events_none;
    if (sub_outset != nullptr) {
      if (self_hittable) return sub_outset;
      if (outset == nullptr) outset = sub_outset;
      continue;
    }
    if (self_hittable) return v;
    if (v->visible && !v->pointer_events_none && !v->hit_outset.is_zero() &&
        v->hit_outset.contains(static_cast<float>(local.x()), static_cast<float>(local.y()), vw, vh)) {
      if (outset == nullptr) outset = v;
    }
  }
  return nullptr;
}

template <class Pred>
QuickNodeView* nearest(QuickNodeView* v, Pred&& pred) {
  for (; v != nullptr && v->id != host::kRootIndex; v = v->parent) {
    if (pred(*v)) return v;
    if (v->top_layer) break;
  }
  return nullptr;
}

void collect_selectable_text(QuickNodeView* root, std::optional<uint32_t> scope_area_id,
                             std::vector<QuickNodeView*>& views, std::vector<host::SelectableTextNode>& nodes) {
  views.clear();
  size_t count = 0u;
  auto walk = [&](auto&& self, QuickNodeView* v) -> void {
    if (v == nullptr || v->display_none) return;
    if (v->visible && v->paint.content == NodeContent::Text && !v->paint.text_utf8.empty() &&
        (!scope_area_id.has_value() || v->paint.selection_area_id == *scope_area_id)) {
      views.push_back(v);
      push_selectable_node(nodes, count, v->id, v->paint.text_utf8, v->paint.user_select);
    }
    for (QuickNodeView* c : v->children) self(self, c);
  };
  walk(walk, root);
  nodes.resize(count);
}

uint8_t w3c_button(Qt::MouseButton b) { return b == Qt::RightButton ? 2u : (b == Qt::MiddleButton ? 1u : 0u); }
uint16_t w3c_buttons(Qt::MouseButtons b) {
  return static_cast<uint16_t>((b & Qt::LeftButton ? 1u : 0u) | (b & Qt::RightButton ? 2u : 0u) | (b & Qt::MiddleButton ? 4u : 0u));
}
uint64_t qt_timestamp_us(const QInputEvent* e) noexcept { return e != nullptr ? static_cast<uint64_t>(e->timestamp()) * 1000ULL : 0u; }

constexpr uint32_t kMouseId = 1u;
constexpr uint32_t kKeepStream = NV_POINTER_OUTCOME_CLAIMED | NV_POINTER_OUTCOME_CONSUMED;

}  // namespace

QuickNodeView* NvQtQuickItem::Impl::pick(QPointF item_pos) {
  for (auto it = top_layers_.rbegin(); it != top_layers_.rend(); ++it) {
    QuickNodeView* ov = it->view;
    if (ov->display_none) continue;
    const NvOverlayItem& item = it->item;
    QPointF local = item_pos - QPointF(item.x, item.y);
    bool mapped = true;
    if (!ov->transform.is_identity()) {
      float x = 0.0f, y = 0.0f;
      if (ov->transform.has_3d()) {
        const host::Mat4 m3 = ov->transform.matrix_3d(item.width, item.height);
        mapped = !(ov->transform.is_backface_hidden() && m3.is_backface(item.width * 0.5f, item.height * 0.5f)) &&
                 m3.unproject_2d(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y);
      } else {
        mapped = ov->transform.matrix(item.width, item.height).inverse_map(static_cast<float>(local.x()), static_cast<float>(local.y()), x, y);
      }
      local = QPointF(x, y);
    }
    if (!mapped || !passes_clip_and_cutout(*ov, local, item.width, item.height)) {
      if (host::overlay_blocks_input(item)) return nullptr;
      continue;
    }
    const bool inside = item.width > 0.0f && item.height > 0.0f && local.x() >= 0.0 && local.y() >= 0.0 &&
                        local.x() <= item.width && local.y() <= item.height && passes_border_shape(*ov, local, item.width, item.height);
    QuickNodeView* ov_outset = nullptr;
    if ((inside || !ov->clips)) if (QuickNodeView* hit = pick_in(*ov, local + ov->scroll, ov_outset)) return hit;
    if (ov_outset != nullptr) return ov_outset;
    if (ov->visible && inside && !ov->pointer_events_none) return ov;
    if (ov->visible && !ov->pointer_events_none && !ov->hit_outset.is_zero() &&
        ov->hit_outset.contains(static_cast<float>(local.x()), static_cast<float>(local.y()), item.width, item.height)) return ov;
    if (host::overlay_blocks_input(item)) return nullptr;
  }
  QuickNodeView* root_outset = nullptr;
  if (QuickNodeView* hit = pick_in(root_, item_pos, root_outset)) return hit;
  return root_outset;
}

struct PagingBefore { uint32_t id = 0u; QPointF offset; uint32_t requested_seq = 0u; };

uint32_t NvQtQuickItem::Impl::pointer(NvInteractionEvent kind, QPointF pos, uint32_t id, uint8_t type,
                                      uint8_t button, uint16_t buttons, uint64_t timestamp_us) {
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && button == 0u) {
    yielded_native_pointers_.erase(id);
    QuickNodeView* hit = pick(pos);
    for (const QuickNodeView* v = hit; v != nullptr && v != &root_; v = v->parent) {
      if (v->native_item != nullptr && native_components_.owns_native_pointer(v->primary_slot, v->id, v->native_item)) {
        if (!tree_.top_layer().empty()) {
          const auto alive = alive_token();
          const host::PressResult r = session().press_top_layer(static_cast<float>(pos.x()), static_cast<float>(pos.y()), hit != nullptr ? hit->id : 0u);
          if (!alive->load(std::memory_order_acquire)) return r.modal_barrier ? NV_POINTER_OUTCOME_MODAL_BARRIER : 0u;
          if (r.outcome == host::PressOutcome::LightDismiss) (void)sync();
          if (r.modal_barrier) return NV_POINTER_OUTCOME_MODAL_BARRIER;
        }
        yielded_native_pointers_.insert(id); return 0u;
      }
      if (v->top_layer) break;
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && yielded_native_pointers_.contains(id)) {
    if (type == NV_POINTER_TYPE_MOUSE && (buttons & 1u) == 0u) yielded_native_pointers_.erase(id);
    else return 0u;
  } else if ((kind == NV_INTERACTION_EVENT_POINTER_CANCEL || (kind == NV_INTERACTION_EVENT_POINTER_UP && button == 0u)) &&
             yielded_native_pointers_.erase(id) > 0u) {
    return 0u;
  }
  std::vector<PagingBefore> paging_before;
  if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && (buttons != 0u || type == NV_POINTER_TYPE_TOUCH) && !scrollers_.empty()) {
    for (const QuickNodeView* sc : scrollers_) {
      if (sc->has_scroll_snap() && !is_subtree_disabled(*sc)) paging_before.push_back({sc->id, sc->scroll, sc->last_requested_seq});
    }
  }
  const auto alive = alive_token();
  const uint32_t outcome = dispatch_pointer_raw(kind, static_cast<float>(pos.x()), static_cast<float>(pos.y()), id, type, button, buttons, timestamp_us);
  if (!alive->load(std::memory_order_acquire)) return outcome;
  for (const PagingBefore& pb : paging_before) {
    if (const QuickNodeView* cur = find(pb.id); cur != nullptr && cur->has_scroll_snap() && !is_subtree_disabled(*cur) &&
        cur->last_requested_seq == pb.requested_seq && (cur->scroll - pb.offset).manhattanLength() > 0.5) {
      drag_snap_node_ = pb.id; break;
    }
  }
  if ((kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) && drag_snap_node_ != 0u) {
    settle_scroll_snap(std::exchange(drag_snap_node_, 0u));
  }
  return outcome;
}

void NvQtQuickItem::Impl::press_focus(QPointF pos) {
  QuickNodeView* focus = nearest(pick(pos), [this](const QuickNodeView& v) { return v.keep_focus_on_press || is_node_focusable(v); });
  if (focus != nullptr && focus->keep_focus_on_press) return;
  set_focus(focus != nullptr ? focus->id : 0u);
}

void NvQtQuickItem::Impl::cancel_touches() {
  for (const auto [id, type] : std::exchange(touches_, {})) (void)pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, QPointF(), id, type, 0u, 0u);
}

void NvQtQuickItem::Impl::update_cursor(QPointF pos, bool inside) {
  Qt::CursorShape shape = Qt::ArrowCursor;
  for (const QuickNodeView* v = inside ? pick(pos) : nullptr; v != nullptr && v != &root_; v = v->parent) {
    if (v->cursor != NV_CURSOR_KIND_AUTO) { shape = qt_cursor_shape(v->cursor); break; }
    if (v->activatable()) { shape = Qt::PointingHandCursor; break; }
    if (v->captures_text_keys || (v->native_item != nullptr && native_components_.captures_text_keys(v->primary_slot, v->native_item))) {
      shape = Qt::IBeamCursor; break;
    }
    if (v->top_layer) break;
  }
  if (owner_->cursor().shape() != shape) owner_->setCursor(shape);
}

bool NvQtQuickItem::Impl::is_subtree_disabled(const QuickNodeView& v) const noexcept {
  for (const QuickNodeView* cur = &v; cur != nullptr; cur = cur->parent) if (cur->disabled) return true;
  return false;
}

QSizeF NvQtQuickItem::Impl::scroll_content_size(const QuickNodeView& v) const noexcept {
  return quick_scroll_content_size_of(v);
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
  const auto snap = host::resolve_session_scroll_snap(session().runtime(), node_id, cur_x, cur_y, cur_x, cur_y, 0.0f, 0.0f,
                                                      static_cast<float>(v->local.width()), static_cast<float>(v->local.height()), cw, ch);
  const auto alive = alive_token();
  if (std::abs(snap.x - cur_x) > 0.5f || std::abs(snap.y - cur_y) > 0.5f) {
    if (const auto now = set_scroll_offset(node_id, snap.x, snap.y)) {
      v->scroll = *now;
      update_sticky_for_scroller(node_id, static_cast<float>(now->x()), static_cast<float>(now->y())); sync_subtree_native_items(*v);
      if (v->fading_edge_length > 0.0f) bump_paint(*v); else mark_dirty(*v);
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
      if (cur->has_scroll_snap()) paging_before.push_back({cur->id, cur->scroll, cur->last_requested_seq});
      if (cur->wants_scroll_prepare) prepare_candidates.push_back(cur->id);
    }
    if (cur->top_layer) break;
  }
  const float scroll_dx = static_cast<float>(-delta.x()), scroll_dy = static_cast<float>(-delta.y());
  const auto alive = alive_token();
  const bool consumed = dispatch_wheel(hit->id, scroll_dx, scroll_dy, 0u, timestamp_us);
  if (!alive->load(std::memory_order_acquire) || !consumed) return consumed;
  for (const uint32_t pid : prepare_candidates) {
    const QuickNodeView* cur = find(pid);
    if (cur == nullptr || !cur->scrollable || !cur->wants_scroll_prepare || is_subtree_disabled(*cur)) continue;
    const QSizeF content = scroll_content_size(*cur);
    host::ScrollPrepareRect prep{};
    if (host::scroll_prepare_rect(cur->scroll_axes, static_cast<float>(cur->scroll.x()), static_cast<float>(cur->scroll.y()),
                                  static_cast<float>(cur->local.width()), static_cast<float>(cur->local.height()),
                                  static_cast<float>(content.width()), static_cast<float>(content.height()), scroll_dx, scroll_dy, prep)) {
      (void)dispatch_scroll_prepare(pid, prep.x, prep.y, prep.width, prep.height);
      if (!alive->load(std::memory_order_acquire)) return consumed;
      break;
    }
  }
  for (const PagingBefore& pb : paging_before) {
    if (const QuickNodeView* cur = find(pb.id); cur != nullptr && cur->has_scroll_snap() && !is_subtree_disabled(*cur) &&
        cur->last_requested_seq == pb.requested_seq && (cur->scroll - pb.offset).manhattanLength() > 0.5) {
      schedule_scroll_snap(pb.id); break;
    }
  }
  return consumed;
}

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
  if (before != 0u && find(before) != nullptr) { (void)dispatch_focus(before, false); if (!alive->load(std::memory_order_acquire)) return; }
  if (id != 0u && find(id) != nullptr) {
    (void)dispatch_focus(id, true);
    if (alive->load(std::memory_order_acquire) && focused_ == id) (void)reveal_focused_above_keyboard();
  }
}

bool NvQtQuickItem::Impl::key(QKeyEvent& event) {
  const auto alive = alive_token();
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing = f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const bool in_text = f != nullptr && (f->captures_text_keys || (f->native_item != nullptr && native_components_.captures_text_keys(f->primary_slot, f->native_item)));
  const MappedQtKey mapped = map_qt_key(event, composing);
  const bool in_interactive = !composing && !in_text && f != nullptr && runtime_session() != nullptr && [&] {
    auto g = runtime_session()->acquire_scene();
    return g && host::is_interactive_activation_node(g->reader(), f->id);
  }();
  const uint32_t key_flags = mapped.flags | (in_text ? NV_EVENT_FLAG_IN_TEXT_INPUT : 0u) | (in_interactive ? NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL : 0u);
  const bool owns_close = tree_.top_layer().owns_close_request(mapped.key);
  bool key_dispatched = false;
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  if (!mapped.key.empty()) {
    QuickNodeView* listener = f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NV_INTERACTION_EVENT_KEY_DOWN); }) : nullptr;
    if (listener == nullptr && root_.wants(NV_INTERACTION_EVENT_KEY_DOWN)) listener = &root_;
    if (listener == nullptr && host::is_close_request_key(mapped.key)) listener = f != nullptr ? f : &root_;
    if (listener != nullptr) {
      key_dispatched = dispatch_key_ex(listener->id, NV_INTERACTION_EVENT_KEY_DOWN, mapped.key, mapped.code, key_flags, mapped.key_code, &disp);
      if (!alive->load(std::memory_order_acquire)) return true;
      f = focused_ != 0u ? find(focused_) : nullptr;
    }
  }
  const int k = event.key();
  if (composing) return false;
  if (host::key_default_prevented(disp)) return true;
  if (event.matches(QKeySequence::Paste)) {
    if (handle_paste_shortcut(f, mapped.flags) || !alive->load(std::memory_order_acquire)) return true;
    f = focused_ != 0u ? find(focused_) : nullptr;
  }
  if (host::is_close_request_key(mapped.key)) return key_dispatched || owns_close;
  if (k == Qt::Key_Tab || k == Qt::Key_Backtab) return step_tab(k == Qt::Key_Tab) || key_dispatched;
  if (f == nullptr) return key_dispatched;
  if (f->native_item != nullptr) {
    if (f->disabled) return true;
    event.setAccepted(false); QCoreApplication::sendEvent(f->native_item, &event);
    if (event.isAccepted() || !alive->load(std::memory_order_acquire)) return true;
    f = focused_ != 0u ? find(focused_) : nullptr;
    if (f == nullptr) return key_dispatched;
  }
  const bool captures_text = f->captures_text_keys || (f->native_item != nullptr && native_components_.captures_text_keys(f->primary_slot, f->native_item));
  if (!captures_text && f->activatable() && (k == Qt::Key_Return || k == Qt::Key_Enter || (k == Qt::Key_Space && f->wants_press))) {
    (void)activate(f->id, f->wants_press, static_cast<float>(f->local.width() * 0.5), static_cast<float>(f->local.height() * 0.5));
    return true;
  }
  return key_dispatched;
}

bool NvQtQuickItem::Impl::key_release(QKeyEvent& event) {
  QuickNodeView* f = focused_ != 0u ? find(focused_) : nullptr;
  const bool composing = f != nullptr && f->native_item != nullptr && native_components_.is_composing(f->primary_slot, f->native_item);
  const MappedQtKey mapped = map_qt_key(event, composing);
  if (mapped.key.empty()) return false;
  QuickNodeView* listener = f != nullptr ? nearest(f, [](const QuickNodeView& v) { return v.wants(NV_INTERACTION_EVENT_KEY_UP); }) : nullptr;
  if (listener == nullptr && root_.wants(NV_INTERACTION_EVENT_KEY_UP)) listener = &root_;
  return listener != nullptr && dispatch_key(listener->id, NV_INTERACTION_EVENT_KEY_UP, mapped.key, mapped.code, mapped.flags, mapped.key_code);
}
void NvQtQuickItem::Impl::ime(QInputMethodEvent& event) {
  if (QuickNodeView* f = find(focused_); f != nullptr && focused_ != 0u && !f->disabled && f->native_item != nullptr)
    QCoreApplication::sendEvent(f->native_item, &event);
}
QVariant NvQtQuickItem::Impl::ime_query(Qt::InputMethodQuery query) const {
  const QuickNodeView* f = find(focused_);
  return (f == nullptr || focused_ == 0u || f->native_item == nullptr)
             ? (query == Qt::ImEnabled ? QVariant(false) : QVariant())
             : f->native_item->inputMethodQuery(query);
}

void NvQtQuickItem::Impl::handle_selection_pointer(NvInteractionEvent kind, QPointF pos, uint64_t ts_us, bool is_touch,
                                                   bool shift_extend) {
  if (const auto ep = tree_.scene_epoch()) selection_.sync_scene_epoch(*ep);
  auto collect_scope = [&](std::optional<uint32_t> scope_id) {
    QuickNodeView* start = (scope_id.has_value() && *scope_id != 0u) ? find(*scope_id) : &root_;
    collect_selectable_text(start != nullptr ? start : &root_, scope_id, sel_views_scratch_, sel_nodes_scratch_);
  };
  collect_scope(selection_.scope_id());
  auto& text_views = sel_views_scratch_; auto& nodes = sel_nodes_scratch_;
  const auto [adj_x, adj_y] = selection_.adjust_drag_point(static_cast<float>(pos.x()), static_cast<float>(pos.y()));
  const QPointF hit_pos(adj_x, adj_y);
  auto hit_text_point = [&](QPointF p, QuickNodeView** out_view = nullptr) -> std::optional<std::pair<uint32_t, uint32_t>> {
    QuickNodeView* hit = pick(p);
    while (hit != nullptr && hit != &root_ && hit->paint.content != NodeContent::Text) hit = hit->parent;
    if (hit == nullptr || hit->paint.content != NodeContent::Text) return std::nullopt;
    if (out_view != nullptr) *out_view = hit;
    for (uint32_t i = 0u; i < text_views.size(); ++i) {
      if (text_views[i] != hit) continue;
      const int u16 = hit->paint.text_layout.hit_test_utf16(p - origin_of(*hit) - hit->paint.content_box.topLeft());
      return std::make_pair(i, host::utf16_index_to_utf8_byte(hit->paint.text_utf8, static_cast<uint32_t>(std::max(0, u16))));
    }
    return std::nullopt;
  };
  bool changed = false;
  if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) {
    bool hit_handle = false;
    if ((is_touch || selection_.touch_handles()) && selection_.active()) {
      for (QuickNodeView* v : text_views) {
        const host::SelectionHandles& sh = v->paint.text_layout.painted_handles();
        if (!sh.has_start && !sh.has_end) continue;
        const QPointF rel = pos - origin_of(*v) - v->paint.content_box.topLeft();
        const float rx = static_cast<float>(rel.x()), ry = static_cast<float>(rel.y());
        if (sh.has_start && host::hit_test_selection_handle(sh.start, rx, ry)) { changed = selection_.begin_handle_drag(nodes, true, rx - sh.start.x, ry - (sh.start.top_y + sh.start.bottom_y) * 0.5f); hit_handle = true; break; }
        if (sh.has_end && host::hit_test_selection_handle(sh.end, rx, ry)) { changed = selection_.begin_handle_drag(nodes, false, rx - sh.end.x, ry - (sh.end.top_y + sh.end.bottom_y) * 0.5f); hit_handle = true; break; }
      }
    }
    if (!hit_handle) {
      QuickNodeView* hit_v = nullptr;
      collect_scope(std::nullopt);
      if (auto hit = hit_text_point(pos, &hit_v); hit.has_value() && hit_v != nullptr) {
        const uint32_t new_scope = hit_v->paint.selection_area_id;
        const bool scope_changed = new_scope != selection_.scope_id();
        if (scope_changed && selection_.active()) {
          selection_.clear();
          for (QuickNodeView* v : text_views) if (v->paint.live_selection.has_value()) { v->paint.live_selection.reset(); invalidate_node_paint(v->id); }
        }
        selection_.set_scope_id(new_scope);
        collect_scope(new_scope);
        hit = hit_text_point(pos);
        if (hit) changed = selection_.begin_press(nodes, hit->first, hit->second, ts_us, static_cast<float>(pos.x()), static_cast<float>(pos.y()), is_touch, shift_extend && !scope_changed);
      } else if (selection_.active()) { selection_.clear(); changed = true; }
    }
  } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE) {
    if (const auto hit = hit_text_point(hit_pos)) changed = selection_.update_drag(nodes, hit->first, hit->second);
  } else if (kind == NV_INTERACTION_EVENT_POINTER_UP || kind == NV_INTERACTION_EVENT_POINTER_CANCEL) { selection_.end_drag(); }
  if (!changed) return;
  for (QuickNodeView* v : text_views) {
    const auto span = selection_.span_for_node(nodes, v->id, v->paint.dark_scheme);
    if (v->paint.live_selection != span) { v->paint.live_selection = span; invalidate_node_paint(v->id); }
  }
}

bool NvQtQuickItem::Impl::handle_selection_key(const QKeyEvent& event) {
  if (const auto ep = tree_.scene_epoch()) selection_.sync_scene_epoch(*ep);
  const Qt::KeyboardModifiers mods = event.modifiers();
  const bool primary = (mods & (Qt::ControlModifier | Qt::MetaModifier)) != 0, shift = (mods & Qt::ShiftModifier) != 0;
  const uint32_t sid = selection_.scope_id();
  QuickNodeView* scope = sid != 0u ? find(sid) : &root_;
  collect_selectable_text(scope != nullptr ? scope : &root_, sid, sel_views_scratch_, sel_nodes_scratch_);
  auto& text_views = sel_views_scratch_; auto& nodes = sel_nodes_scratch_;
  auto sync_visuals = [&]() { for (QuickNodeView* v : text_views) { const auto sp = selection_.span_for_node(nodes, v->id, v->paint.dark_scheme); if (v->paint.live_selection != sp) { v->paint.live_selection = sp; invalidate_node_paint(v->id); } } };
  if (primary && event.key() == Qt::Key_A) { if (selection_.select_all(nodes)) { sync_visuals(); return true; } return false; }
  if (primary && event.key() == Qt::Key_C && selection_.active()) {
    if (const std::string copied = selection_.selected_text(nodes); !copied.empty()) {
      if (QClipboard* cb = QGuiApplication::clipboard()) cb->setText(QString::fromUtf8(copied.data(), static_cast<qsizetype>(copied.size())));
      return true;
    }
  }
  if (event.key() == Qt::Key_Escape && selection_.active()) { selection_.clear(); sync_visuals(); return true; }
  if (shift && selection_.has_anchor()) {
    const std::string_view kn = qt_selection_move_key(event.key());
    if (!kn.empty() && selection_.extend_shift_arrow(nodes, kn)) { sync_visuals(); return true; }
  }
  return false;
}

void NvQtQuickItem::mousePressEvent(QMouseEvent* event) {
  event->accept(); impl_->mouse_pressed_ = true;
  const uint32_t outcome = impl_->pointer(NV_INTERACTION_EVENT_POINTER_DOWN, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE,
                                          w3c_button(event->button()), w3c_buttons(event->buttons()), qt_timestamp_us(event));
  if (event->button() == Qt::LeftButton && (outcome & NV_POINTER_OUTCOME_MODAL_BARRIER) == 0u) {
    impl_->press_focus(event->position());
    if ((outcome & NV_POINTER_OUTCOME_CONSUMED) == 0u)
      impl_->handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_DOWN, event->position(), qt_timestamp_us(event), false, (event->modifiers() & Qt::ShiftModifier) != 0);
  }
  setKeepMouseGrab((outcome & kKeepStream) != 0u || impl_->selection_.dragging());
}

void NvQtQuickItem::mouseMoveEvent(QMouseEvent* event) {
  const uint32_t outcome = impl_->pointer(NV_INTERACTION_EVENT_POINTER_MOVE, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE,
                                          0u, w3c_buttons(event->buttons()), qt_timestamp_us(event));
  if (impl_->selection_.dragging() && (event->buttons() & Qt::LeftButton) != 0)
    impl_->handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_MOVE, event->position(), qt_timestamp_us(event), false);
  if ((outcome & kKeepStream) != 0u || impl_->selection_.dragging()) setKeepMouseGrab(true);
  impl_->update_cursor(event->position(), contains(event->position()));
}

void NvQtQuickItem::mouseReleaseEvent(QMouseEvent* event) {
  event->accept(); impl_->mouse_pressed_ = event->buttons() != Qt::NoButton;
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_UP, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE,
                       w3c_button(event->button()), w3c_buttons(event->buttons()), qt_timestamp_us(event));
  if (impl_->selection_.dragging()) impl_->handle_selection_pointer(NV_INTERACTION_EVENT_POINTER_UP, event->position(), qt_timestamp_us(event), false);
  setKeepMouseGrab(false);
}

void NvQtQuickItem::mouseUngrabEvent() {
  impl_->selection_.end_drag();
  if (std::exchange(impl_->mouse_pressed_, false))
    (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_CANCEL, QPointF(), kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u);
}

void NvQtQuickItem::hoverMoveEvent(QHoverEvent* event) {
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_MOVE, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u, qt_timestamp_us(event));
  impl_->update_cursor(event->position(), true);
}

void NvQtQuickItem::hoverLeaveEvent(QHoverEvent* event) {
  (void)impl_->pointer(NV_INTERACTION_EVENT_POINTER_LEAVE, event->position(), kMouseId, NV_POINTER_TYPE_MOUSE, 0u, 0u, qt_timestamp_us(event));
  impl_->update_cursor(event->position(), false);
}

void NvQtQuickItem::touchEvent(QTouchEvent* event) {
  event->accept();
  if (event->type() == QEvent::TouchCancel) { impl_->cancel_touches(); setKeepTouchGrab(false); return; }
  const uint8_t type = (event->pointingDevice() != nullptr && event->pointingDevice()->type() == QInputDevice::DeviceType::Stylus)
                           ? NV_POINTER_TYPE_PEN : NV_POINTER_TYPE_TOUCH;
  const uint64_t ts = qt_timestamp_us(event);
  uint32_t outcome = 0u;
  for (const QEventPoint& p : event->points()) {
    if (p.state() == QEventPoint::Stationary) continue;
    const auto id = static_cast<uint32_t>(p.id());
    const NvInteractionEvent kind = p.state() == QEventPoint::Pressed ? NV_INTERACTION_EVENT_POINTER_DOWN
                                  : p.state() == QEventPoint::Released ? NV_INTERACTION_EVENT_POINTER_UP : NV_INTERACTION_EVENT_POINTER_MOVE;
    const bool first = impl_->touches_.empty();
    if (kind == NV_INTERACTION_EVENT_POINTER_DOWN) impl_->touches_.emplace_back(id, type);
    if (kind == NV_INTERACTION_EVENT_POINTER_UP) std::erase_if(impl_->touches_, [id](auto t) { return t.first == id; });
    const uint64_t pt_ts = p.timestamp() != 0u ? static_cast<uint64_t>(p.timestamp()) * 1000ULL : ts;
    const uint32_t o = impl_->pointer(kind, p.position(), id, type, 0u, kind == NV_INTERACTION_EVENT_POINTER_UP ? 0u : 1u, pt_ts);
    if (kind == NV_INTERACTION_EVENT_POINTER_DOWN && first && (o & NV_POINTER_OUTCOME_MODAL_BARRIER) == 0u) {
      impl_->press_focus(p.position());
      if ((o & NV_POINTER_OUTCOME_CONSUMED) == 0u) impl_->handle_selection_pointer(kind, p.position(), pt_ts, true);
    } else if (kind == NV_INTERACTION_EVENT_POINTER_MOVE && impl_->selection_.dragging() && (o & NV_POINTER_OUTCOME_CONSUMED) == 0u) {
      impl_->handle_selection_pointer(kind, p.position(), pt_ts, true);
    } else if (kind == NV_INTERACTION_EVENT_POINTER_UP && impl_->selection_.dragging()) {
      impl_->handle_selection_pointer(kind, p.position(), pt_ts, true);
    }
    outcome |= o;
  }
  if ((outcome & kKeepStream) != 0u || impl_->selection_.dragging()) setKeepTouchGrab(true);
  if (impl_->touches_.empty()) setKeepTouchGrab(false);
}

void NvQtQuickItem::touchUngrabEvent() { impl_->selection_.end_drag(); impl_->cancel_touches(); setKeepTouchGrab(false); }

void NvQtQuickItem::wheelEvent(QWheelEvent* event) {
  const bool is_pixel = !event->pixelDelta().isNull();
  QPointF delta = is_pixel ? QPointF(event->pixelDelta()) : QPointF(event->angleDelta()) * (48.0 / 120.0);
  if (!is_pixel && (event->modifiers() & Qt::ShiftModifier) && std::abs(delta.x()) < 1e-4 && std::abs(delta.y()) >= 1e-4) {
    delta = QPointF(delta.y(), 0.0);
  }
  const auto alive = impl_->alive_token();
  const bool scroll_end = event->phase() == Qt::ScrollEnd;
  event->setAccepted(impl_->wheel(event->position(), delta, qt_timestamp_us(event)));
  if (alive->load(std::memory_order_acquire) && scroll_end && impl_->pending_snap_node_ != 0u) {
    impl_->settle_scroll_snap(impl_->pending_snap_node_);
  }
}

bool NvQtQuickItem::event(QEvent* event) {
  if (event->type() != QEvent::NativeGesture || !is_trackpad_gesture(*static_cast<QNativeGestureEvent*>(event))) return QQuickItem::event(event);
  auto* ge = static_cast<QNativeGestureEvent*>(event);
  (void)impl_->dispatch_native_gesture(*ge, ge->position());
  event->accept(); return true;
}

void NvQtQuickItem::keyPressEvent(QKeyEvent* event) { if (!impl_->key(*event) && !impl_->handle_selection_key(*event)) QQuickItem::keyPressEvent(event); }
void NvQtQuickItem::keyReleaseEvent(QKeyEvent* event) { if (!impl_->key_release(*event)) QQuickItem::keyReleaseEvent(event); }
void NvQtQuickItem::inputMethodEvent(QInputMethodEvent* event) { impl_->ime(*event); event->accept(); }
QVariant NvQtQuickItem::inputMethodQuery(Qt::InputMethodQuery query) const {
  const QVariant own = impl_->ime_query(query);
  return own.isValid() ? own : QQuickItem::inputMethodQuery(query);
}

void NvQtQuickItem::focusOutEvent(QFocusEvent* event) {
  QQuickItem::focusOutEvent(event);
  const auto alive = impl_->alive_token();
  (void)impl_->cancel_native_gesture();
  if (alive->load(std::memory_order_acquire)) impl_->set_focus(0u);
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
