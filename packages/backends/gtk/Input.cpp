// GTK4 keyboard dispatch (`GtkEventControllerKey`), Tab/Shift+Tab focus traversal, Enter/Space
// activation, and focus sync.
#include <nv/gtk/internal.hpp>

#include <nv/host/drag_events.hpp>
#include <nv/host/interactive_control.hpp>
#include <nv/host/scroll_snap.hpp>
#include <nv/host/scrollbar.hpp>

#include <gdk/gdkkeysyms.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <string>
#include <utility>
#include <vector>

namespace nv::gtk {

namespace {

bool is_view_focusable(const GtkNodeView& v, const std::vector<uint8_t>& facts) noexcept {
  const uint32_t idx = host::node_index(v.id);
  return !v.sem.disabled && (v.focusable || (idx < facts.size() && facts[idx] != 0u));
}

}  // namespace

namespace gtk_internal {

uint32_t gdk_modifier_flags(GdkModifierType state) noexcept {
  uint32_t flags = 0u;
  if ((state & (GDK_META_MASK | GDK_SUPER_MASK)) != 0) flags |= NV_EVENT_FLAG_MOD_META;
  if ((state & GDK_CONTROL_MASK) != 0) flags |= NV_EVENT_FLAG_MOD_CTRL;
  if ((state & GDK_SHIFT_MASK) != 0) flags |= NV_EVENT_FLAG_MOD_SHIFT;
  if ((state & GDK_ALT_MASK) != 0) flags |= NV_EVENT_FLAG_MOD_ALT;
  return flags;
}

MappedKey map_gdk_key(guint keyval, guint keycode, GdkModifierType state) {
  MappedKey out;
  out.key_code = keycode;
  out.flags = gdk_modifier_flags(state);

  switch (keyval) {
    case GDK_KEY_Tab:
    case GDK_KEY_KP_Tab:
      out.key = "Tab";
      out.code = "Tab";
      return out;
    case GDK_KEY_ISO_Left_Tab:
      out.key = "Tab";
      out.code = "Tab";
      out.flags |= NV_EVENT_FLAG_MOD_SHIFT;
      return out;
    case GDK_KEY_Return:
      out.key = "Enter";
      out.code = "Enter";
      return out;
    case GDK_KEY_KP_Enter:
      out.key = "Enter";
      out.code = "NumpadEnter";
      return out;
    case GDK_KEY_Escape:
      out.key = nv::host::CLOSE_KEY_ESCAPE;
      out.code = "Escape";
      return out;
    case GDK_KEY_BackSpace:
      out.key = "Backspace";
      out.code = "Backspace";
      return out;
    case GDK_KEY_Delete:
    case GDK_KEY_KP_Delete:
      out.key = "Delete";
      out.code = "Delete";
      return out;
    case GDK_KEY_space:
    case GDK_KEY_KP_Space:
      out.key = " ";
      out.code = "Space";
      return out;
    case GDK_KEY_Left:
    case GDK_KEY_KP_Left:
      out.key = "ArrowLeft";
      out.code = "ArrowLeft";
      return out;
    case GDK_KEY_Right:
    case GDK_KEY_KP_Right:
      out.key = "ArrowRight";
      out.code = "ArrowRight";
      return out;
    case GDK_KEY_Up:
    case GDK_KEY_KP_Up:
      out.key = "ArrowUp";
      out.code = "ArrowUp";
      return out;
    case GDK_KEY_Down:
    case GDK_KEY_KP_Down:
      out.key = "ArrowDown";
      out.code = "ArrowDown";
      return out;
    case GDK_KEY_Home:
    case GDK_KEY_KP_Home:
      out.key = "Home";
      out.code = "Home";
      return out;
    case GDK_KEY_End:
    case GDK_KEY_KP_End:
      out.key = "End";
      out.code = "End";
      return out;
    case GDK_KEY_Page_Up:
    case GDK_KEY_KP_Page_Up:
      out.key = "PageUp";
      out.code = "PageUp";
      return out;
    case GDK_KEY_Page_Down:
    case GDK_KEY_KP_Page_Down:
      out.key = "PageDown";
      out.code = "PageDown";
      return out;
    case GDK_KEY_Insert:
    case GDK_KEY_KP_Insert:
      out.key = "Insert";
      out.code = "Insert";
      return out;
    case GDK_KEY_Menu:
      out.key = "ContextMenu";
      out.code = "ContextMenu";
      return out;
    case GDK_KEY_Shift_L:
      out.key = "Shift";
      out.code = "ShiftLeft";
      return out;
    case GDK_KEY_Shift_R:
      out.key = "Shift";
      out.code = "ShiftRight";
      return out;
    case GDK_KEY_Control_L:
      out.key = "Control";
      out.code = "ControlLeft";
      return out;
    case GDK_KEY_Control_R:
      out.key = "Control";
      out.code = "ControlRight";
      return out;
    case GDK_KEY_Alt_L:
      out.key = "Alt";
      out.code = "AltLeft";
      return out;
    case GDK_KEY_Alt_R:
      out.key = "Alt";
      out.code = "AltRight";
      return out;
    case GDK_KEY_Super_L:
    case GDK_KEY_Meta_L:
      out.key = "Meta";
      out.code = "MetaLeft";
      return out;
    case GDK_KEY_Super_R:
    case GDK_KEY_Meta_R:
      out.key = "Meta";
      out.code = "MetaRight";
      return out;
    default: break;
  }
  if (keyval >= GDK_KEY_F1 && keyval <= GDK_KEY_F12) {
    const std::string fn = "F" + std::to_string((keyval - GDK_KEY_F1) + 1u);
    out.key = fn;
    out.code = fn;
    return out;
  }
  const gunichar ch = gdk_keyval_to_unicode(keyval);
  if (ch != 0u && !g_unichar_iscntrl(ch)) {
    std::array<char, 8> buf{};
    const gint len = g_unichar_to_utf8(ch, buf.data());
    if (len > 0) out.key.assign(buf.data(), static_cast<size_t>(len));
    if (ch >= 'a' && ch <= 'z') {
      out.code = std::string("Key") + static_cast<char>(ch - 'a' + 'A');
    } else if (ch >= 'A' && ch <= 'Z') {
      out.code = std::string("Key") + static_cast<char>(ch);
    } else if (ch >= '0' && ch <= '9') {
      out.code = std::string("Digit") + static_cast<char>(ch);
    }
  }
  return out;
}

}  // namespace gtk_internal

bool NvGtkHost::is_composing_node(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr && (*v)->kind == WidgetKind::NativeComponent &&
         components_.is_composing((*v)->primary_slot, (*v)->widget);
}

// --- Focus & keyboard --------------------------------------------------------------------------

void NvGtkHost::on_widget_focus_change(GtkNodeView& view, bool focused) {
  const uint32_t id = view.id;
  const auto alive = alive_;
  if (focused) {
    if (focused_node_id_ == id) return;
    if (focused_node_id_ != 0u && tree_.find(focused_node_id_) == nullptr) {
      const uint32_t prev_virtual = std::exchange(focused_node_id_, id);
      (void)dispatch_focus(prev_virtual, false);
      if (!alive->load(std::memory_order_acquire)) return;
    } else {
      focused_node_id_ = id;
    }
    (void)dispatch_focus(id, true);
    if (alive->load(std::memory_order_acquire) && focused_node_id_ == id) (void)reveal_focused_above_keyboard();
    return;
  }
  if (focused_node_id_ == id) focused_node_id_ = 0u;
  if (view.kind == WidgetKind::NativeComponent) {
    GtkNativeSyncContext ctx{root_widget_, this};
    components_.blur_native(view.primary_slot, ctx, view.widget);
    if (!alive->load(std::memory_order_acquire)) return;
  }
  (void)dispatch_focus(id, false);
}

bool NvGtkHost::set_focused_node(uint32_t node_id) {
  if (node_id == focused_node_id_) return node_id != 0u;
  GtkNodeView* target = nullptr;
  if (node_id != 0u) {
    GtkNodeView* const* found = tree_.find(node_id);
    if (found == nullptr || *found == nullptr) {
      // Inline focusable node (e.g. link inside a paragraph) has no dedicated GtkWidget: focus its
      // owning paragraph/root widget and track virtual focus by `node_id`.
      const uint32_t idx = host::node_index(node_id);
      if (idx >= focusable_facts_.size() || focusable_facts_[idx] == 0u) return false;
      const uint32_t prev_id = focused_node_id_;
      const auto alive = alive_;
      GtkWidget* owner_w = root_widget_;
      if (auto guard = session_->runtime().acquire_scene()) {
        const auto& s = guard->reader();
        for (uint32_t cur = node_id, hops = 0u; cur != 0u && hops < s.node_capacity(); ++hops) {
          if (GtkNodeView* const* ov = tree_.find(cur); ov != nullptr && *ov != nullptr) { owner_w = (*ov)->widget; break; }
          const uint32_t ci = host::node_index(cur);
          const NvNodeRow* row = s.is_live(ci) ? s.row(ci) : nullptr;
          if (row == nullptr || ci == host::kRootIndex || row->parent == cur) break;
          cur = row->parent;
        }
      }
      if (owner_w != nullptr) {
        if (!gtk_widget_get_focusable(owner_w)) gtk_widget_set_focusable(owner_w, TRUE);
        (void)gtk_widget_grab_focus(owner_w);
      }
      if (!alive->load(std::memory_order_acquire)) return false;
      if (prev_id != 0u && prev_id != node_id) {
        if (GtkNodeView* const* prev = tree_.find(prev_id); prev != nullptr && *prev != nullptr) on_widget_focus_change(**prev, false);
        else (void)dispatch_focus(prev_id, false);
        if (!alive->load(std::memory_order_acquire)) return false;
      }
      focused_node_id_ = node_id;
      (void)dispatch_focus(node_id, true);
      if (alive->load(std::memory_order_acquire) && focused_node_id_ == node_id) (void)reveal_focused_above_keyboard();
      return true;
    }
    target = *found;
    if (!is_view_focusable(*target, focusable_facts_) || target->sem.disabled) return false;
  }

  const uint32_t prev_id = focused_node_id_;
  const auto alive = alive_;
  if (target != nullptr) {
    if (!gtk_widget_get_focusable(target->widget)) gtk_widget_set_focusable(target->widget, TRUE);
    bool focused_native = false;
    if (target->kind == WidgetKind::NativeComponent) {
      GtkNativeSyncContext ctx{root_widget_, this};
      focused_native = components_.focus_native(target->primary_slot, ctx, target->widget);
    }
    if (!focused_native) (void)gtk_widget_grab_focus(target->widget);
  }
  if (!alive->load(std::memory_order_acquire)) return false;

  // Headless / unmapped GTK widgets may not emit focus-controller signals on `grab_focus`:
  // ensure host state and Blur/Focus/CompositionEnd events always stay in lockstep.
  if (prev_id != 0u && focused_node_id_ == prev_id) {
    if (GtkNodeView* const* prev = tree_.find(prev_id); prev != nullptr && *prev != nullptr) {
      on_widget_focus_change(**prev, false);
      if (!alive->load(std::memory_order_acquire)) return false;
    } else {
      focused_node_id_ = 0u;
    }
  }
  if (node_id != 0u && focused_node_id_ != node_id) {
    if (GtkNodeView* const* now = tree_.find(node_id); now != nullptr && *now != nullptr) {
      on_widget_focus_change(**now, true);
    }
  }
  return node_id == 0u ? (focused_node_id_ == 0u) : (focused_node_id_ == node_id);
}

bool NvGtkHost::step_tab_focus(bool reverse) {
  uint32_t target = 0u;
  uint32_t out_flags = 0u;
  const uint8_t dir = reverse ? NV_FOCUS_DIR_PREV : NV_FOCUS_DIR_NEXT;
  const NvRuntimeStatus st = session_->runtime().focus_traverse(
      focused_node_id_, dir, NV_FOCUS_TRAVERSE_SCROLL_INTO_VIEW, &target, &out_flags);
  if (st != NV_RUNTIME_OK) return false;
  const auto alive = alive_;
  if ((out_flags & NV_FOCUS_TRAVERSE_OUT_SCROLLED) != 0u) {
    (void)session_->pump();
    if (!alive->load(std::memory_order_acquire)) return true;
    sync_views();
    if (!alive->load(std::memory_order_acquire)) return true;
  }
  if (target == 0u) return (out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED) != 0u;
  return set_focused_node(target) || (out_flags & NV_FOCUS_TRAVERSE_OUT_TRAPPED) != 0u;
}

uint32_t NvGtkHost::find_key_target(uint32_t start_id, NvInteractionEvent kind) const noexcept {
  const auto wants_kind = [this, kind](const GtkNodeView* v) {
    return v != nullptr && !is_subtree_disabled(v) &&
           (kind == NV_INTERACTION_EVENT_KEY_DOWN ? v->wants_key_down : v->wants_key_up);
  };
  if (start_id != 0u) {
    auto& tree = const_cast<host::RetainedTree<Adapter>&>(tree_);
    if (GtkNodeView* const* found = tree.find(start_id); found != nullptr && *found != nullptr) {
      if (is_subtree_disabled(*found)) return 0u;
      int depth = 0;
      for (const GtkNodeView* v = *found; v != nullptr && depth < 512; v = logical_parent_of(v), ++depth) {
        if (wants_kind(v)) return v->id;
        if (tree_.top_layer().find(v->id) != nullptr) break;
      }
      return (*found)->id;
    }
    return root_disabled_ ? 0u : start_id;
  }
  if (root_disabled_) return 0u;
  uint32_t fallback = 0u;
  const_cast<host::RetainedTree<Adapter>&>(tree_).for_each_view([&](GtkNodeView* v) {
    if (fallback == 0u && wants_kind(v)) fallback = v->id;
  });
  return fallback != 0u ? fallback : 1u;  // root node id
}

bool NvGtkHost::handle_gdk_key(bool pressed, guint keyval, guint keycode, GdkModifierType state) {
  const gtk_internal::MappedKey mapped = gtk_internal::map_gdk_key(keyval, keycode, state);
  if (mapped.key.empty()) return false;

  const auto alive = alive_;
  const auto find_view = [&](uint32_t id) -> GtkNodeView* {
    return id != 0u && tree_.find(id) != nullptr ? *tree_.find(id) : nullptr;
  };
  GtkNodeView* focused = find_view(focused_node_id_);
  if (pressed && focused != nullptr && focused->kind == WidgetKind::NativeComponent) {
    GtkNativeSyncContext ctx{root_widget_, this};
    components_.on_before_key(focused->primary_slot, ctx, focused->widget);
    if (!alive->load(std::memory_order_acquire)) return true;
    focused = find_view(focused_node_id_);
  }
  const bool composing = focused != nullptr && focused->kind == WidgetKind::NativeComponent &&
                         components_.is_composing(focused->primary_slot, focused->widget);
  const bool focused_captures_text = focused != nullptr && (focused->captures_text_keys ||
      (focused->kind == WidgetKind::NativeComponent && components_.captures_text_keys(focused->primary_slot, focused->widget)));
  const bool in_interactive = pressed && !composing && !focused_captures_text && focused_node_id_ != 0u && [&] {
    auto g = session_->runtime().acquire_scene();
    return g && host::is_interactive_activation_node(g->reader(), focused_node_id_);
  }();
  const uint32_t flags = mapped.flags | (composing ? NV_EVENT_FLAG_COMPOSING : 0u) |
                         (focused_captures_text ? NV_EVENT_FLAG_IN_TEXT_INPUT : 0u) |
                         (in_interactive ? NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL : 0u);
  const NvInteractionEvent kind = pressed ? NV_INTERACTION_EVENT_KEY_DOWN : NV_INTERACTION_EVENT_KEY_UP;

  if (composing) {
    // Never hijack Tab/Enter/Space while IME composition is active; still notify key listeners.
    if (const uint32_t target = find_key_target(focused_node_id_, kind); target != 0u) {
      (void)dispatch_key(target, kind, mapped.key, mapped.code, flags, mapped.key_code);
    }
    return false;
  }

  const bool no_cmd_mods = (flags & (NV_EVENT_FLAG_MOD_CTRL | NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u;
  if (pressed && mapped.key == "Tab" && no_cmd_mods) {
    uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
    if (const uint32_t target = find_key_target(focused_node_id_, kind); target != 0u) {
      (void)dispatch_key_ex(target, kind, mapped.key, mapped.code, flags, mapped.key_code, &disp);
      if (!alive->load(std::memory_order_acquire) || host::key_default_prevented(disp)) return true;
    }
    return step_tab_focus((flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u);
  }
  const uint32_t target = find_key_target(focused_node_id_, kind);
  const GtkNodeView* tv = find_view(target);
  const bool listener_owned = tv != nullptr && !tv->sem.disabled &&
                              (kind == NV_INTERACTION_EVENT_KEY_DOWN ? tv->wants_key_down : tv->wants_key_up);
  uint32_t disp = NV_INPUT_DISPOSITION_PASS_THROUGH;
  const bool dispatched = target != 0u && dispatch_key_ex(target, kind, mapped.key, mapped.code, flags, mapped.key_code, &disp);
  if (!alive->load(std::memory_order_acquire) || (pressed && host::key_default_prevented(disp))) return true;
  const bool is_paste = pressed && (((flags & NV_EVENT_FLAG_MOD_CTRL) != 0u &&
      (flags & (NV_EVENT_FLAG_MOD_ALT | NV_EVENT_FLAG_MOD_META)) == 0u && (mapped.key == "v" || mapped.key == "V")) ||
      (mapped.key == "Insert" && (flags & NV_EVENT_FLAG_MOD_SHIFT) != 0u && no_cmd_mods));
  if (is_paste && handle_paste_shortcut(flags)) return true;

  // Re-fetch `focused` because `KeyDown` may have mutated or destroyed views.
  focused = find_view(focused_node_id_);
  if (focused == nullptr || is_subtree_disabled(focused)) return listener_owned || dispatched;

  const bool captures_text = focused->captures_text_keys ||
      (focused->kind == WidgetKind::NativeComponent && components_.captures_text_keys(focused->primary_slot, focused->widget));
  if (pressed && !captures_text && no_cmd_mods && (mapped.key == "Enter" || mapped.key == " ")) {
    if (focused->wants_press) { (void)simulate_press(focused->id); return true; }
  }
  return !captures_text && (listener_owned || dispatched);
}

gboolean NvGtkHost::on_key_pressed(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  const auto alive = host->alive_;
  GdkEvent* ev = ctrl != nullptr ? gtk_event_controller_get_current_event(GTK_EVENT_CONTROLLER(ctrl)) : nullptr;
  host->last_capture_key_ = {ev, ev != nullptr ? gdk_event_get_time(ev) : 0u, keyval, keycode, state, true};
  const bool handled = host->handle_gdk_key(true, keyval, keycode, state);
  if (handled && alive->load(std::memory_order_acquire)) host->last_capture_key_ = {};
  return handled ? TRUE : FALSE;
}
void NvGtkHost::on_key_released(GtkEventControllerKey* ctrl, guint keyval, guint keycode, GdkModifierType state, gpointer user_data) {
  auto* host = static_cast<NvGtkHost*>(user_data);
  GdkEvent* ev = ctrl != nullptr ? gtk_event_controller_get_current_event(GTK_EVENT_CONTROLLER(ctrl)) : nullptr;
  host->last_capture_key_ = {ev, ev != nullptr ? gdk_event_get_time(ev) : 0u, keyval, keycode, state, false};
  (void)host->handle_gdk_key(false, keyval, keycode, state);
}
gboolean NvGtkHost::on_key_pressed_bubble(GtkEventControllerKey*, guint, guint, GdkModifierType, gpointer u) { static_cast<NvGtkHost*>(u)->last_capture_key_ = {}; return FALSE; }
void NvGtkHost::on_key_released_bubble(GtkEventControllerKey*, guint, guint, GdkModifierType, gpointer u) { static_cast<NvGtkHost*>(u)->last_capture_key_ = {}; }

// --- Input dispatch ----------------------------------------------------------------------------

bool NvGtkHost::dispatch(const NvEvent& ev) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch(ev);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_table_event_text(uint64_t table, uint32_t node_id, uint32_t event_id,
                                           std::string_view text, uint32_t flags, std::array<uint32_t, 6> words) {
  if (syncing_) return false;
  const auto alive = alive_;  // the event sink may destroy this host during the dispatch
  const bool changed = session_->dispatch_table_event_text(table, node_id, event_id, text, flags, words);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

void NvGtkHost::defer_post_sync(std::function<void()> fn) {
  if (!fn) return;
  if (syncing_) {
    post_sync_actions_.push_back(std::move(fn));
  } else {
    fn();
  }
}

bool NvGtkHost::simulate_press(uint32_t node_id, float x, float y) {
  return dispatch(session_->events().press(node_id, x, y));
}

bool NvGtkHost::dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, data, flags);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_key_ex(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                                uint32_t flags, uint32_t key_code, uint32_t* out_disposition) {
  if (syncing_) {
    if (out_disposition != nullptr) *out_disposition = NV_INPUT_DISPOSITION_PASS_THROUGH;
    return false;
  }
  const auto alive = alive_;
  const bool changed = session_->dispatch_key_ex(node_id, kind, key, code, flags, key_code, out_disposition);
  if (!alive->load(std::memory_order_acquire)) return changed;
  sync_views();
  return changed;
}

bool NvGtkHost::dispatch_key(uint32_t node_id, NvInteractionEvent kind, std::string_view key, std::string_view code,
                              uint32_t flags, uint32_t key_code) {
  return dispatch_key_ex(node_id, kind, key, code, flags, key_code, nullptr);
}

bool NvGtkHost::dispatch_focus(uint32_t node_id, bool focused) {
  return dispatch(session_->events().focus(node_id, focused));
}

bool NvGtkHost::dispatch_scroll(uint32_t node_id, float offset_x, float offset_y, float content_width,
                                 float content_height) {
  if (node_id == 0u || !std::isfinite(offset_x) || !std::isfinite(offset_y)) return false;
  if (syncing_) {
    pending_scrolls_.push(host::PendingScroll{node_id, offset_x, offset_y, content_width, content_height});
    return true;
  }
  // Keep the runtime's scroll offset (hit testing, programmatic scroll clamping) in step with GTK.
  (void)session_->runtime().scroll_to(node_id, offset_x, offset_y);
  return dispatch(session_->events().scroll(node_id, offset_x, offset_y, content_width, content_height));
}

void NvGtkHost::drain_pending_scrolls() {
  if (draining_pending_scrolls_ || pending_scrolls_.empty()) return;
  draining_pending_scrolls_ = true;
  const auto alive = alive_;
  for (int drain = 0; drain < host::PendingScrollQueue::kMaxDrains && !pending_scrolls_.empty(); ++drain) {
    pending_scrolls_.take_into(pending_scroll_scratch_);
    for (const host::PendingScroll& s : pending_scroll_scratch_) {
      if (!alive->load(std::memory_order_acquire)) return;
      GtkNodeView* const* found = tree_.find(s.node_id);
      GtkNodeView* v = found != nullptr ? *found : nullptr;
      if (v == nullptr || v->kind != WidgetKind::Scrolled || is_subtree_disabled(v)) continue;
      (void)dispatch_scroll(s.node_id, s.x, s.y, s.content_width, s.content_height);
    }
  }
  if (!alive->load(std::memory_order_acquire)) return;
  pending_scrolls_.clear();
  draining_pending_scrolls_ = false;
}

bool NvGtkHost::dispatch_scroll_snap(uint32_t node_id, float offset_x, float offset_y, float content_width,
                                      float content_height, uint32_t item_index_plus_one) {
  if (syncing_) return false;
  return dispatch(
      session_->events().scroll_snap(node_id, offset_x, offset_y, content_width, content_height, item_index_plus_one));
}

bool NvGtkHost::dispatch_scroll_prepare(uint32_t node_id, float x, float y, float width, float height) {
  if (syncing_ || node_id == 0u || !std::isfinite(x) || !std::isfinite(y) || !std::isfinite(width) ||
      !std::isfinite(height) || width < 0.0f || height < 0.0f) {
    return false;
  }
  GtkNodeView* const* found = tree_.find(node_id);
  GtkNodeView* v = found != nullptr ? *found : nullptr;
  if (v == nullptr || v->kind != WidgetKind::Scrolled || !v->wants_scroll_prepare || is_subtree_disabled(v)) {
    return false;
  }
  const auto alive = alive_;
  const bool ok = session_->dispatch_ok(session_->events().scroll_prepare(node_id, x, y, width, height));
  if (alive->load(std::memory_order_acquire)) sync_views();
  return ok;
}

bool NvGtkHost::is_subtree_disabled(const GtkNodeView* view) const noexcept {
  if (root_disabled_) return true;
  int depth = 0;
  for (const GtkNodeView* v = view; v != nullptr && depth < 512; v = logical_parent_of(v), ++depth) {
    if (v->sem.disabled) return true;
  }
  return false;
}

void NvGtkHost::settle_scroll_snap(uint32_t node_id) {
  if (syncing_) return;
  const auto find_view = [&](uint32_t id) -> GtkNodeView* {
    GtkNodeView* const* f = tree_.find(id);
    return f != nullptr ? *f : nullptr;
  };
  GtkNodeView* v = find_view(node_id);
  if (v == nullptr || v->kind != WidgetKind::Scrolled || !v->has_scroll_snap() || is_subtree_disabled(v)) return;
  const bool has_item_snap = v->scroll_snap_axis != NV_SCROLL_SNAP_AXIS_NONE;
  gtk_internal::cancel_scroll_settle(*v);
  GtkScrolledWindow* sw = GTK_SCROLLED_WINDOW(v->widget);
  GtkAdjustment* hadj = gtk_scrolled_window_get_hadjustment(sw);
  GtkAdjustment* vadj = gtk_scrolled_window_get_vadjustment(sw);
  const float max_x = hadj != nullptr ? std::max(0.0f, static_cast<float>(gtk_adjustment_get_upper(hadj) - gtk_adjustment_get_page_size(hadj))) : 0.0f;
  const float cur_x = hadj != nullptr ? host::native_scroll_x_to_core(static_cast<float>(gtk_adjustment_get_value(hadj)), max_x, v->is_rtl) : 0.0f;
  const float cur_y = vadj != nullptr ? static_cast<float>(gtk_adjustment_get_value(vadj)) : 0.0f;
  const float vp_w = hadj != nullptr && gtk_adjustment_get_page_size(hadj) > 0.0 ? static_cast<float>(gtk_adjustment_get_page_size(hadj)) : v->local.width;
  const float vp_h = vadj != nullptr && gtk_adjustment_get_page_size(vadj) > 0.0 ? static_cast<float>(gtk_adjustment_get_page_size(vadj)) : v->local.height;
  const float cw = std::max(vp_w, hadj != nullptr && gtk_adjustment_get_upper(hadj) > 0.0 ? static_cast<float>(gtk_adjustment_get_upper(hadj)) : v->content_width());
  const float ch = std::max(vp_h, vadj != nullptr && gtk_adjustment_get_upper(vadj) > 0.0 ? static_cast<float>(gtk_adjustment_get_upper(vadj)) : v->content_height());
  const host::SceneScrollSnapResult snap = host::resolve_session_scroll_snap(
      session_->runtime(), node_id, cur_x, cur_y, cur_x, cur_y, 0.0f, 0.0f, vp_w, vp_h, cw, ch);
  const auto alive = alive_;
  if (std::abs(snap.x - cur_x) > 0.5f || std::abs(snap.y - cur_y) > 0.5f) {
    {
      host::ScopedBoolFlag guard(v->scrolling_programmatically);
      if (hadj != nullptr) gtk_adjustment_set_value(hadj, static_cast<double>(host::core_scroll_x_to_native(snap.x, max_x, v->is_rtl)));
      if (vadj != nullptr) gtk_adjustment_set_value(vadj, static_cast<double>(snap.y));
    }
    sync_sticky_for_scrolled_widget(*v);
    (void)dispatch_scroll(node_id, snap.x, snap.y, cw, ch);
    if (!alive->load(std::memory_order_acquire)) return;
    v = find_view(node_id);
  }
  if (v != nullptr && v->kind == WidgetKind::Scrolled &&
      (v->scroll_paging || (has_item_snap && snap.snapped())) && v->wants_scroll_snap && !is_subtree_disabled(v)) {
    (void)dispatch_scroll_snap(node_id, snap.x, snap.y, cw, ch, snap.item_index_plus_one);
  }
}

bool NvGtkHost::dispatch_external_drag(uint32_t node_id, NvDragDropEvent kind, float x, float y, uint32_t session_id,
                                        uint8_t drop_effect, std::span<const std::string> file_paths,
                                        std::string_view text) {
  if (syncing_ || node_id == 0u) return false;
  const uint64_t ts = host::EventFactory::now_us();
  const auto alive = alive_;
  bool ok = false;
  if (host::drag_event_forbids_payload_bytes(kind) || (file_paths.empty() && text.empty())) {
    const uint32_t count =
        !file_paths.empty()
            ? static_cast<uint32_t>(std::min<size_t>(file_paths.size(), size_t{NV_DRAG_MAX_FILES}))
            : (!text.empty() ? 1u : 0u);
    const NvEvent ev =
        host::make_external_drag_event(config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect, count);
    ok = session_->dispatch_ok(ev);
  } else {
    host::OwnedEvents evs;
    if (!host::push_external_drag_event(evs, config_.surface_id, node_id, ts, kind, x, y, session_id, drop_effect,
                                        file_paths, text)) {
      return false;
    }
    ok = session_->dispatch_ok(evs.batch());
  }
  if (!alive->load(std::memory_order_acquire)) return ok;
  sync_views();
  return ok;
}

bool NvGtkHost::simulate_external_file_drop(uint32_t node_id, std::span<const std::string> file_paths, float x,
                                             float y) {
  GtkNodeView* const* found = tree_.find(node_id);
  if (found == nullptr || *found == nullptr) return false;
  const GtkNodeView& v = **found;
  if (v.sem.disabled || !host::drag_accepts_external_drop(v.drag_accept, v.drag_events, !file_paths.empty(), false,
                                                          !file_paths.empty())) {
    return false;
  }
  const uint32_t sid = next_drag_session_id();
  const uint8_t eff = host::effective_drop_effect(v.drop_effect);
  const auto alive = alive_;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DRAG_ENTER, x, y, sid, eff, file_paths);
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DRAG_OVER, x, y, sid, eff, {});
  if (!alive->load(std::memory_order_acquire)) return true;
  (void)dispatch_external_drag(node_id, NV_DRAG_DROP_EVENT_DROP, x, y, sid, eff, file_paths);
  return true;
}

}  // namespace nv::gtk
