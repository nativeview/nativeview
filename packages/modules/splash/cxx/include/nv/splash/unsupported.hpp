// Honest "unsupported" Splash host for platforms without the capability.
#pragma once

#include <nv/splash/SplashHybridSpec.generated.hpp>
#include <nv/splash/validation.h>

namespace nv::splash_cxx {

/// `HybridSplashHost` reporting the capability as unsupported.
class UnsupportedSplashHost final : public nv::hybrid::HybridSplashHost {
 public:
  void preventAutoHide(NvSurfaceToken /*surface*/) override {}

  void hide(NvSurfaceToken /*surface*/, const nv::hybrid::SplashExit& exit) override {
    if (!nv_splash_is_valid_exit(static_cast<uint8_t>(exit.kind), exit.durationMs,
                                 exit.scaleX1000)) {
      throw nv::host::DirectError(NV_MOD_INVALID_ARG, "invalid splash exit parameters");
    }
  }

  nv::hybrid::SplashState state(NvSurfaceToken /*surface*/) override {
    return nv::hybrid::SplashState::Hidden;
  }

  nv::hybrid::SplashMetrics metrics(NvSurfaceToken /*surface*/) override {
    return nv::hybrid::SplashMetrics{};
  }
};

}  // namespace nv::splash_cxx
