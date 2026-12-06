// Top layer of `NvWinHost`: non-bubbling `"close"` dispatch and modal focus (trap inside the
// topmost modal, restore to its opener on close via `host::OverlayFocusRestore`). The pointer-down
// light dismiss runs in the core pointer stage (raw samples, `NvWinHost::pointer`).
// `Escape` is never a host close: it is a plain `KeyDown` the runtime turns into its single close
// request ([INV:close-request-single-path]).
#include <nv/windows/host.hpp>

namespace nv::win {

bool NvWinHost::dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data, uint32_t flags) {
  if (syncing_ || node_id == 0u || name.empty()) return false;
  const auto alive = alive_;
  const bool changed = session_->dispatch_custom(node_id, name, data, flags);
  if (alive->load(std::memory_order_acquire)) sync_views();
  return changed;
}

bool NvWinHost::has_open_modal_overlay() const noexcept { return tree_.top_layer().topmost_modal() != 0u; }

void NvWinHost::settle_overlay_focus() {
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

}  // namespace nv::win
