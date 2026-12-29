// Top layer of `NvWinHost`: non-bubbling `"close"` dispatch and modal focus (trap inside the
// topmost modal, restore to its opener on close via `host::OverlayFocusRestore`). The pointer-down
// light dismiss runs in the core pointer stage (raw samples, `NvWinHost::pointer`).
// `Escape` is never a host close: it is a plain `KeyDown` the runtime turns into its single close
// request ([INV:close-request-single-path]).
#include <nv/windows/host.hpp>

namespace nv::win {

bool NvWinHost::dispatch_custom(uint32_t node_id, std::string_view name, std::span<const uint8_t> data, uint32_t flags) {
  return host::HostDispatchAccess::dispatch_custom(*this, node_id, name, data, flags);
}

bool NvWinHost::has_open_modal_overlay() const noexcept { return tree_.top_layer().topmost_modal() != 0u; }

bool NvWinHost::press_top_layer(float x, float y, uint32_t hit_id) {
  if (syncing_ || tree_.top_layer().empty()) return false;
  const auto alive = alive_;
  const host::PressResult r = session_->press_top_layer(x, y, hit_id);
  if (!alive->load(std::memory_order_acquire)) return r.modal_barrier;
  if (r.outcome == host::PressOutcome::LightDismiss) sync_views();
  return r.modal_barrier;
}

void NvWinHost::settle_overlay_focus() {
  host::HostDispatchAccess::settle_overlay_focus(*this, focused_);
}

}  // namespace nv::win
