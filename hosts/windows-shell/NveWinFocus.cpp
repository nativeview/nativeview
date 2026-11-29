// Keyboard and focus of `NveWinHost`: key dispatch (`Escape` / `GoBack` are plain keys; the
// runtime owns the close request), Enter / Space activation, logical focus, and Tab traversal
// scoped to the topmost top-layer modal (plus overlays above it) or `nve.accessibility.modal`.
#include "NveWinHost.hpp"

#include <nve/host/urls.hpp>

#include <algorithm>
#include <utility>
#include <vector>

namespace nve::win {

namespace {

bool is_tab_focusable(const WinNodeVisual& v) noexcept {
  const int16_t ti = v.interaction.tab_index.value_or(0);
  if (v.interaction.disabled || ti < 0) return false;
  return v.kind == host::NodeKind::TextInput || v.interaction.focusable ||
         (v.interaction.tab_index.has_value() && *v.interaction.tab_index >= 0) ||
         v.wants(NVE_INTERACTION_EVENT_PRESS) || v.wants(NVE_INTERACTION_EVENT_FOCUS) ||
         v.wants(NVE_INTERACTION_EVENT_KEY_DOWN) || v.wants(NVE_INTERACTION_EVENT_KEY_UP) ||
         host::openable_link(v.href);
}

bool is_node_shown(const WinNodeVisual& v) noexcept {
  return !v.display_none && v.visual.visibility != NVE_VISIBILITY_HIDDEN && v.visual.opacity > 0.001f;
}

struct TabEntry {
  uint32_t id = 0u;
  int16_t tab_index = 0;
  size_t order = 0u;
};

void find_topmost_modal(const NveWinVisualTree& tree, std::span<const uint32_t> ids, bool visible,
                        uint32_t& modal_root) noexcept {
  for (const uint32_t id : ids) {
    const WinNodeVisual* v = tree.find(id);
    if (v == nullptr || v->display_none || v->interaction.disabled) continue;
    const bool v_vis = v->visual.visibility == NVE_VISIBILITY_HIDDEN    ? false
                       : v->visual.visibility == NVE_VISIBILITY_VISIBLE ? true
                                                                        : visible;
    if (!v_vis || v->visual.opacity <= 0.001f) continue;
    if (v->modal) modal_root = id;
    find_topmost_modal(tree, v->children, v_vis, modal_root);
  }
}

void collect_tab_candidates(const NveWinVisualTree& tree, std::span<const uint32_t> ids, bool visible,
                            std::vector<TabEntry>& out) {
  for (const uint32_t id : ids) {
    const WinNodeVisual* v = tree.find(id);
    if (v == nullptr || v->display_none || v->interaction.disabled) continue;
    const bool v_vis = v->visual.visibility == NVE_VISIBILITY_HIDDEN    ? false
                       : v->visual.visibility == NVE_VISIBILITY_VISIBLE ? true
                                                                        : visible;
    if (!v_vis || !is_node_shown(*v)) continue;
    if (is_tab_focusable(*v)) {
      out.push_back(TabEntry{id, v->interaction.tab_index.value_or(0), out.size()});
    }
    collect_tab_candidates(tree, v->children, v_vis, out);
  }
}


}  // namespace

bool NveWinHost::dispatch_key(uint32_t node_id, NveInteractionEvent kind, std::string_view key, std::string_view code,
                              uint32_t flags, uint32_t key_code) {
  if (syncing_ || node_id == 0u) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_key(node_id, kind, key, code, flags, key_code);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

bool NveWinHost::is_node_disabled(uint32_t node_id) const noexcept {
  for (const WinNodeVisual* v = tree_.find(node_id); v != nullptr; v = tree_.parent_in_layer(v)) {
    if (v->interaction.disabled) return true;
  }
  return false;
}

uint32_t NveWinHost::key_target(uint32_t start_id, NveInteractionEvent kind) const noexcept {
  if (start_id != 0u) {
    if (is_node_disabled(start_id)) return 0u;
    for (const WinNodeVisual* v = tree_.find(start_id); v != nullptr; v = tree_.parent_in_layer(v)) {
      if (v->wants(kind)) return v->id;
    }
    return start_id;
  }
  return tree_.root_id();
}

bool NveWinHost::set_focused_node(uint32_t node_id) {
  if (syncing_) return false;
  if (node_id != 0u && (tree_.find(node_id) == nullptr || is_node_disabled(node_id))) return false;
  if (focused_ == node_id) return false;
  const uint32_t prev = std::exchange(focused_, node_id);
  const auto alive = alive_;
  bool changed = false;
  if (prev != 0u) {
    if (const WinNodeVisual* pv = tree_.find(prev); pv != nullptr && pv->wants(NVE_INTERACTION_EVENT_BLUR)) {
      changed |= dispatch(session_->events().focus(prev, false));
      if (!alive->load(std::memory_order_acquire)) return changed;
    }
  }
  if (focused_ != 0u) {
    if (const WinNodeVisual* nv = tree_.find(focused_); nv != nullptr && nv->wants(NVE_INTERACTION_EVENT_FOCUS)) {
      changed |= dispatch(session_->events().focus(focused_, true));
    }
  }
  return changed;
}

uint32_t NveWinHost::step_tab_focus(bool reverse) { return step_tab_focus_inner(reverse, nullptr); }

uint32_t NveWinHost::step_tab_focus_inner(bool reverse, bool* modal_trapped) {
  if (modal_trapped != nullptr) *modal_trapped = false;
  // Scope traversal to the topmost top-layer modal and the overlays above it; without one, to the
  // topmost visible `nve.accessibility.modal` subtree when one is mounted.
  const host::TopLayerPolicy policy = tree_.top_layer();
  const auto overlays = policy.overlays();
  const size_t first_active = policy.topmost_modal_index();
  uint32_t modal_root = first_active < overlays.size() ? overlays[first_active].node_id : 0u;
  if (modal_root == 0u) {
    for (const NveOverlayItem& ov : overlays) {
      const uint32_t single[] = {ov.node_id};
      find_topmost_modal(tree_, single, true, modal_root);
    }
  }
  if (modal_root == 0u) {
    find_topmost_modal(tree_, tree_.root_children(), true, modal_root);
  }

  std::vector<TabEntry> candidates;
  if (first_active < overlays.size()) {
    for (size_t i = first_active; i < overlays.size(); ++i) {
      const uint32_t single[] = {overlays[i].node_id};
      collect_tab_candidates(tree_, single, true, candidates);
    }
  } else if (modal_root != 0u) {
    const uint32_t single[] = {modal_root};
    collect_tab_candidates(tree_, single, true, candidates);
  } else {
    collect_tab_candidates(tree_, tree_.root_children(), true, candidates);
    for (const NveOverlayItem& ov : overlays) {
      const uint32_t single[] = {ov.node_id};
      collect_tab_candidates(tree_, single, true, candidates);
    }
  }
  if (candidates.empty()) {
    if (modal_root != 0u && modal_trapped != nullptr) *modal_trapped = true;
    return 0u;
  }

  std::stable_sort(candidates.begin(), candidates.end(), [](const TabEntry& a, const TabEntry& b) {
    const bool a_pos = a.tab_index > 0;
    const bool b_pos = b.tab_index > 0;
    if (a_pos != b_pos) return a_pos;
    if (a_pos && a.tab_index != b.tab_index) return a.tab_index < b.tab_index;
    return a.order < b.order;
  });

  size_t next_idx = reverse ? candidates.size() - 1u : 0u;
  for (size_t i = 0u; i < candidates.size(); ++i) {
    if (candidates[i].id == focused_) {
      next_idx = reverse ? (i == 0u ? candidates.size() - 1u : i - 1u) : ((i + 1u) % candidates.size());
      break;
    }
  }
  const uint32_t next = candidates[next_idx].id;
  (void)set_focused_node(next);
  return next;
}

KeyResult NveWinHost::handle_key(bool pressed, std::string_view key, std::string_view code, uint32_t flags,
                                 uint32_t key_code, bool from_text_input) {
  KeyResult r;
  r.focused_node = focused_;
  if (syncing_) return r;
  const auto alive = alive_;

  const NveInteractionEvent kind = pressed ? NVE_INTERACTION_EVENT_KEY_DOWN : NVE_INTERACTION_EVENT_KEY_UP;
  // `Escape` / `GoBack` are plain keys; an unconsumed one is the runtime's close request. The host
  // reports the key consumed iff an open overlay would close for it.
  const bool owns_close_request =
      pressed && host::is_close_request_key(key) && tree_.top_layer().topmost_close_request_target() != 0u;
  const uint32_t target = key_target(focused_, kind);
  if (target != 0u) {
    const WinNodeVisual* tv = tree_.find(target);
    const bool listened = tv != nullptr && tv->wants(kind);
    r.changed = dispatch_key(target, kind, key, code, flags, key_code) || r.changed;
    r.dispatched = true;
    r.handled = r.handled || listened || r.changed || owns_close_request;
    if (!alive->load(std::memory_order_acquire)) return r;
  }

  const bool no_cmd =
      (flags & (NVE_EVENT_FLAG_MOD_CTRL | NVE_EVENT_FLAG_MOD_ALT | NVE_EVENT_FLAG_MOD_META)) == 0u;
  if (pressed && no_cmd && key == "Tab") {
    bool trapped = false;
    const uint32_t next = step_tab_focus_inner((flags & NVE_EVENT_FLAG_MOD_SHIFT) != 0u, &trapped);
    if (!alive->load(std::memory_order_acquire)) return r;
    r.focused_node = next != 0u ? next : focused_;
    r.handled = r.handled || next != 0u || trapped;
    return r;
  }

  if (pressed && !from_text_input && no_cmd && (key == "Enter" || key == " ") && focused_ != 0u &&
      !is_node_disabled(focused_)) {
    const WinNodeVisual* fv = tree_.find(focused_);
    if (fv != nullptr && fv->kind != host::NodeKind::TextInput) {
      if (fv->wants(NVE_INTERACTION_EVENT_PRESS)) {
        r.changed = simulate_press(fv->id, fv->local.width * 0.5f, fv->local.height * 0.5f) || r.changed;
        r.dispatched = true;
        r.handled = true;
        if (!alive->load(std::memory_order_acquire)) return r;
      } else if (key == "Enter" && host::openable_link(fv->href)) {
        r.href = fv->href;
        r.handled = true;
      }
    }
  }
  r.focused_node = focused_;
  return r;
}

}  // namespace nve::win
