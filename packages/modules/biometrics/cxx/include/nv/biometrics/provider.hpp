#pragma once

#include <nv/biometrics/BiometricsHybridSpec.generated.hpp>
#include <nv/os_modules/direct_module_bundle.hpp>
#include <algorithm>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <memory>
#include <mutex>

namespace nv::biometrics {
// Desktop OS authenticators verify the local user. WebAuthn requires a relying-party client.
class LocalProvider : public hybrid::BiometricsProvider {
 public:
  template <class T> using Done = std::function<void(int32_t, T)>;
  void createPasskey(NvSurfaceToken, uint64_t, const hybrid::PasskeyRegistration&, Done<std::string> done) final {
    done(NV_MOD_UNSUPPORTED, {});
  }
  void authenticatePasskey(NvSurfaceToken, uint64_t, const hybrid::PasskeyAssertion&, Done<std::string> done) final {
    done(NV_MOD_UNSUPPORTED, {});
  }
  void isConditionalMediationAvailable(NvSurfaceToken, uint64_t, Done<bool> done) final { done(NV_MOD_OK, false); }
};

class BiometricsUnavailable final : public LocalProvider {
 public:
  void probe(NvSurfaceToken, uint64_t, hybrid::Authenticator, Done<hybrid::Availability> done) override {
    done(NV_MOD_OK, hybrid::Availability::Unavailable);
  }
  void authenticate(NvSurfaceToken, uint64_t, std::string_view, bool, Done<bool> done) override {
    done(NV_MOD_UNSUPPORTED, false);
  }
  void abort(NvSurfaceToken) override {}
};

std::unique_ptr<hybrid::BiometricsProvider> make_linux_host(NvDirectEventSink);
std::unique_ptr<hybrid::BiometricsProvider> make_windows_host(NvDirectEventSink);
}  // namespace nv::biometrics
