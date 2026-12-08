#pragma once

#include <nv/web_auth/WebAuthHybridSpec.generated.hpp>
#include <nv/web_auth/host_helpers.hpp>

#include <cstdint>
#include <functional>
#include <memory>

struct NvWebAuthAppleHost;

namespace nv::web_auth::apple {

/// Apple (`ASWebAuthenticationSession`) Direct-FFI WebAuth host leaf, delegating all OS work
/// to the canonical `NativeViewWebAuthAppleCore` ObjC core.
class AppleWebAuthHost final : public nv::hybrid::HybridWebAuthHost {
 public:
  AppleWebAuthHost();
  ~AppleWebAuthHost() override;

  AppleWebAuthHost(const AppleWebAuthHost&) = delete;
  AppleWebAuthHost& operator=(const AppleWebAuthHost&) = delete;

  bool canAuthenticate(NvSurfaceToken surface) override;
  void authenticate(
      NvSurfaceToken surface,
      uint64_t request_id,
      const nv::hybrid::WebAuthRequest& request,
      std::function<void(int32_t, nv::hybrid::WebAuthResult)> on_done) override;
  void cancelSession(NvSurfaceToken surface) override;
  void cancel(NvSurfaceToken surface, uint64_t request_id) override;

 private:
  NvWebAuthAppleHost* raw_ = nullptr;
  std::shared_ptr<nv::web_auth_detail::AuthCancelTracker> cancel_tracker_;
};

}  // namespace nv::web_auth::apple
