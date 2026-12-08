#pragma once

#include <nv/share/ShareHybridSpec.generated.hpp>
#include <nv/share/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <memory>

struct NvShareLinuxHost;

namespace nv::share::linux_host {

/// Linux (XDG Desktop Portal `org.freedesktop.portal.OpenURI` / `xdg-email` / `xdg-open`)
/// Direct-FFI Share host leaf, delegating to the canonical `linux/core.c` pure-C11 async core.
class LinuxShareHost final : public nv::hybrid::HybridShareHost {
 public:
  LinuxShareHost();
  ~LinuxShareHost() override;

  LinuxShareHost(const LinuxShareHost&) = delete;
  LinuxShareHost& operator=(const LinuxShareHost&) = delete;

  bool canShare(NvSurfaceToken surface) override;
  void share(NvSurfaceToken surface,
             uint64_t request_id,
             const nv::hybrid::SharePayload& payload,
             std::function<void(int32_t, nv::hybrid::ShareResult)> on_done) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvShareLinuxHost* raw_ = nullptr;
  std::shared_ptr<nv::share_detail::ShareCancelTracker> cancel_tracker_;
};

}  // namespace nv::share::linux_host
