// Shared interactive activation-control classification for C++/ObjC++ hosts.
//
// Mirrors `nativeview_engine::is_interactive_activation_target` so GTK4, Qt Quick, Qt Widgets,
// Windows, and Apple hosts consistently stamp `NV_EVENT_FLAG_IN_INTERACTIVE_CONTROL` on `KeyDown`
// events when focus rests on a button, link, switch, checkbox, or pressable control (excluding
// text inputs, disabled, or inert subtrees).
#pragma once

#include <cstdint>
#include <optional>

#include "../generated/nv_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"

namespace nv::host {

/// `true` when `role` (`NV_ARIA_ROLE_*`) is an interactive control that handles its own
/// `Enter`/`Space` activation (excludes text inputs like `TEXT_BOX` / `SEARCH_BOX`).
[[nodiscard]] constexpr bool is_interactive_activation_role(uint32_t role) noexcept {
  switch (role) {
    case NV_ARIA_ROLE_BUTTON:
    case NV_ARIA_ROLE_LINK:
    case NV_ARIA_ROLE_SWITCH:
    case NV_ARIA_ROLE_CHECKBOX:
    case NV_ARIA_ROLE_RADIO:
    case NV_ARIA_ROLE_SLIDER:
    case NV_ARIA_ROLE_TAB:
    case NV_ARIA_ROLE_MENU_ITEM:
    case NV_ARIA_ROLE_OPTION:
    case NV_ARIA_ROLE_TREE_ITEM:
    case NV_ARIA_ROLE_COMBO_BOX:
      return true;
    default:
      return false;
  }
}

/// `true` when `node_id` in `scene` is a live, enabled, non-inert, non-text interactive
/// activation control (`Accessibility::role` in [`is_interactive_activation_role`] or an active
/// `InteractionEvent::Press` listener).
[[nodiscard]] inline bool is_interactive_activation_node(const SceneReader& scene,
                                                         uint32_t node_id) noexcept {
  if (node_id == 0u) return false;
  const uint32_t idx = node_index(node_id);
  if (idx == 0u || !scene.is_live(idx) || scene.node_id(idx) != node_id) return false;
  BoundTable interaction;
  interaction.bind(scene, NV_TABLE_INTERACTION_DESC);
  BoundTable a11y;
  a11y.bind(scene, NV_TABLE_ACCESSIBILITY_DESC);

  // Reject disabled or inert nodes (walking up the ancestor chain).
  uint32_t cur = idx;
  for (uint32_t depth = 0u; cur != 0u && depth < NV_MAX_TREE_DEPTH; ++depth) {
    const NvNodeRow* r = scene.row(cur);
    if (r == nullptr) return false;
    const RowRef ir = interaction.at(cur, *r);
    if (ir.present() && (ir.boolean(NV_TABLE_INTERACTION_DISABLED) ||
                         ir.boolean(NV_TABLE_INTERACTION_INERT))) {
      return false;
    }
    if (cur == kRootIndex || r->parent == 0u) break;
    const uint32_t parent = node_index(r->parent);
    if (parent == cur) break;
    cur = parent;
  }

  const NvNodeRow* row = scene.row(idx);
  if (row == nullptr) return false;
  const RowRef ir = interaction.at(idx, *row);
  if (ir.present() && ir.boolean(NV_TABLE_INTERACTION_CAPTURES_TEXT_KEYS)) return false;

  const RowRef ar = a11y.at(idx, *row);
  if (ar.present()) {
    const std::optional<uint32_t> role = ar.opt_u32(NV_TABLE_ACCESSIBILITY_ROLE);
    if (role.has_value() && is_interactive_activation_role(*role)) return true;
  }
  return ir.present() && (ir.events(NV_TABLE_INTERACTION_EVENTS_WORD) & NV_INTERACTION_EVENT_SET_PRESS) != 0u;
}

}  // namespace nv::host
