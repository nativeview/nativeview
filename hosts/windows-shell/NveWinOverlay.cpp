// Top layer of `NveWinHost` over the shared `host::TopLayerPolicy`: non-bubbling `"close"`
// dispatch, primary pointer-down light dismiss (`host::top_layer_press`), and modal focus
// (trap inside the topmost modal, restore to its opener on close via `host::OverlayFocusRestore`).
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
  if (syncing_ || tree_.top_layer().empty()) return false;
  const WinNodeVisual* hit = tree_.hit_test(x, y);
  const auto alive = alive_;
  const host::PressResult r = session_->press_top_layer(x, y, hit != nullptr ? hit->id : 0u);
  if (!alive->load(std::memory_order_acquire)) return true;
  if (r.outcome == host::PressOutcome::LightDismiss) sync_views();
  return r.modal_barrier;
}

void NveWinHost::settle_overlay_focus() {
  // Moving focus dispatches blur / focus and syncs again: settle once, at the outermost sync.
  if (settling_focus_) return;
  settling_focus_ = true;
  const auto alive = alive_;
  const auto live = [&] { return alive->load(std::memory_order_acquire); };
  host::settle_overlay_focus(
      session_->runtime(), modal_focus_, [&] { return focused_; },
      [&](uint32_t node) { (void)set_focused_node(node); return live(); },
      [&] { (void)step_tab_focus(false); return live(); });
  if (live()) settling_focus_ = false;
}

}  // namespace nve::win
