// Shared host dispatch & bundle-registration helpers for desktop C++ backends (GTK, Qt, Windows).
#pragma once

#include <array>
#include <atomic>
#include <cstdint>
#include <utility>
#include <vector>

namespace nv::host {

/// Friend accessor allowing desktop hosts (`NvGtkHost`, `NvWinHost`) to share guarded table-event
/// dispatch without duplicating synchronization/liveness boilerplate.
struct HostDispatchAccess {
  template <typename Host>
  [[nodiscard]] static bool dispatch_ok(
      Host& host,
      uint64_t table,
      uint32_t node_id,
      uint32_t event_id,
      uint32_t flags,
      std::array<uint32_t, 6> words) {
    if (host.syncing_) return false;
    const auto alive = host.alive_;
    const bool ok = host.session_->dispatch_table_event_ok(table, node_id, event_id, flags, words);
    if (alive->load(std::memory_order_acquire)) host.sync_views();
    return ok;
  }
};

/// Registers every component bundle in `bundles` on `owner`, returning `true` if any succeeded.
template <typename Owner, typename Bundle>
inline bool register_component_bundles(Owner& owner, std::vector<Bundle> bundles) {
  bool ok = false;
  for (auto& b : bundles) ok = owner.register_component(std::move(b)) || ok;
  return ok;
}

}  // namespace nv::host
