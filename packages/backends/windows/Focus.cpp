// Keyboard and focus of `NvWinHost`: key dispatch (`Escape` / `GoBack` are plain keys; the
// runtime owns the close request), Enter / Space activation, logical focus, and Tab traversal
// scoped to the runtime's `topmost_modal` fact (plus the overlays above it).
#include <nv/windows/host.hpp>

#include <nv/host/interactive_control.hpp>

#include <algorithm>
#include <cmath>
#include <utility>
#include <vector>

namespace nv::win {

namespace {
template <typename DispatchFn, typename SyncFn>
bool dispatch_and_sync(bool syncing, uint32_t node_id, const std::shared_ptr<std::atomic<bool>>& alive,
                       uint32_t* out_disposition, DispatchFn&& dispatch_fn, SyncFn&& sync_fn) {
  if (syncing || node_id == 0u) {
    if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
    return false;
  }
  const auto guard = alive;
  const bool changed = dispatch_fn();
  if (guard->load(std::memory_order_acquire)) sync_fn();
  return changed;
}
}  // namespace

bool NvWinHost::dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                                uint32_t flags, uint32_t key_code, uint32_t* out_disposition) {
  return dispatch_and_sync(
      syncing_, node_id, alive_, out_disposition,
      [&] { return session_->dispatch_key_ex(node_id, kind, key, code, flags, key_code, out_disposition); },
      [&] { sync_views(); });
}

bool NvWinHost::dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                              uint32_t flags, uint32_t key_code) {
  return dispatch_key_ex(node_id, kind, key, code, flags, key_code, nullptr);
}

bool NvWinHost::dispatch_paste_ex(uint32_t node_id, std::optional<std::string_view> text,
                                  std::optional<std::string_view> html, std::span<const host::PasteFileSpan> files,
                                  bool truncated, uint32_t flags, uint32_t* out_disposition) {
  return dispatch_and_sync(
      syncing_, node_id, alive_, out_disposition,
      [&] { return session_->dispatch_paste_ex(node_id, text, html, files, truncated, flags, out_disposition); },
      [&] { sync_views(); });
}

bool NvWinHost::is_node_disabled(uint32_t node_id) const noexcept {
  for (const WinNodeVisual* v = tree_.find(node_id); v != nullptr; v = tree_.parent_in_layer(v)) {
    if (v->interaction.disabled || v->native_semantics.disabled) return true;
  }
  return false;
}

uint32_t NvWinHost::key_target(uint32_t start_id, NvInteractionEvent kind) const noexcept {
  if (start_id != 0u) {
    if (is_node_disabled(start_id)) return 0u;
    for (const WinNodeVisual* v = tree_.find(start_id); v != nullptr; v = tree_.parent_in_layer(v)) {
      if (v->wants(kind)) return v->id;
    }
    return start_id;
  }
  return tree_.root_id();
}

bool NvWinHost::set_focused_node(uint32_t node_id) {
  if (syncing_) return false;
  if (node_id != 0u && (tree_.find(node_id) == nullptr || is_node_disabled(node_id))) return false;
  if (focused_ == node_id) return false;
  const uint32_t prev = std::exchange(focused_, node_id);
  const auto alive = alive_;
  bool changed = false;
  if (prev != 0u && tree_.find(prev) != nullptr) {
    changed |= dispatch(session_->events().focus(prev, false));
    if (!alive->load(std::memory_order_acquire)) return changed;
  }
  if (focused_ != 0u && tree_.find(focused_) != nullptr) {
    changed |= dispatch(session_->events().focus(focused_, true));
    if (alive->load(std::memory_order_acquire) && has_keyboard_insets_ &&
        (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_VISIBLE) != 0u &&
        (last_keyboard_flags_ & NV_KEYBOARD_INSET_FLAG_OS_ADJUSTS_RESIZE) == 0u &&
        last_keyboard_height_ > 0.5f) {
      changed |= reveal_above_keyboard(focused_, last_keyboard_height_);
    }
  }
  return changed;
}

uint32_t NvWinHost::step_tab_focus(bool reverse) { return step_tab_focus_inner(reverse, nullptr); }

uint32_t NvWinHost::step_tab_focus_inner(bool reverse, bool* modal_trapped) {
  if (modal_trapped != nullptr) *modal_trapped = false;
  uint32_t next = 0u;
  uint32_t out_flags = 0u;
  const uint8_t dir = reverse ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT;
  const NvRuntimeStatus st = session_->runtime().focus_traverse(
      focused_, dir, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, &next, &out_flags);
  if (st != NV_RUNTIME_OK) return 0u;
  if (modal_trapped != nullptr) *modal_trapped = (out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED) != 0u;
  if ((out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
    const auto alive = alive_;
    (void)session_->pump();
    if (!alive->load(std::memory_order_acquire)) return 0u;
    sync_views();
    if (!alive->load(std::memory_order_acquire)) return 0u;
  }
  if (next == 0u) return 0u;
  (void)set_focused_node(next);
  return next;
}

KeyResult NvWinHost::handle_key(bool pressed, std::string_view key, std::string_view code, uint32_t flags,
                                 uint32_t key_code) {
  KeyResult r;
  r.focused_node = focused_;
  if (syncing_) return r;
  const auto alive = alive_;

  const NvInteractionEvent kind = pressed ? NV_INTERACTION_EVENT_KEY_DOWN : NV_INTERACTION_EVENT_KEY_UP;
  // `Escape` / `GoBack` are plain keys; an unconsumed one is the runtime's close request. The host
  // reports the key consumed iff an open overlay would close for it.
  const bool owns_close_request = pressed && tree_.top_layer().owns_close_request(key);
  uint32_t dispatch_flags = flags;
  if (pressed && focused_ != 0u &&
      (flags & (NV_EVENT_FLAG_COMPOSING | NV_EVENT_FLAG_IN_TEXT_INPUT)) == 0u) {
    if (auto g = session_->runtime().acquire_scene();
        g && host::is_interactive_activation_node(g->reader(), focused_)) {
      dispatch_flags |= NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL;
    }
  }
  const uint32_t target = key_target(focused_, kind);
  if (target != 0u) {
    const WinNodeVisual* tv = tree_.find(target);
    const bool listened = tv != nullptr && tv->wants(kind);
    uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
    r.changed = dispatch_key_ex(target, kind, key, code, dispatch_flags, key_code, &disp) || r.changed;
    r.dispatched = true;
    r.default_prevented = pressed && host::key_default_prevented(disp);
    r.handled = r.handled || listened || r.changed || owns_close_request || r.default_prevented;
    if (!alive->load(std::memory_order_acquire)) return r;
  }

  const bool no_cmd =
      (flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
  if (pressed && no_cmd && key == "Tab") {
    bool trapped = false;
    const uint32_t next = step_tab_focus_inner((flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u, &trapped);
    if (!alive->load(std::memory_order_acquire)) return r;
    r.focused_node = next != 0u ? next : focused_;
    r.handled = r.handled || next != 0u || trapped;
    return r;
  }

  if (pressed && !r.default_prevented && no_cmd && (key == "Enter" || key == " ") &&
      focused_ != 0u && !is_node_disabled(focused_)) {
    const WinNodeVisual* fv = tree_.find(focused_);
    if (fv != nullptr && !tree_.captures_text_keys(*fv)) {
      if (fv->wants(NV_INTERACTION_EVENT_PRESS)) {
        r.changed = simulate_press(fv->id, fv->local.width * 0.5f, fv->local.height * 0.5f) || r.changed;
        r.dispatched = true;
        r.handled = true;
        if (!alive->load(std::memory_order_acquire)) return r;
      }
    }
  }
  r.focused_node = focused_;
  return r;
}

namespace {

bool scroll_into_view_impl(NvWinHost& host,
                           NvWinVisualTree& tree,
                           std::shared_ptr<std::atomic<bool>> alive,
                           uint32_t node_id,
                           float bottom_limit_dips,
                           bool has_bottom_limit,
                           bool allow_horizontal) {
  // Stack-local storage is zero-alloc on trees <= 64 scroll ancestors and immune to nested re-entrancy.
  uint32_t stack_buf[64];
  size_t stack_len = 0u;
  std::vector<uint32_t> overflow;
  for (const WinNodeVisual* cur = tree.find(node_id); cur != nullptr; cur = tree.parent_in_layer(cur)) {
    if (const WinNodeVisual* p = tree.parent_in_layer(cur); p != nullptr && p->scrollable()) {
      if (stack_len < std::size(stack_buf)) stack_buf[stack_len++] = p->id;
      else overflow.push_back(p->id);
    }
  }
  const size_t total = stack_len + overflow.size();
  bool any_scrolled = false;
  for (size_t i = 0u; i < total; ++i) {
    if (!alive->load(std::memory_order_acquire)) return any_scrolled;
    const uint32_t sc_id = i < stack_len ? stack_buf[i] : overflow[i - stack_len];
    const WinNodeVisual* sc = tree.find(sc_id);
    const auto sc_frame = tree.frame_of(sc_id);
    const auto tgt_frame = tree.frame_of(node_id);
    if (sc == nullptr || !sc_frame || !tgt_frame) continue;
    const Rect& vp = sc_frame->rect;
    const Rect& tr = tgt_frame->rect;
    float dx = 0.0f, dy = 0.0f;
    if (allow_horizontal) {
      if (tr.x < vp.x) {
        dx = tr.x - vp.x;
      } else if (tr.right() > vp.right()) {
        dx = std::min(tr.right() - vp.right(), tr.x - vp.x);
      }
    }
    const float vp_bottom = has_bottom_limit ? std::min(vp.bottom(), bottom_limit_dips) : vp.bottom();
    if (vp_bottom > vp.y) {
      if (tr.y < vp.y) {
        dy = tr.y - vp.y;
      } else if (tr.bottom() > vp_bottom) {
        dy = std::min(tr.bottom() - vp_bottom, tr.y - vp.y);
      }
    }
    if (std::abs(dx) > 1e-3f || std::abs(dy) > 1e-3f) {
      const float prev_x = sc->scroll_x, prev_y = sc->scroll_y;
      if (host.dispatch_scroll(sc_id, prev_x + dx, prev_y + dy)) {
        if (!alive->load(std::memory_order_acquire)) return true;
        if (const WinNodeVisual* after = tree.find(sc_id);
            after != nullptr &&
            (std::abs(after->scroll_x - prev_x) > 1e-4f || std::abs(after->scroll_y - prev_y) > 1e-4f)) {
          any_scrolled = true;
        }
      }
    }
  }
  return any_scrolled;
}

}  // namespace

bool NvWinHost::scroll_into_view(uint32_t node_id) {
  if (syncing_ || node_id == 0u || tree_.find(node_id) == nullptr) return false;
  return scroll_into_view_impl(*this, tree_, alive_, node_id, 0.0f, false, true);
}

bool NvWinHost::reveal_above_keyboard(uint32_t node_id, float keyboard_height_dips) {
  if (syncing_ || node_id == 0u || tree_.find(node_id) == nullptr) return false;
  if (!std::isfinite(keyboard_height_dips) || keyboard_height_dips <= 0.5f) return false;
#ifdef NV_KEYBOARD_REVEAL_MARGIN_PX
  constexpr float kRevealMarginDips = static_cast<float>(NV_KEYBOARD_REVEAL_MARGIN_PX);
#else
  constexpr float kRevealMarginDips = 8.0f;
#endif
  const float limit_y = std::max(0.0f, config_.height - keyboard_height_dips - kRevealMarginDips);
  return scroll_into_view_impl(*this, tree_, alive_, node_id, limit_y, true, false);
}

}  // namespace nv::win
