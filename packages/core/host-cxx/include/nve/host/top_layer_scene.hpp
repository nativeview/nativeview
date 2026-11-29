// NVE host runtime: `TopLayerTree` over a published scene, so every C++ host evaluates
// `TopLayerPolicy::press_outcome` against the same scene-tree containment (O(depth) per press,
// allocation-free) instead of its own toolkit hierarchy.
//
//   const PressResult r = top_layer_press(session.runtime(), tables, x, y, hit_node);
//   if (r.outcome == PressOutcome::LightDismiss) dispatch non-bubbling "close" to r.target;
//   if (r.modal_barrier) swallow the press;
#pragma once

#include <cstdint>
#include <string_view>

#include "runtime_session.hpp"
#include "scene_nodes.hpp"
#include "top_layer_policy.hpp"

namespace nve::host {

struct SceneTopLayerTree {
  const SceneReader& scene;
  const SceneTables& tables;

  /// Live node `node` is `ancestor` or one of its scene descendants (generation-checked).
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    return walk(node, [ancestor](uint32_t id, uint32_t) { return id == ancestor; });
  }

  /// Live node `node` is (inside) the anchor of overlay `overlay_id`: the node whose
  /// `DebugId::id` equals the overlay's `anchor_id` (unanchored overlays have none).
  [[nodiscard]] bool is_within_anchor(uint32_t node, uint32_t overlay_id) const noexcept {
    const uint32_t oi = node_index(overlay_id);
    if (!tables.overlay.has(oi)) return false;
    const std::string_view anchor = tables.overlay.at(oi).str(NVE_TABLE_OVERLAY_ANCHOR_ID, scene);
    if (anchor.empty()) return false;
    return walk(node, [&](uint32_t, uint32_t index) {
      return tables.debug_id.has(index) && tables.debug_id.at(index).str(NVE_TABLE_DEBUG_ID_ID, scene) == anchor;
    });
  }

 private:
  /// `match(id, index)` over `node` and its live ancestors up to the root (bounded: a malformed
  /// parent cycle cannot spin).
  template <class Match>
  [[nodiscard]] bool walk(uint32_t node, Match&& match) const noexcept {
    uint32_t id = node;
    for (uint32_t hops = 0u; id != 0u && hops <= scene.node_capacity(); ++hops) {
      const uint32_t index = node_index(id);
      const NveNodeRow* row = scene.is_live(index) ? scene.row(index) : nullptr;
      if (row == nullptr || row->generation != node_generation(id)) return false;
      if (match(id, index)) return true;
      if (index == kRootIndex) return false;
      id = row->parent;
    }
    return false;
  }
};

/// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` against the
/// runtime's current scene (`tables` is rebound to it). `None` without a scene or overlays.
[[nodiscard]] inline PressResult top_layer_press(const RuntimeSession& runtime, SceneTables& tables, float x, float y,
                                                 uint32_t hit) {
  const auto guard = runtime.acquire_scene();
  if (!guard || guard->reader().overlays().empty()) return {};
  tables.bind(guard->reader());
  return guard->reader().top_layer().press_outcome(x, y, hit, SceneTopLayerTree{guard->reader(), tables});
}

}  // namespace nve::host
