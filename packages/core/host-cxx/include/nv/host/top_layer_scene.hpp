// NV host runtime: `TopLayerTree` over a published scene, so every C++ host evaluates
// `TopLayerPolicy::press_outcome` against the same scene-tree containment (O(depth) per press,
// allocation-free) instead of its own toolkit hierarchy. Anchors come from the published
// `NvOverlayItem::anchor_node_id` (runtime ABI v11).
//
//   const PressResult r = top_layer_press(session.runtime(), x, y, hit_node, closes, surface, ts);
//   if (!closes.empty()) dispatch `closes` (one batch: every light-dismissed overlay);
//   if (r.modal_barrier) swallow the press;
// (`HostSession::press_top_layer` does both for hosts on a `HostSession`.)
#pragma once

#include <atomic>
#include <cstdint>
#include <memory>
#include <utility>

#include "bound_table.hpp"
#include "owned_events.hpp"
#include "runtime_session.hpp"
#include "top_layer_policy.hpp"

namespace nv::host {

struct SceneTopLayerTree {
  const SceneReader& scene;

  /// `node` names a live scene node (generation-checked).
  [[nodiscard]] bool is_live(uint32_t node) const noexcept {
    const uint32_t index = node_index(node);
    const NvNodeRow* row = node != 0u && scene.is_live(index) ? scene.row(index) : nullptr;
    return row != nullptr && row->generation == node_generation(node);
  }

  /// Live node `node` is `ancestor` or one of its scene descendants (generation-checked; a
  /// malformed parent cycle cannot spin).
  [[nodiscard]] bool is_within(uint32_t node, uint32_t ancestor) const noexcept {
    uint32_t id = node;
    for (uint32_t hops = 0u; id != 0u && hops <= scene.node_capacity(); ++hops) {
      const uint32_t index = node_index(id);
      const NvNodeRow* row = scene.is_live(index) ? scene.row(index) : nullptr;
      if (row == nullptr || row->generation != node_generation(id)) return false;
      if (id == ancestor) return true;
      if (index == kRootIndex) return false;
      id = row->parent;
    }
    return false;
  }
};

/// Primary pointer-down outcome at viewport `(x, y)` over native hit node `hit` against the
/// runtime's current scene. `closes` is cleared, then holds one non-bubbling `close` per overlay a
/// `PressOutcome::LightDismiss` closes (front to back, stamped `surface` / `ts`): dispatch it as one batch
/// once the scene is released. `None` without a scene or overlays. Allocation-free once `closes`
/// has grown.
[[nodiscard]] inline PressResult top_layer_press(const RuntimeSession& runtime, float x, float y, uint32_t hit,
                                                 OwnedEvents& closes, uint32_t surface, uint64_t ts) {
  closes.clear();
  const auto guard = runtime.acquire_scene();
  if (!guard || guard->reader().overlays().empty()) return {};
  return guard->reader().top_layer().press_outcome(x, y, hit, SceneTopLayerTree{guard->reader()}, [&](uint32_t node) {
    (void)closes.push_custom(surface, node, ts, "close", {}, NV_EVENT_FLAG_NO_BUBBLE);
  });
}

/// `TopLayerPolicy::in_active_layer` against the runtime's current scene (`false` without one).
[[nodiscard]] inline bool in_active_layer(const RuntimeSession& runtime, uint32_t node) {
  const auto guard = runtime.acquire_scene();
  return guard && guard->reader().top_layer().in_active_layer(node, SceneTopLayerTree{guard->reader()});
}

/// Settles modal focus once the outermost sync is done (`OverlayFocusRestore::settle` against the
/// runtime's current scene) and applies it through the host, the scene released first (focus
/// callbacks dispatch and may sync again):
/// - `focused()`: the focused node (0: none);
/// - `focus(node)`: focuses `node`, 0 blurs (keys still reach the root);
/// - `trap()`: steps Tab focus into the topmost modal. A trap that leaves focus outside the active
///   layer (a modal without focusable content) blurs.
/// `focus` / `trap` return `false` once the host was destroyed.
template <class Focused, class Focus, class Trap>
void settle_overlay_focus(const RuntimeSession& runtime, OverlayFocusRestore& restore, Focused&& focused, Focus&& focus,
                        Trap&& trap) {
  OverlayFocusStep step;
  {
    const auto guard = runtime.acquire_scene();
    if (!guard) return;
    step = restore.settle(guard->reader().top_layer(), focused(), SceneTopLayerTree{guard->reader()});
  }
  switch (step.action) {
    case OverlayFocusAction::Keep:
      return;
    case OverlayFocusAction::Restore:
      (void)focus(step.node);
      return;
    case OverlayFocusAction::Blur:
      (void)focus(0u);
      return;
    case OverlayFocusAction::Trap:
      if (!trap()) return;
      if (const uint32_t now = focused(); now != 0u && !in_active_layer(runtime, now)) (void)focus(0u);
      return;
  }
}

/// Re-entrancy- and lifetime-guarded wrapper over `settle_overlay_focus`: settles once at the
/// outermost sync and stops touching `settling` if a focus callback destroys the host.
template <class Focused, class Focus, class Trap>
void settle_guarded_overlay_focus(bool& settling, std::shared_ptr<std::atomic<bool>> alive,
                                  const RuntimeSession& runtime, OverlayFocusRestore& restore,
                                  Focused&& focused, Focus&& focus, Trap&& trap) {
  if (settling) return;
  settling = true;
  const auto live = [&alive] { return !alive || alive->load(std::memory_order_acquire); };
  settle_overlay_focus(
      runtime, restore, std::forward<Focused>(focused),
      [&](uint32_t node) { (void)focus(node); return live(); },
      [&] { (void)trap(); return live(); });
  if (live()) settling = false;
}

}  // namespace nv::host
