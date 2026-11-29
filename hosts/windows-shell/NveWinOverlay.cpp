// Top layer of `NveWinHost` over the shared `host::TopLayerPolicy`: non-bubbling `"close"`
// dispatch, primary pointer-down light dismiss (`host::top_layer_press`), and modal focus
// (trap inside the topmost modal, restore to its opener on close via `host::ModalFocusRestore`).
// `Escape` is never a host close: it is a plain `KeyDown` the runtime turns into its single close
// request ([INV:close-request-single-path]).
#include "NveWinHost.hpp"

namespace nve::win {

bool NveWinHost::dispatch_custom(uint32_t node_id, std::string_view name, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, {}, flags);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

bool NveWinHost::has_open_modal_overlay() const noexcept { return tree_.top_layer().topmost_modal() != 0u; }

bool NveWinHost::press_top_layer(float x, float y) {
  if (syncing_) return false;
  const host::PressResult r = tree_.press_top_layer(session_->runtime(), x, y);
  const auto alive = alive_;
  if (r.outcome == host::PressOutcome::LightDismiss) (void)dispatch_custom(r.target, "close", NVE_EVENT_FLAG_NO_BUBBLE);
  return !alive->load(std::memory_order_acquire) || r.modal_barrier;
}

bool NveWinHost::in_active_layer(uint32_t node_id) const noexcept {
  const host::TopLayerPolicy policy = tree_.top_layer();
  const size_t modal = policy.topmost_modal_index();
  if (modal == policy.overlays().size()) return true;
  const WinNodeVisual* root = nullptr;
  for (const WinNodeVisual* v = tree_.find(node_id); v != nullptr; v = tree_.parent_in_layer(v)) root = v;
  if (root == nullptr || !root->is_top_layer) return false;
  for (size_t i = modal; i < policy.overlays().size(); ++i) {
    if (policy.overlays()[i].node_id == root->id) return true;
  }
  return false;
}

void NveWinHost::settle_modal_focus(uint32_t restore) {
  // Moving focus dispatches blur / focus and syncs again: settle once, at the outermost sync.
  if (settling_focus_) return;
  settling_focus_ = true;
  const auto alive = alive_;
  if (restore != 0u && tree_.find(restore) != nullptr) {
    (void)set_focused_node(restore);
  } else if (has_open_modal_overlay() && (focused_ == 0u || !in_active_layer(focused_))) {
    if (step_tab_focus(false) == 0u && alive->load(std::memory_order_acquire) && focused_ != 0u) {
      (void)set_focused_node(0u);  // a modal without focusable content still owns focus
    }
  }
  if (alive->load(std::memory_order_acquire)) settling_focus_ = false;
}

}  // namespace nve::win
