// The one inbound deep-link path shared by every C++/ObjC++/JNI Linking leaf: validate + enqueue
// on the contract `PendingUrlQueue`, *then* emit the payload-free `url_received` wake-up.
#pragma once

#include <nve/linking/LinkingHybridSpec.generated.hpp>
#include <nve/linking/linking_validate.hpp>

#include <mutex>
#include <optional>
#include <string>
#include <string_view>

namespace nve::linking_cxx {

/// Pending deep links plus the event sink that wakes consumers. Every method is `noexcept`, so it
/// is safe to call from GLib, AppKit, Qt event-filter and JNI callbacks.
class IncomingUrls {
 public:
  IncomingUrls() = default;
  IncomingUrls(const IncomingUrls&) = delete;
  IncomingUrls& operator=(const IncomingUrls&) = delete;

  /// Attaches (or detaches, with `{nullptr, nullptr}`) the runtime's `direct_event_emit` sink.
  void set_sink(NveDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    sink_ = sink;
  }

  /// Enqueues `url` for `target` (`surface_id == 0` = broadcast), then wakes `target`.
  /// Returns `NVE_MOD_INVALID_ARG` for a URL the contract rejects (nothing is queued).
  int32_t deliver(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    const NveSurfaceToken canon = nve::host::canonicalize_surface_token(target);
    if (!queue_.try_enqueue(url, canon.surface_id)) return NVE_MOD_INVALID_ARG;
    return wake(canon);
  }

  /// Launch-URL replay after a host restarts its runtime: queued unless already pending.
  int32_t deliver_launch(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    const NveSurfaceToken canon = nve::host::canonicalize_surface_token(target);
    if (!queue_.try_enqueue_launch(url, canon.surface_id)) return NVE_MOD_INVALID_ARG;
    return wake(canon);
  }

  [[nodiscard]] std::optional<std::string> take(NveSurfaceToken surface) noexcept {
    return queue_.take(surface.surface_id);
  }

  /// Drops the destroyed surface's targeted entries (broadcast entries stay).
  void discard_surface(uint32_t surface_id) noexcept { queue_.discard_surface(surface_id); }

  void clear() noexcept { queue_.clear(); }

 private:
  int32_t wake(NveSurfaceToken target) noexcept {
    NveDirectEventSink sink{nullptr, nullptr};
    {
      std::lock_guard<std::mutex> lock(mu_);
      sink = sink_;
    }
    if (sink.emit_fn == nullptr) return NVE_MOD_OK;  // Drained on the next bind / mount.
    return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, target);
  }

  std::mutex mu_;
  NveDirectEventSink sink_{nullptr, nullptr};
  PendingUrlQueue queue_;
};

}  // namespace nve::linking_cxx
