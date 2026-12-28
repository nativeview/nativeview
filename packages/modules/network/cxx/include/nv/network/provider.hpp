#pragma once

#include <nv/network/NetworkHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <algorithm>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <memory>
#include <mutex>

namespace nv::network {
// All desktop leaves publish through the same retained Direct event.
class RouteCache : public hybrid::NetworkProvider {
 public:
  explicit RouteCache(NvDirectEventSink sink) : sink_(sink) {}
  hybrid::NetworkStatus status(NvSurfaceToken) final {
    std::lock_guard lock(mutex_);
    return value_;
  }

 protected:
  void update(hybrid::NetworkStatus next) {
    {
      std::lock_guard lock(mutex_);
      if (value_.online == next.online && value_.link == next.link && value_.metered == next.metered &&
          value_.constrained == next.constrained && value_.expensive == next.expensive) return;
      value_ = next;
    }
    if (sink_.emit_fn) hybrid::NetworkHostRegistration::pushChanged(sink_, {}, next);
  }

 private:
  std::mutex mutex_;
  hybrid::NetworkStatus value_{};
  NvDirectEventSink sink_;
};

std::unique_ptr<hybrid::NetworkProvider> make_linux_host(NvDirectEventSink sink = {});
std::unique_ptr<hybrid::NetworkProvider> make_windows_host(NvDirectEventSink sink = {});
}  // namespace nv::network
