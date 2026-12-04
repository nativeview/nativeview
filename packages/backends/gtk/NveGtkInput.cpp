// GTK4 keyboard dispatch (`GtkEventControllerKey`), Tab/Shift+Tab focus traversal, Enter/Space
// activation, and focus sync.
#include "NveGtkInternal.hpp"

#include <gdk/gdkkeysyms.h>

#include <algorithm>
#include <array>
#include <string>
#include <utility>
#include <vector>

namespace nve::gtk {

namespace {

bool is_view_focusable(const GtkNodeView& v, const std::vector<uint8_t>& facts) noexcept {
  const uint32_t idx = host::node_index(v.id);
  return !v.sem.disabled && (v.focusable || (idx < facts.size() && facts[idx] != 0u));
}

void collect_tab_order(GtkWidget* container, const std::vector<uint8_t>& facts, std::vector<GtkNodeView*>& out) {
  for (GtkWidget* c = gtk_widget_get_first_child(container); c != nullptr; c = gtk_widget_get_next_sibling(c)) {
    if (!gtk_widget_get_visible(c)) continue;
    auto* v = static_cast<GtkNodeView*>(g_object_get_data(G_OBJECT(c), kViewKey));
    if (v != nullptr) {
      if (v->sem.disabled || v->sem.hidden) continue;
      if (is_view_focusable(*v, facts) && (!v->tab_index.has_value() || *v->tab_index >= 0)) out.push_back(v);
      if (v->content != nullptr) collect_tab_order(v->content, facts, out);
    } else {
      collect_tab_order(c, facts, out);
    }
  }
}

void open_link_widget(GtkWidget* widget, const std::string& href) {
  if (!host::openable_link(href)) return;
#if GTK_CHECK_VERSION(4, 10, 0)
  GtkUriLauncher* launcher = gtk_uri_launcher_new(href.c_str());
  GtkRoot* root = gtk_widget_get_root(widget);
  gtk_uri_launcher_launch(launcher, GTK_IS_WINDOW(root) ? GTK_WINDOW(root) : nullptr, nullptr, nullptr, nullptr);
  g_object_unref(launcher);
#else
  (void)widget;
#endif
}

}  // namespace

namespace gtk_internal {

MappedKey map_gdk_key(guint keyval, guint keycode, GdkModifierType state) {
  MappedKey out;
  out.key_code = keycode;
  if ((state & (GDK_META_MASK | GDK_SUPER_MASK)) != 0) out.flags |= NVE_EVENT_FLAG_MOD_META;
  if ((state & GDK_CONTROL_MASK) != 0) out.flags |= NVE_EVENT_FLAG_MOD_CTRL;
  if ((state & GDK_SHIFT_MASK) != 0) out.flags |= NVE_EVENT_FLAG_MOD_SHIFT;
  if ((state & GDK_ALT_MASK) != 0) out.flags |= NVE_EVENT_FLAG_MOD_ALT;

  switch (keyval) {
    case GDK_KEY_Tab:
    case GDK_KEY_KP_Tab:
      out.key = "Tab";
      out.code = "Tab";
      return out;
    case GDK_KEY_ISO_Left_Tab:
      out.key = "Tab";
      out.code = "Tab";
      out.flags |= NVE_EVENT_FLAG_MOD_SHIFT;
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
      out.key = nve::host::CLOSE_KEY_ESCAPE;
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

bool NveGtkHost::is_composing_node(uint32_t node_id) const noexcept {
  GtkNodeView* const* v = const_cast<host::RetainedTree<Adapter>&>(tree_).find(node_id);
  return v != nullptr && *v != nullptr && (*v)->kind == WidgetKind::NativeComponent &&
         components_.is_composing((*v)->primary_slot, (*v)->widget);
}

// --- Focus & keyboard --------------------------------------------------------------------------

void NveGtkHost::on_widget_focus_change(GtkNodeView& view, bool focused) {
  const uint32_t id = view.id;
  const auto alive = alive_;
  if (focused) {
    if (focused_node_id_ == id) return;
    focused_node_id_ = id;
    (void)dispatch_focus(id, true);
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

bool NveGtkHost::set_focused_node(uint32_t node_id) {
  if (node_id == focused_node_id_) return node_id != 0u;
  GtkNodeView* target = nullptr;
  if (node_id != 0u) {
    GtkNodeView* const* found = tree_.find(node_id);
    if (found == nullptr || *found == nullptr) return false;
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

bool NveGtkHost::step_tab_focus(bool reverse) {
  // The runtime's `topmost_modal` fact is the inert root; the host never re-derives it.
  const uint32_t modal_id = tree_.top_layer().topmost_modal();
  std::vector<GtkNodeView*> raw;
  if (modal_id != 0u) {
    const auto collect_view = [&](GtkNodeView* v) {
      if (v == nullptr || v->sem.disabled || v->sem.hidden) return;
      if (is_view_focusable(*v, focusable_facts_) && (!v->tab_index.has_value() || *v->tab_index >= 0)) raw.push_back(v);
      if (v->content != nullptr) collect_tab_order(v->content, focusable_facts_, raw);
    };
    const auto& overlays = tree_.top_layer().overlays();
    size_t first_active = overlays.size();
    for (size_t i = 0u; i < overlays.size(); ++i) {
      if (overlays[i].node_id == modal_id) {
        first_active = i;
        break;
      }
    }
    if (first_active < overlays.size()) {
      for (size_t i = first_active; i < overlays.size(); ++i) {
        if (GtkNodeView* const* ov = tree_.find(overlays[i].node_id); ov != nullptr) collect_view(*ov);
      }
    } else if (GtkNodeView* const* top = tree_.find(modal_id); top != nullptr) {
      collect_view(*top);
    }
    if (raw.empty()) return true;  // active modal traps Tab even with zero focusable descendants (or absent view)
  } else {
    collect_tab_order(root_widget_, focusable_facts_, raw);
    if (top_layer_fixed_ != nullptr && !tree_.top_layer().empty()) {
      collect_tab_order(top_layer_fixed_, focusable_facts_, raw);
    }
    if (raw.empty()) return false;
  }

  std::vector<GtkNodeView*> positive;
  std::vector<GtkNodeView*> natural;
  for (GtkNodeView* v : raw) {
    if (v->tab_index.has_value() && *v->tab_index > 0) {
      positive.push_back(v);
    } else {
      natural.push_back(v);
    }
  }
  std::stable_sort(positive.begin(), positive.end(),
                   [](const GtkNodeView* a, const GtkNodeView* b) { return *a->tab_index < *b->tab_index; });
  std::vector<GtkNodeView*> order;
  order.reserve(positive.size() + natural.size());
  order.insert(order.end(), positive.begin(), positive.end());
  order.insert(order.end(), natural.begin(), natural.end());

  const auto it = std::find_if(order.begin(), order.end(),
                               [&](const GtkNodeView* v) { return v->id == focused_node_id_; });
  size_t next_idx = 0u;
  if (it == order.end()) {
    next_idx = reverse ? order.size() - 1u : 0u;
  } else {
    const size_t cur = static_cast<size_t>(it - order.begin());
    next_idx = reverse ? (cur + order.size() - 1u) % order.size() : (cur + 1u) % order.size();
  }
  return set_focused_node(order[next_idx]->id);
}

uint32_t NveGtkHost::find_key_target(uint32_t start_id, NveInteractionEvent kind) const noexcept {
  const auto wants_kind = [kind](const GtkNodeView* v) {
    return v != nullptr && !v->sem.disabled &&
           (kind == NVE_INTERACTION_EVENT_KEY_DOWN ? v->wants_key_down : v->wants_key_up);
  };
  if (start_id != 0u) {
    auto& tree = const_cast<host::RetainedTree<Adapter>&>(tree_);
    if (GtkNodeView* const* found = tree.find(start_id); found != nullptr && *found != nullptr) {
      for (GtkWidget* w = (*found)->widget;
           w != nullptr && w != root_widget_ && w != top_layer_fixed_ && w != overlay_wrapper_;
           w = gtk_widget_get_parent(w)) {
        const auto* v = static_cast<const GtkNodeView*>(g_object_get_data(G_OBJECT(w), kViewKey));
        if (wants_kind(v)) return v->id;
      }
      if (!(*found)->sem.disabled) return (*found)->id;
      return 0u;
    }
  }
  uint32_t fallback = 0u;
  const_cast<host::RetainedTree<Adapter>&>(tree_).for_each_view([&](GtkNodeView* v) {
    if (fallback == 0u && wants_kind(v)) fallback = v->id;
  });
  return fallback != 0u ? fallback : 1u;  // root node id
}

bool NveGtkHost::handle_gdk_key(bool pressed, guint keyval, guint keycode, GdkModifierType state) {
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
  const uint32_t flags = mapped.flags | (composing ? NVE_EVENT_FLAG_COMPOSING : 0u);
  const NveInteractionEvent kind = pressed ? NVE_INTERACTION_EVENT_KEY_DOWN : NVE_INTERACTION_EVENT_KEY_UP;

  if (composing) {
    // Never hijack Tab/Enter/Space while IME composition is active; still notify key listeners.
    if (const uint32_t target = find_key_target(focused_node_id_, kind); target != 0u) {
      (void)dispatch_key(target, kind, mapped.key, mapped.code, flags, mapped.key_code);
    }
    return false;
  }

  const bool no_cmd_mods = (flags & (NVE_EVENT_FLAG_MOD_CTRL | NVE_EVENT_FLAG_MOD_ALT | NVE_EVENT_FLAG_MOD_META)) == 0u;
  const bool is_tab = mapped.key == "Tab" && no_cmd_mods;
  if (pressed && is_tab) {
    if (const uint32_t target = find_key_target(focused_node_id_, kind); target != 0u) {
      (void)dispatch_key(target, kind, mapped.key, mapped.code, flags, mapped.key_code);
      if (!alive->load(std::memory_order_acquire)) return true;
    }
    return step_tab_focus((flags & NVE_EVENT_FLAG_MOD_SHIFT) != 0u);
  }
  // `Escape` is a plain `KeyDown`: an unconsumed one becomes the runtime's single close request
  // ([INV:close-request-single-path]); the host never closes an overlay itself.

  const uint32_t target = find_key_target(focused_node_id_, kind);
  const GtkNodeView* tv = find_view(target);
  const bool listener_owned = tv != nullptr && !tv->sem.disabled &&
                              (kind == NVE_INTERACTION_EVENT_KEY_DOWN ? tv->wants_key_down : tv->wants_key_up);
  const bool dispatched =
      target != 0u && dispatch_key(target, kind, mapped.key, mapped.code, flags, mapped.key_code);
  if (!alive->load(std::memory_order_acquire)) return true;

  // Re-fetch `focused` because `KeyDown` may have mutated or destroyed views.
  focused = find_view(focused_node_id_);
  if (focused == nullptr || focused->sem.disabled) return listener_owned || dispatched;

  const bool captures_text =
      focused->captures_text_keys ||
      (focused->kind == WidgetKind::NativeComponent &&
       components_.captures_text_keys(focused->primary_slot, focused->widget));
  if (pressed && !captures_text && no_cmd_mods && (mapped.key == "Enter" || mapped.key == " ")) {
    if (focused->wants_press) {
      (void)simulate_press(focused->id);
      return true;
    }
    if (mapped.key == "Enter" && host::openable_link(focused->href)) {
      open_link_widget(focused->widget, focused->href);
      return true;
    }
  }
  // Let text-key-capturing native components process non-Tab typing, caret movement, and IME.
  return !captures_text && (listener_owned || dispatched);
}

gboolean NveGtkHost::on_key_pressed(GtkEventControllerKey*, guint keyval, guint keycode, GdkModifierType state,
                                    gpointer user_data) {
  return static_cast<NveGtkHost*>(user_data)->handle_gdk_key(true, keyval, keycode, state) ? TRUE : FALSE;
}

void NveGtkHost::on_key_released(GtkEventControllerKey*, guint keyval, guint keycode, GdkModifierType state,
                                 gpointer user_data) {
  (void)static_cast<NveGtkHost*>(user_data)->handle_gdk_key(false, keyval, keycode, state);
}

}  // namespace nve::gtk
