#pragma once

#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <memory>

struct NvWebAuthWinHost;

namespace nv::web_auth::windows {

/// Windows (RFC 8252 ephemeral Winsock2 loopback + ShellExecuteW) Direct-FFI WebAuth host leaf,
/// delegating all Win32/Winsock2 work to the canonical `windows/core.c` pure-C11 core.
class WindowsWebAuthHost final : public nv::hybrid::HybridWebAuthHost {
 public:
  WindowsWebAuthHost();
  ~WindowsWebAuthHost() override;

  WindowsWebAuthHost(const WindowsWebAuthHost&) = delete;
  WindowsWebAuthHost& operator=(const WindowsWebAuthHost&) = delete;

  bool canAuthenticate(NvSurfaceToken surface) override;
  void authenticate(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::WebAuthRequest& request,
      std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) override;
  void cancelSession(NvSurfaceToken surface) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvWebAuthWinHost* raw_ = nullptr;
  std::shared_ptr<nv::web_auth_detail::AuthCancelTracker> cancel_tracker_;
};

}  // namespace nv::web_auth::windows
