#pragma once

#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <memory>

struct NvWebAuthLinuxHost;

namespace nv::web_auth::linux_host {

/// Linux (RFC 8252 ephemeral TCP loopback + GIO/xdg-open) Direct-FFI WebAuth host leaf,
/// delegating all socket and launcher work to the canonical `linux/core.c` pure-C11 core.
class LinuxWebAuthHost final : public nv::hybrid::HybridWebAuthHost {
 public:
  LinuxWebAuthHost();
  ~LinuxWebAuthHost() override;

  LinuxWebAuthHost(const LinuxWebAuthHost&) = delete;
  LinuxWebAuthHost& operator=(const LinuxWebAuthHost&) = delete;

  bool canAuthenticate(NvSurfaceToken surface) override;
  void authenticate(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::WebAuthRequest& request,
      std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) override;
  void cancelSession(NvSurfaceToken surface) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvWebAuthLinuxHost* raw_ = nullptr;
  std::shared_ptr<nv::web_auth_detail::AuthCancelTracker> cancel_tracker_;
};

}  // namespace nv::web_auth::linux_host
