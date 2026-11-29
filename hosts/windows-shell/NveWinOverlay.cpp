// Top-layer overlay policy for `NveWinHost`: non-bubbling `"close"` dispatch, backdrop press
// light-dismiss / modal blocking, Escape dismissal, and modal focus isolation.
#include "NveWinHost.hpp"

#include <utility>

namespace nve::win {

namespace {

bool point_hits_overlay(const NveWinVisualTree& tree, const TopLayerItem& ov, float x, float y) {
  if (ov.rect.contains(x, y)) return true;
  struct Probe {
    float x, y;
    bool hit = false;
    bool enter(const WinNodeVisual& n, const PaintFrame& f) {
      if (f.hit(x, y)) hit = true;
      return !hit && (!n.clips() || f.rect.contains(x, y));
    }
    void leave(const WinNodeVisual&, const PaintFrame&, bool) {}
  } probe{x, y};
  tree.walk_overlay(ov, probe);
  return probe.hit;
}

}  // namespace

bool NveWinHost::dispatch_custom(uint32_t node_id, std::string_view name, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, {}, flags);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

bool NveWinHost::has_open_modal_overlay() const noexcept { return topmost_modal_overlay() != 0u; }

uint32_t NveWinHost::topmost_modal_overlay() const noexcept {
  const auto overlays = tree_.top_layers();
  for (auto it = overlays.rbegin(); it != overlays.rend(); ++it) {
    if (it->is_modal) return it->node_id;
  }
  return 0u;
}

uint32_t NveWinHost::topmost_dismissible_overlay() const noexcept {
  const auto overlays = tree_.top_layers();
  for (auto it = overlays.rbegin(); it != overlays.rend(); ++it) {
    if (it->is_modal || it->light_dismiss) return it->node_id;
  }
  return 0u;
}

NveWinHost::TopLayerPressOutcome NveWinHost::evaluate_top_layer_press(float x, float y) {
  const auto overlays = tree_.top_layers();
  for (auto it = overlays.rbegin(); it != overlays.rend(); ++it) {
    if (point_hits_overlay(tree_, *it, x, y)) {
      return TopLayerPressOutcome::PassThrough;
    }
    if (it->is_modal) {
      if (it->light_dismiss) {
        (void)dispatch_custom(it->node_id, "close", NVE_EVENT_FLAG_NO_BUBBLE);
        return TopLayerPressOutcome::Dismissed;
      }
      return TopLayerPressOutcome::BlockedByModal;
    }
    if (it->light_dismiss) {
      (void)dispatch_custom(it->node_id, "close", NVE_EVENT_FLAG_NO_BUBBLE);
      return TopLayerPressOutcome::Dismissed;
    }
  }
  return TopLayerPressOutcome::PassThrough;
}

bool NveWinHost::is_modal_backdrop_at(float x, float y) const {
  const auto overlays = tree_.top_layers();
  for (auto it = overlays.rbegin(); it != overlays.rend(); ++it) {
    if (point_hits_overlay(tree_, *it, x, y)) return false;
    if (it->is_modal || it->has_backdrop_scrim) return true;
  }
  return false;
}

void NveWinHost::enforce_modal_focus_isolation() {
  if (focused_ == 0u || !has_open_modal_overlay()) return;
  const WinNodeVisual* cur = tree_.find(focused_);
  while (cur != nullptr) {
    if (cur->is_top_layer) return;
    cur = tree_.parent_in_layer(cur);
  }
  focused_ = 0u;
}

}  // namespace nve::win
