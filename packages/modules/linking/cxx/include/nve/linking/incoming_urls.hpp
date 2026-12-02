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

  /// Attaches (or detaches, with `{nullptr, nullptr}`) the runtime's `direct_event_emit` sink.
  void set_sink(NveDirectEventSink sink) noexcept {
    std::lock_guard<std::mutex> lock(mu_);
    sink_ = sink;
  }

  /// Enqueues `url` for `target.surface_id` (`0` = broadcast), then wakes every surface.
  /// Returns `NVE_MOD_INVALID_ARG` for a URL the contract rejects (nothing is queued).
  ///
  /// Routing is by surface id in the queue; the payload-free wake-up is broadcast, because hosts
  /// rarely know the live surface's reload generation (a `{id, 0}` token would be dropped as
  /// stale) and a surface without matching entries simply drains nothing.
  int32_t deliver(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    if (!queue_.try_enqueue(url, target.surface_id)) return NVE_MOD_INVALID_ARG;
    return wake();
  }

  /// Launch-URL replay after a host restarts its runtime: queued unless already pending.
  int32_t deliver_launch(std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    if (!queue_.try_enqueue_launch(url, target.surface_id)) return NVE_MOD_INVALID_ARG;
    return wake();
  }

  [[nodiscard]] std::optional<std::string> take(NveSurfaceToken surface) noexcept {
    return queue_.take(surface.surface_id);
  }

  /// Drops the destroyed surface's targeted entries (broadcast entries stay).
  void discard_surface(uint32_t surface_id) noexcept { queue_.discard_surface(surface_id); }

  void clear() noexcept { queue_.clear(); }

 private:
  int32_t wake() noexcept {
    NveDirectEventSink sink{nullptr, nullptr};
    {
      std::lock_guard<std::mutex> lock(mu_);
      sink = sink_;
    }
    if (sink.emit_fn == nullptr) return NVE_MOD_OK;  // Drained on the next bind / mount.
    return nve::hybrid::LinkingHostRegistration::pushUrlReceived(sink, NveSurfaceToken{0u, 0u});
  }

  std::mutex mu_;
  NveDirectEventSink sink_{nullptr, nullptr};
  PendingUrlQueue queue_;
};

/// Shared base class for every native C++/ObjC++ `HybridLinkingHost` leaf, owning the inbound
/// deep-link queue and uniform `set_event_sink` / `deliver_incoming_url` / `discard_surface` API.
class LinkingHostBase : public nve::hybrid::HybridLinkingHost {
 public:
  LinkingHostBase() = default;
  ~LinkingHostBase() override = default;

  std::optional<std::string> takePendingUrl(NveSurfaceToken surface) override {
    return incoming_.take(surface);
  }

  void onSurfaceTeardown(NveSurfaceToken surface) noexcept override {
    if (surface.surface_id != 0u) {
      incoming_.discard_surface(surface.surface_id);
    }
  }

  void set_event_sink(NveDirectEventSink sink) noexcept { incoming_.set_sink(sink); }

  int32_t deliver_incoming_url(
      std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return incoming_.deliver(url, target);
  }

  int32_t deliver_launch_url(
      std::string_view url, NveSurfaceToken target = NveSurfaceToken{0u, 0u}) noexcept {
    return incoming_.deliver_launch(url, target);
  }

  void discard_surface(uint32_t surface_id) noexcept { incoming_.discard_surface(surface_id); }

 private:
  IncomingUrls incoming_;
};

}  // namespace nve::linking_cxx
