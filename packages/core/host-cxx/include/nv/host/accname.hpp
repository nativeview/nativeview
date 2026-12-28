#pragma once

// W3C AccName 1.2 accessible-name computation over `SceneReader` + core tables, shared across
// Apple (`Nodes.mm`), GTK (`A11y.cpp`), and Qt (`WidgetReconciler.cpp`) so controls labelled by
// `aria-labelledby` or child `Text` nodes expose computed accessible names with zero per-node
// `std::string` bloat on `NodeData` and reusable scratch buffers.

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"
#include "runtime_session.hpp"

#include <algorithm>
#include <cstdint>
#include <optional>
#include <span>
#include <string>
#include <string_view>
#include <vector>

namespace nv::host {

/// Reusable scratch buffers for [`compute_accessible_name_into`] (zero steady-state allocations).
struct AccNameScratch {
  struct Frame {
    uint32_t index;
    bool parent_vis_hidden;
    bool allow_hidden;
  };
  std::vector<Frame> stack;
  std::vector<uint32_t> inline_stack;
  std::vector<uint32_t> visit_epoch;
  uint32_t epoch = 0u;

  void begin(uint32_t node_capacity) {
    stack.clear();
    if (visit_epoch.size() < node_capacity) visit_epoch.resize(node_capacity, 0u);
    ++epoch;
    if (epoch == 0u) {
      std::fill(visit_epoch.begin(), visit_epoch.end(), 0u);
      epoch = 1u;
    }
  }

  [[nodiscard]] bool mark_visited(uint32_t index) noexcept {
    if (index >= visit_epoch.size() || visit_epoch[index] == epoch) return false;
    visit_epoch[index] = epoch;
    return true;
  }
};

namespace detail {

[[nodiscard]] constexpr bool is_ascii_ws(char c) noexcept {
  return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\f' || c == '\v';
}

inline void append_normalized_accname(std::string& out, bool& pending_space, std::string_view seg,
                                      bool word_boundary) {
  if (seg.empty()) return;
  if (word_boundary && !out.empty()) pending_space = true;
  bool emitted = false;
  for (const char ch : seg) {
    if (is_ascii_ws(ch)) {
      if (!out.empty()) pending_space = true;
    } else {
      if (pending_space) {
        out.push_back(' ');
        pending_space = false;
      }
      out.push_back(ch);
      emitted = true;
    }
  }
  if (word_boundary && emitted) pending_space = true;
}

[[nodiscard]] inline uint32_t resolve_child_index(const SceneReader& scene, uint32_t raw_id) noexcept {
  if (raw_id == 0u) return 0u;
  const uint32_t idx = node_index(raw_id);
  return (idx != 0u && scene.node_id(idx) == raw_id) ? idx : 0u;
}

template <typename Tables>
inline bool is_node_hidden(const SceneReader& scene, const Tables& t, uint32_t index) noexcept {
  const NvNodeRow* row = scene.row(index);
  if (row == nullptr) return true;
  if (scene.facts().box_kinds_at(index) == NV_BOX_KIND_NONE) return true;
  const RowRef ir = t.interaction.at(index, *row);
  if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_INERT)) return true;
  const RowRef ar = t.accessibility.at(index, *row);
  if (ar.present() && (ar.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN) ||
                       ar.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND))) {
    return true;
  }
  const RowRef vr = t.visual.at(index, *row);
  return vr.present() && vr.bits(NV_TABLE_VISUAL_VISIBILITY) == NV_VISIBILITY_HIDDEN;
}

template <typename Tables>
inline bool has_hidden_inline_descendant(const SceneReader& scene, const Tables& t,
                                         uint32_t para_index, std::vector<uint32_t>& stack) {
  stack.clear();
  if (const auto kids = scene.node_children(para_index); kids.has_value()) {
    for (uint32_t raw : *kids) {
      if (const uint32_t ci = resolve_child_index(scene, raw); ci != 0u) stack.push_back(ci);
    }
  }
  uint32_t hops = 0u;
  const uint32_t cap = scene.node_capacity();
  while (!stack.empty() && hops < cap) {
    const uint32_t cur = stack.back();
    stack.pop_back();
    ++hops;
    if (!scene.is_live(cur)) continue;
    if (is_node_hidden(scene, t, cur)) return true;
    if (const auto ch = scene.node_children(cur); ch.has_value()) {
      for (uint32_t raw : *ch) {
        if (const uint32_t ci = resolve_child_index(scene, raw); ci != 0u) stack.push_back(ci);
      }
    }
  }
  return false;
}

template <typename Tables>
inline uint32_t find_node_by_debug_id(const SceneReader& scene, const Tables& t,
                                      std::string_view target_id) noexcept {
  if (target_id.empty()) return 0u;
  const uint32_t cap = scene.node_capacity();
  for (uint32_t i = 1u; i < cap; ++i) {
    if (!scene.is_live(i)) continue;
    const NvNodeRow* row = scene.row(i);
    if (row == nullptr) continue;
    const RowRef dr = t.debug_id.at(i, *row);
    if (dr.present() && dr.str(NV_TABLE_DEBUG_ID_ID, scene) == target_id) return i;
  }
  return 0u;
}

template <typename Tables>
inline void walk_accname_subtree(const SceneReader& scene, const Tables& t, uint32_t root_index,
                                 bool include_root_self, bool allow_hidden_root, std::string& out,
                                 bool& pending_space, AccNameScratch& scratch) {
  scratch.stack.clear();
  if (include_root_self) {
    scratch.stack.push_back(AccNameScratch::Frame{root_index, false, allow_hidden_root});
  } else if (const auto kids = scene.node_children(root_index); kids.has_value()) {
    for (size_t i = kids->size(); i > 0; --i) {
      const uint32_t ci = resolve_child_index(scene, (*kids)[i - 1]);
      if (ci != 0u) scratch.stack.push_back(AccNameScratch::Frame{ci, false, false});
    }
  }
  while (!scratch.stack.empty()) {
    const auto cur = scratch.stack.back();
    scratch.stack.pop_back();
    if (!scene.is_live(cur.index) || !scratch.mark_visited(cur.index)) continue;
    const NvNodeRow* row = scene.row(cur.index);
    if (row == nullptr) continue;
    const bool is_direct_root = include_root_self && cur.index == root_index;
    const RowRef ir = t.interaction.at(cur.index, *row);
    const RowRef ar = t.accessibility.at(cur.index, *row);
    if (!cur.allow_hidden) {
      if (scene.facts().box_kinds_at(cur.index) == NV_BOX_KIND_NONE) continue;
      if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_INERT)) continue;
      if (ar.present() && (ar.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN) ||
                           ar.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND))) {
        continue;
      }
    } else if (!is_direct_root) {
      // Directly-referenced hidden `aria-labelledby` target enters its subtree, but explicit
      // `aria-hidden` / `until-found` / `inert` descendants remain excluded.
      if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_INERT)) continue;
      if (ar.present() && (ar.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN) ||
                           ar.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND))) {
        continue;
      }
    }
    bool vis_hidden = cur.parent_vis_hidden;
    if (!cur.allow_hidden) {
      const RowRef vr = t.visual.at(cur.index, *row);
      if (vr.present()) {
        const uint32_t vis = vr.bits(NV_TABLE_VISUAL_VISIBILITY);
        if (vis == NV_VISIBILITY_HIDDEN) vis_hidden = true;
        else if (vis == NV_VISIBILITY_VISIBLE) vis_hidden = false;
      }
    } else {
      vis_hidden = false;
    }
    if (!vis_hidden) {
      if (ar.present()) {
        const std::string_view lbl = ar.str(NV_TABLE_ACCESSIBILITY_LABEL, scene);
        if (!lbl.empty()) {
          append_normalized_accname(out, pending_space, lbl, true);
          continue;
        }
      }
      if (const NvParagraphSpan* span = scene.paragraph_of(cur.index);
          span != nullptr && !has_hidden_inline_descendant(scene, t, cur.index, scratch.inline_stack)) {
        append_normalized_accname(out, pending_space, scene.paragraph_full_text_of(*span), true);
        continue;
      }
      const RowRef tr = t.text.at(cur.index, *row);
      if (tr.present()) {
        append_normalized_accname(out, pending_space, tr.str(NV_TABLE_TEXT_TEXT, scene),
                                  !scene.is_inline(cur.index));
      }
    }
    if (const auto ch = scene.node_children(cur.index); ch.has_value()) {
      for (size_t i = ch->size(); i > 0; --i) {
        const uint32_t ci = resolve_child_index(scene, (*ch)[i - 1]);
        if (ci != 0u) {
          scratch.stack.push_back(AccNameScratch::Frame{ci, vis_hidden, cur.allow_hidden});
        }
      }
    }
  }
}

}  // namespace detail

/// True when `role` (`NV_ARIA_ROLE_*`) derives its accessible name from child content
/// (W3C AccName 1.2 — unified with Rust `role_supports_name_from_content`).
[[nodiscard]] constexpr bool role_supports_name_from_content(std::optional<uint8_t> role) noexcept {
  if (!role.has_value()) return false;
  switch (*role) {
    case NV_ARIA_ROLE_BUTTON:
    case NV_ARIA_ROLE_LINK:
    case NV_ARIA_ROLE_HEADING:
    case NV_ARIA_ROLE_TEXT:
    case NV_ARIA_ROLE_CHECKBOX:
    case NV_ARIA_ROLE_SWITCH:
    case NV_ARIA_ROLE_RADIO:
    case NV_ARIA_ROLE_TAB:
    case NV_ARIA_ROLE_MENU_ITEM:
    case NV_ARIA_ROLE_OPTION:
    case NV_ARIA_ROLE_LIST_ITEM:
    case NV_ARIA_ROLE_TREE_ITEM:
    case NV_ARIA_ROLE_CELL:
    case NV_ARIA_ROLE_GRID_CELL:
    case NV_ARIA_ROLE_COLUMN_HEADER:
    case NV_ARIA_ROLE_ROW_HEADER:
    case NV_ARIA_ROLE_TOOLTIP:
    case NV_ARIA_ROLE_CODE:
    case NV_ARIA_ROLE_CODE_BLOCK:
      return true;
    default:
      return false;
  }
}

/// Computes the W3C AccName 1.2 accessible name of `root_index` into `out` reusing `scratch`:
/// 1. `aria-labelledby` (if `labelled_by_idrefs` is non-empty; follows hidden targets per Step 2B),
/// 2. explicit `aria-label`,
/// 3. descendant content traversal (visited-guarded, unbounded child/depth traversal).
template <typename Tables>
inline void compute_accessible_name_into(const SceneReader& scene, const Tables& t,
                                         uint32_t root_index, std::string& out,
                                         AccNameScratch& scratch,
                                         std::string_view labelled_by_idrefs = {}) {
  out.clear();
  if (!scene.is_live(root_index)) return;
  scratch.begin(scene.node_capacity());
  bool pending_space = false;

  // Step 2B: `aria-labelledby` takes precedence over `aria-label` and child content, and
  // traverses directly referenced hidden nodes.
  if (!labelled_by_idrefs.empty()) {
    size_t pos = 0u;
    while (pos < labelled_by_idrefs.size()) {
      while (pos < labelled_by_idrefs.size() && detail::is_ascii_ws(labelled_by_idrefs[pos])) ++pos;
      const size_t start = pos;
      while (pos < labelled_by_idrefs.size() && !detail::is_ascii_ws(labelled_by_idrefs[pos])) ++pos;
      if (pos > start) {
        const uint32_t target =
            detail::find_node_by_debug_id(scene, t, labelled_by_idrefs.substr(start, pos - start));
        if (target != 0u) {
          const bool target_hidden = detail::is_node_hidden(scene, t, target);
          detail::walk_accname_subtree(scene, t, target, true, target_hidden, out, pending_space,
                                       scratch);
        }
      }
    }
    if (!out.empty()) return;
  }

  // Step 2C: explicit `aria-label`.
  const NvNodeRow* row = scene.row(root_index);
  if (row != nullptr) {
    const RowRef ar = t.accessibility.at(root_index, *row);
    if (ar.present()) {
      const std::string_view lbl = ar.str(NV_TABLE_ACCESSIBILITY_LABEL, scene);
      if (!lbl.empty()) {
        detail::append_normalized_accname(out, pending_space, lbl, true);
        return;
      }
    }
  }

  // Step 2F: name from child content.
  (void)scratch.mark_visited(root_index);
  detail::walk_accname_subtree(scene, t, root_index, false, false, out, pending_space, scratch);
}

/// Collects only visible, non-hidden (`display:none` / `inert` / `aria-hidden` / `until-found` /
/// `visibility:hidden` pruned) descendant `TextContent` for `root_index` into `out`, intentionally
/// ignoring `aria-labelledby` and `aria-label` so filtered paragraph `semantics.text` stays pure.
template <typename Tables>
inline void collect_filtered_text_content_into(const SceneReader& scene, const Tables& t,
                                               uint32_t root_index, std::string& out,
                                               AccNameScratch& scratch) {
  out.clear();
  if (!scene.is_live(root_index)) return;
  scratch.begin(scene.node_capacity());
  bool pending_space = false;
  (void)scratch.mark_visited(root_index);
  if (const NvNodeRow* root_row = scene.row(root_index); root_row != nullptr) {
    const RowRef tr = t.text.at(root_index, *root_row);
    if (tr.present()) {
      detail::append_normalized_accname(out, pending_space, tr.str(NV_TABLE_TEXT_TEXT, scene),
                                        !scene.is_inline(root_index));
    }
  }
  scratch.stack.clear();
  if (const auto kids = scene.node_children(root_index); kids.has_value()) {
    for (size_t i = kids->size(); i > 0; --i) {
      const uint32_t ci = detail::resolve_child_index(scene, (*kids)[i - 1]);
      if (ci != 0u) scratch.stack.push_back(AccNameScratch::Frame{ci, false, false});
    }
  }
  while (!scratch.stack.empty()) {
    const auto cur = scratch.stack.back();
    scratch.stack.pop_back();
    if (!scene.is_live(cur.index) || !scratch.mark_visited(cur.index)) continue;
    const NvNodeRow* row = scene.row(cur.index);
    if (row == nullptr) continue;
    if (scene.facts().box_kinds_at(cur.index) == NV_BOX_KIND_NONE) continue;
    const RowRef ir = t.interaction.at(cur.index, *row);
    if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_INERT)) continue;
    const RowRef ar = t.accessibility.at(cur.index, *row);
    if (ar.present() && (ar.boolean(NV_TABLE_ACCESSIBILITY_HIDDEN) ||
                         ar.boolean(NV_TABLE_ACCESSIBILITY_UNTIL_FOUND))) {
      continue;
    }
    bool vis_hidden = cur.parent_vis_hidden;
    const RowRef vr = t.visual.at(cur.index, *row);
    if (vr.present()) {
      const uint32_t vis = vr.bits(NV_TABLE_VISUAL_VISIBILITY);
      if (vis == NV_VISIBILITY_HIDDEN) vis_hidden = true;
      else if (vis == NV_VISIBILITY_VISIBLE) vis_hidden = false;
    }
    if (!vis_hidden) {
      const RowRef tr = t.text.at(cur.index, *row);
      if (tr.present()) {
        detail::append_normalized_accname(out, pending_space, tr.str(NV_TABLE_TEXT_TEXT, scene),
                                          !scene.is_inline(cur.index));
      }
    }
    if (const auto ch = scene.node_children(cur.index); ch.has_value()) {
      for (size_t i = ch->size(); i > 0; --i) {
        const uint32_t ci = detail::resolve_child_index(scene, (*ch)[i - 1]);
        if (ci != 0u) scratch.stack.push_back(AccNameScratch::Frame{ci, vis_hidden, false});
      }
    }
  }
}

}  // namespace nv::host
