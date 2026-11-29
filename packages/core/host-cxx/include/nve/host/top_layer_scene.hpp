// NVE host runtime: `TopLayerTree` over a published scene, so every C++ host evaluates
// `TopLayerPolicy::press_outcome` against the same scene-tree containment (O(depth) per press,
// allocation-free) instead of its own toolkit hierarchy. Anchors come from the published
// `NveOverlayItem::anchor_node_id` (runtime ABI v11).
//
//   const PressResult r = top_layer_press(session.runtime(), x, y, hit_node);
//   if (r.outcome == PressOutcome::LightDismiss) dispatch non-bubbling "close" to r.target;
//   if (r.modal_barrier) swallow the press;
#pragma once

#include <cstdint>

#include "bound_table.hpp"
#include "runtime_session.hpp"
#include "top_layer_policy.hpp"

namespace nve::host {

struct SceneTopLayerTree {
  const SceneReader& scene;

  /// Live node `node` is `ancestor` or one of its scene descendants (generation-checked; a
  /// malformed parent cycle cannot spin).
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    uint32_t id = node;
    for (uint32_t hops = 0u; id != 0u && hops <= scene.node_capacity(); ++hops) {
      const uint32_t index = node_index(id);
      const NveNodeRow* row = scene.is_live(index) ? scene.row(index) : nullptr;
      if (row == nullptr || row->generation != node_generation(id)) return false;
      if (id == ancestor) return true;
      if (index == kRootIndex) return false;
      id = row->parent;
    }
    return false;
  }
};

/// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` against the
/// runtime's current scene. `None` without a scene or overlays.
[[nodiscard]] inline PressResult top_layer_press(const RuntimeSession& runtime, float x, float y, uint32_t hit) {
  const auto guard = runtime.acquire_scene();
  if (!guard || guard->reader().overlays().empty()) return {};
  return guard->reader().top_layer().press_outcome(x, y, hit, SceneTopLayerTree{guard->reader()});
}

}  // namespace nve::host
