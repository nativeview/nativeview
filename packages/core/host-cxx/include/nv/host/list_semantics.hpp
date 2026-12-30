// Shared list item set position (`posinset`) and set size (`setsize`) computation for C++ hosts.
//
// Reads `SceneFacts::box_kinds` (`NV_BOX_KIND_NONE`) so `@media`, `show_on`, state-hidden, and
// `Display::None` items are excluded consistently with core layout and AccessKit.
#pragma once

#include <cstdint>
#include <span>

#include "../generated/nv_runtime_abi.generated.h"
#include "../generated/nv_tables.generated.h"
#include "bound_table.hpp"

namespace nv::host {

struct ListSetPosition {
  uint32_t pos_in_set = 0u;  // 1-based (`0` = unset)
  uint32_t set_size = 0u;    // total counted items (`0` = unset)
};

/// `nv.set_semantics`: where a node says it is among others. A list that has only the items on the screen says so.
inline constexpr Key64 kSetSemanticsTableKey = Key64::of("nv.set_semantics");
inline constexpr FieldSpec kPosInSet = {0u, 0u, 32u, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0u};
inline constexpr FieldSpec kSetSize = {1u, 0u, 32u, NV_FIELD_U32, NV_OPT_REQUIRED, NV_NO_VAL_WORD, NV_NO_EXPLICIT_BIT, 0u};

/// `true` when `idx` is a live, non-`display: none` node whose explicit ARIA role is `ListItem`.
[[nodiscard]] inline bool is_counted_list_item(const SceneReader& scene, const BoundTable& a11y,
                                               uint32_t idx) noexcept {
  if (!scene.is_live(idx) || scene.box_kind(idx) == NV_BOX_KIND_NONE) return false;
  const NvNodeRow* row = scene.row(idx);
  if (row == nullptr) return false;
  const RowRef ar = a11y.at(idx, *row);
  if (!ar.present()) return false;
  const std::optional<uint32_t> role = ar.opt_u32(NV_TABLE_ACCESSIBILITY_ROLE);
  return role.has_value() && *role == static_cast<uint32_t>(NV_ARIA_ROLE_LIST_ITEM);
}

/// 1-based `(pos_in_set, set_size)` of list item `idx` among its parent's counted list items.
[[nodiscard]] inline ListSetPosition list_item_set_position(const SceneReader& scene,
                                                            const BoundTable& a11y,
                                                            uint32_t idx) noexcept {
  if (!is_counted_list_item(scene, a11y, idx)) return {};
  const NvNodeRow* row = scene.row(idx);
  if (row == nullptr || row->parent == 0u) return {};
  const uint32_t parent = node_index(row->parent);
  if (parent == idx) return {};
  const auto children = scene.node_children(parent);
  if (!children) return {};
  uint32_t count = 0u;
  uint32_t pos = 0u;
  for (const uint32_t child_id : *children) {
    const uint32_t ci = node_index(child_id);
    if (!is_counted_list_item(scene, a11y, ci)) continue;
    ++count;
    if (ci == idx) pos = count;
  }
  return pos == 0u ? ListSetPosition{} : ListSetPosition{pos, count};
}

/// Where `idx` is among others: what it says itself, and what is counted where it does not say it and is a `ListItem`.
[[nodiscard]] inline ListSetPosition set_position(const SceneReader& scene, const BoundTable& a11y,
                                                  const std::optional<TableReader>& set_semantics, uint32_t idx,
                                                  std::optional<uint8_t> role) noexcept {
  ListSetPosition at;
  if (set_semantics) {
    if (const std::optional<uint32_t> r = set_semantics->row_of_node(idx)) {
      at = {set_semantics->u32(*r, kPosInSet).value_or(0u), set_semantics->u32(*r, kSetSize).value_or(0u)};
    }
  }
  if (role == static_cast<uint8_t>(NV_ARIA_ROLE_LIST_ITEM) && (at.pos_in_set == 0u || at.set_size == 0u)) {
    const ListSetPosition counted = list_item_set_position(scene, a11y, idx);
    if (at.pos_in_set == 0u) at.pos_in_set = counted.pos_in_set;
    if (at.set_size == 0u) at.set_size = counted.set_size;
  }
  return at;
}

/// Number of counted (non-hidden) `ListItem` direct children of `list_idx`.
[[nodiscard]] inline uint32_t list_item_count(const SceneReader& scene, const BoundTable& a11y,
                                              uint32_t list_idx) noexcept {
  const auto children = scene.node_children(list_idx);
  if (!children) return 0u;
  uint32_t count = 0u;
  for (const uint32_t child_id : *children) {
    if (is_counted_list_item(scene, a11y, node_index(child_id))) ++count;
  }
  return count;
}

}  // namespace nv::host
