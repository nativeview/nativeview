// Shared thread-safe lifecycle helpers for Direct-FFI OS module hosts (`share`, `web-auth`,
// `video`, `webview`, etc.).
#pragma once

#include <nv/generated/nv_abi.generated.h>
#include <nv/host/cancel_tracker.hpp>

#include <atomic>
#include <memory>
#include <mutex>

namespace nv::os_modules {

/// Marks a lazy-created cancelable OS host destroyed, takes ownership of its raw handle, cancels
/// pending requests, and destroys the handle outside `mu`.
template <class Raw, class DestroyFn>
inline void teardown_cancelable_host(std::mutex& mu, bool& destroyed, std::atomic<Raw*>& raw_slot,
                                     std::shared_ptr<nv::host::CancelTracker>& cancel_tracker,
                                     DestroyFn&& destroy_fn) noexcept {
  Raw* raw = nullptr;
  std::shared_ptr<nv::host::CancelTracker> tracker;
  {
    std::lock_guard<std::mutex> lock(mu);
    destroyed = true;
    raw = raw_slot.exchange(nullptr, std::memory_order_acq_rel);
    tracker = cancel_tracker;
  }
  if (tracker) tracker->mark_destroyed();
  if (raw != nullptr) destroy_fn(raw);
}

/// Atomically updates `sink_slot` while holding `init_mu` and re-binds callbacks on an already
/// initialized native `registry` if present.
template <class Registry, class BindFn>
inline void update_registry_event_sink(std::mutex& init_mu, const bool& destroyed, std::mutex& sink_mu,
                                       NvDirectEventSink& sink_slot, std::atomic<Registry*>& registry,
                                       NvDirectEventSink next_sink, BindFn&& bind_fn) noexcept {
  std::lock_guard<std::mutex> init_lock(init_mu);
  if (destroyed) return;
  {
    std::lock_guard<std::mutex> sink_lock(sink_mu);
    sink_slot = next_sink;
  }
  if (auto* reg = registry.load(std::memory_order_relaxed); reg != nullptr) {
    bind_fn(reg, next_sink);
  }
}

}  // namespace nv::os_modules
